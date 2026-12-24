//! Очередь загрузок. Состояние задач лежит в базе и переживает перезапуск.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use anicli::{Video, VideoKind};
use futures_util::StreamExt;
use serde::Serialize;
use tokio::{io::AsyncWriteExt, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use crate::{Core, Error, Event, Result, ffmpeg, files, lock, store::NewFile};

const RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(10)];
/// Меньше оставлять нельзя: на полном диске ломается вся система.
const RESERVED_SPACE: u64 = 500 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
}

impl JobState {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    pub(crate) fn from_name(name: &str) -> Self {
        [Self::Queued, Self::Running, Self::Paused, Self::Done]
            .into_iter()
            .find(|state| state.name() == name)
            .unwrap_or(Self::Failed)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Job {
    pub id: i64,
    pub title_id: String,
    pub title: String,
    pub poster: Option<String>,
    pub number: f64,
    pub voice: Option<String>,
    pub quality: u32,
    pub state: JobState,
    pub error: Option<String>,
    /// От 0 до 1; `None`, пока длительность неизвестна.
    pub progress: Option<f64>,
    pub bytes: u64,
    /// Байт в секунду.
    pub speed: u64,
}

#[derive(Default)]
pub(crate) struct Queue {
    running: Mutex<HashMap<i64, Running>>,
    closed: CancellationToken,
}

struct Running {
    stop: CancellationToken,
    task: Option<JoinHandle<()>>,
    progress: Option<f64>,
    bytes: u64,
    speed: u64,
}

impl Core {
    /// Ставит серии в очередь. Уже скачанные и ожидающие пропускает. Возвращает, сколько добавлено.
    pub async fn download(&self, id: &str, numbers: &[f64], voice: Option<&str>) -> Result<usize> {
        let title = self.load_title(id).await?;
        let quality = self.settings()?.quality;
        let ready = self.0.store.downloaded(id)?;
        let mut added = 0;
        for number in numbers {
            if ready.contains(number) || !title.episodes.iter().any(|episode| episode.number == *number) {
                continue;
            }
            if let Some(job) = self.0.store.add_job(id, *number, voice, quality)? {
                added += 1;
                self.emit_job(job);
            }
        }
        self.pump();
        Ok(added)
    }

    pub fn jobs(&self) -> Result<Vec<Job>> {
        let mut jobs = self.0.store.jobs()?;
        let running = lock(&self.0.queue.running);
        for job in &mut jobs {
            if let Some(live) = running.get(&job.id) {
                (job.progress, job.bytes, job.speed) = (live.progress, live.bytes, live.speed);
            }
        }
        Ok(jobs)
    }

    pub async fn pause(&self, job: i64) -> Result<()> {
        let Some(state) = self.0.store.job(job)?.map(|job| job.state) else {
            return Ok(());
        };
        if matches!(state, JobState::Queued | JobState::Running) {
            // Сначала состояние: иначе остановленную задачу подхватит очередь.
            self.set_state(job, JobState::Paused, None);
            self.stop(job).await;
        }
        Ok(())
    }

    /// Продолжает паузу и повторяет неудачную загрузку.
    pub fn resume(&self, job: i64) -> Result<()> {
        let state = self.0.store.job(job)?.map(|job| job.state);
        if matches!(state, Some(JobState::Paused | JobState::Failed)) {
            self.set_state(job, JobState::Queued, None);
            self.pump();
        }
        Ok(())
    }

    /// Убирает задачу и недокачанный файл. Готовая серия остаётся в библиотеке.
    pub async fn remove_job(&self, id: i64) -> Result<()> {
        let Some(job) = self.0.store.job(id)? else {
            return Ok(());
        };
        self.0.store.remove_job(id)?;
        self.stop(id).await;
        if job.state != JobState::Done
            && let Ok(folder) = self.folder(&job)
        {
            for extension in ["mkv", "mp4", "etag"] {
                let _ = tokio::fs::remove_file(files::part(&folder, job.number, extension)).await;
            }
            // Удалится, только если пустая.
            let _ = tokio::fs::remove_dir(&folder).await;
        }
        self.emit(Event::JobRemoved { id });
        self.pump();
        Ok(())
    }

    /// Останавливает загрузки перед выходом; при следующем запуске они продолжатся.
    pub async fn shutdown(&self) {
        self.0.queue.closed.cancel();
        let tasks: Vec<_> =
            lock(&self.0.queue.running).values_mut().filter_map(|running| running.task.take()).collect();
        for task in tasks {
            let _ = task.await;
        }
    }

    pub(crate) fn start_downloads(&self) -> Result<()> {
        self.0.store.requeue_interrupted()?;
        self.pump();
        Ok(())
    }

    async fn stop(&self, job: i64) {
        let task = lock(&self.0.queue.running).get_mut(&job).and_then(|running| {
            running.stop.cancel();
            running.task.take()
        });
        if let Some(task) = task {
            let _ = task.await;
        }
    }

    /// Запускает ожидающие задачи, пока есть свободные места.
    pub(crate) fn pump(&self) {
        if let Err(error) = self.try_pump() {
            tracing::error!("очередь загрузок: {error}");
        }
    }

    fn try_pump(&self) -> Result<()> {
        let limit = self.settings()?.parallel;
        let mut running = lock(&self.0.queue.running);
        if self.0.queue.closed.is_cancelled() {
            return Ok(());
        }
        for job in self.0.store.jobs()? {
            if running.len() >= limit {
                break;
            }
            if job.state != JobState::Queued || running.contains_key(&job.id) {
                continue;
            }
            let stop = self.0.queue.closed.child_token();
            self.0.store.set_job(job.id, JobState::Running, None)?;
            let (core, id, token) = (self.clone(), job.id, stop.clone());
            let task = tokio::spawn(async move {
                core.run(job, token).await;
                lock(&core.0.queue.running).remove(&id);
                core.emit_job(id);
                core.pump();
            });
            running.insert(id, Running { stop, task: Some(task), progress: None, bytes: 0, speed: 0 });
        }
        Ok(())
    }

    async fn run(&self, job: Job, stop: CancellationToken) {
        self.emit_job(job.id);
        let mut attempt = 0;
        let error = loop {
            match self.fetch(&job, &stop).await {
                Ok(()) => {
                    self.set_state(job.id, JobState::Done, None);
                    self.emit(Event::LibraryChanged);
                    return;
                }
                // Состояние уже поставил тот, кто остановил. При выходе остаётся «идёт» — продолжим после запуска.
                Err(Error::Stopped) => return,
                Err(error) => {
                    tracing::warn!("{}, серия {}: {error}", job.title, job.number);
                    let Some(delay) = RETRY_DELAYS.get(attempt).filter(|_| worth_retrying(&error)) else {
                        break error;
                    };
                    attempt += 1;
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = tokio::time::sleep(*delay) => {}
                    }
                }
            }
        };
        self.set_state(job.id, JobState::Failed, Some(&error.to_string()));
    }

    async fn fetch(&self, job: &Job, stop: &CancellationToken) -> Result<()> {
        let folder = self.folder(job)?;
        // Ссылки живут недолго, поэтому берём свежую на каждую попытку.
        let stream = tokio::select! {
            () = stop.cancelled() => return Err(Error::Stopped),
            stream = self.resolve(&job.title_id, job.number, job.voice.as_deref(), job.quality) => stream?,
        };
        tokio::fs::create_dir_all(&folder).await?;
        check_space(&folder, 0)?;

        let mut meter = Meter::new(self, job.id);
        let direct = stream.video.kind == VideoKind::Mp4;
        let extension = if direct { "mp4" } else { "mkv" };
        let part = files::part(&folder, job.number, extension);
        let fetched = if direct {
            self.fetch_file(&stream.video, &part, stop, &mut meter).await.map(|()| None)
        } else {
            let proxy = self.settings()?.proxy;
            let update = |share, bytes| meter.update(share, bytes);
            ffmpeg::download(&self.0.paths.ffmpeg, &stream.video, proxy.as_deref(), &part, stop, update).await
        };
        let expected = match fetched {
            Ok(expected) => expected,
            Err(error) => {
                if !matches!(error, Error::Stopped | Error::NoSpace | Error::NoFfmpeg | Error::File(_)) {
                    self.report_failure(&stream.player.host);
                }
                return Err(error);
            }
        };

        if let Err(error) = verify(ffmpeg::probe(&self.0.paths.ffmpeg, &part).await?, expected) {
            let _ = tokio::fs::remove_file(&part).await;
            self.report_failure(&stream.player.host);
            return Err(error);
        }
        // Дальше останавливаться нельзя: файл готов, осталось его записать.
        let previous = self.0.store.file(&job.title_id, job.number)?;
        let target = files::free_path(&folder, job.number, extension, previous.as_deref());
        tokio::fs::rename(&part, &target).await?;
        let _ = tokio::fs::remove_file(files::part(&folder, job.number, "etag")).await;
        let size = tokio::fs::metadata(&target).await?.len();
        self.0.store.save_file(&NewFile {
            id: &job.title_id,
            number: job.number,
            voice: &stream.player.voice,
            quality: stream.video.quality,
            path: &target,
            size,
        })?;
        if let Some(previous) = previous.filter(|previous| *previous != target) {
            let _ = tokio::fs::remove_file(previous).await;
        }
        self.write_note(&job.title_id);
        self.fetch_poster(&job.title_id, &folder).await;
        Ok(())
    }

    /// Обычный файл качаем сами, с продолжением с места остановки.
    async fn fetch_file(
        &self,
        video: &Video,
        part: &Path,
        stop: &CancellationToken,
        meter: &mut Meter<'_>,
    ) -> Result<()> {
        let tag_file = part.with_extension("etag");
        let tag = tokio::fs::read_to_string(&tag_file).await.ok();
        let have = tokio::fs::metadata(part).await.map_or(0, |meta| meta.len());

        let mut request = self.client().http().get(&video.url);
        for (name, value) in &video.headers {
            request = request.header(name, value);
        }
        if let Some(tag) = tag.filter(|_| have > 0) {
            // Если файл на сервере другой, он придёт целиком и мы начнём сначала.
            request = request.header("Range", format!("bytes={have}-")).header("If-Range", tag);
        }
        let response = tokio::select! {
            () = stop.cancelled() => return Err(Error::Stopped),
            response = request.send() => response?,
        };
        let status = response.status().as_u16();
        if status == 416 {
            // Файл уже скачан целиком или изменился: в сомнительном случае начинаем заново.
            let _ = tokio::fs::remove_file(part).await;
            return Err(Error::Download("файл на сервере изменился".into()));
        }
        if !response.status().is_success() {
            return Err(Error::Download(format!("сервер ответил {status}")));
        }
        let mut done = if status == 206 { have } else { 0 };
        let total = response.content_length().map(|length| length + done);
        check_space(part.parent().unwrap_or(part), total.map_or(0, |total| total - done))?;

        let headers = response.headers();
        let strong =
            headers.get("etag").and_then(|tag| tag.to_str().ok()).filter(|tag| !tag.starts_with("W/"));
        match strong.or_else(|| headers.get("last-modified").and_then(|date| date.to_str().ok())) {
            Some(tag) => tokio::fs::write(&tag_file, tag).await?,
            None => _ = tokio::fs::remove_file(&tag_file).await,
        }
        let mut options = tokio::fs::OpenOptions::new();
        let mut file = match done {
            0 => options.write(true).create(true).truncate(true).open(part).await?,
            _ => options.append(true).open(part).await?,
        };
        let mut body = response.bytes_stream();
        loop {
            let chunk = tokio::select! {
                () = stop.cancelled() => { file.flush().await?; return Err(Error::Stopped); }
                chunk = body.next() => chunk,
            };
            let Some(chunk) = chunk else { break };
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(error) => {
                    file.flush().await?;
                    return Err(error.into());
                }
            };
            file.write_all(&chunk).await?;
            done += chunk.len() as u64;
            meter.update(total.map(|total| done as f64 / total as f64), done);
        }
        file.flush().await?;
        file.sync_all().await?;
        match total {
            Some(total) if done != total => Err(Error::Download("файл скачан не полностью".into())),
            _ => Ok(()),
        }
    }

    /// Папка тайтла. Тайтлы с одинаковым названием не делят одну папку.
    fn folder(&self, job: &Job) -> Result<PathBuf> {
        if let Some(folder) = self.0.store.title_folder(&job.title_id)?.filter(|folder| folder.is_dir()) {
            return Ok(folder);
        }
        let library = self.settings()?.library;
        let folder = library.join(files::safe_name(&job.title));
        if self.0.store.other_folders(&job.title_id)?.contains_key(&folder) {
            return Ok(library.join(files::safe_name(&format!("{} [{}]", job.title, job.title_id))));
        }
        Ok(folder)
    }

    /// Без постера серия всё равно готова, поэтому ошибка только в журнал.
    async fn fetch_poster(&self, id: &str, folder: &Path) {
        if files::poster(folder).is_some() {
            return;
        }
        let Ok(Some((_, Some(url)))) = self.0.store.title_name(id) else {
            return;
        };
        if !anicli::is_public_url(&url) {
            return;
        }
        let load = async {
            let response = self.client().http().get(&url).timeout(Duration::from_secs(30)).send().await?;
            let data = response.error_for_status()?.bytes().await?;
            files::save_poster(folder, &data)?;
            Ok::<_, Error>(())
        };
        if let Err(error) = load.await {
            tracing::warn!("постер: {error}");
        }
    }

    fn set_state(&self, job: i64, state: JobState, error: Option<&str>) {
        if let Err(error) = self.0.store.set_job(job, state, error) {
            tracing::error!("не удалось сохранить задачу: {error}");
        }
        self.emit_job(job);
    }

    fn emit_job(&self, id: i64) {
        let Ok(Some(mut job)) = self.0.store.job(id) else {
            return;
        };
        if let Some(live) = lock(&self.0.queue.running).get(&id) {
            (job.progress, job.bytes, job.speed) = (live.progress, live.bytes, live.speed);
        }
        self.emit(Event::Job { job });
    }
}

fn worth_retrying(error: &Error) -> bool {
    !matches!(
        error,
        Error::NoSpace
            | Error::NoFfmpeg
            | Error::NoEpisode
            | Error::NoVoice(_)
            | Error::File(_)
            | Error::Database(_)
            | Error::Site(anicli::Error::NotFound)
    )
}

fn check_space(folder: &Path, needed: u64) -> Result<()> {
    match fs4::available_space(folder) {
        Ok(free) if free < needed.saturating_add(RESERVED_SPACE) => Err(Error::NoSpace),
        // Если узнать не удалось, не мешаем.
        _ => Ok(()),
    }
}

/// В библиотеку попадает только целая серия с картинкой и звуком.
fn verify(info: ffmpeg::Info, expected: Option<f64>) -> Result<()> {
    let problem = match info.duration {
        _ if !info.video => "в файле нет видео",
        _ if !info.audio => "в файле нет звука",
        None => "файл не читается",
        Some(duration) if expected.is_some_and(|expected| duration < expected * 0.95) => {
            "серия скачана не полностью"
        }
        Some(_) => return Ok(()),
    };
    Err(Error::Download(problem.into()))
}

/// Считает скорость и сообщает о ходе загрузки не чаще двух раз в секунду.
struct Meter<'a> {
    core: &'a Core,
    job: i64,
    last: Instant,
    bytes: u64,
    started: bool,
}

impl<'a> Meter<'a> {
    fn new(core: &'a Core, job: i64) -> Self {
        Self { core, job, last: Instant::now(), bytes: 0, started: false }
    }

    fn update(&mut self, progress: Option<f64>, bytes: u64) {
        if !self.started {
            // Скачанное до паузы в скорость не входит.
            (self.started, self.bytes) = (true, bytes);
        }
        let elapsed = self.last.elapsed();
        if elapsed < Duration::from_millis(500) {
            return;
        }
        let speed = (bytes.saturating_sub(self.bytes) as f64 / elapsed.as_secs_f64()) as u64;
        (self.last, self.bytes) = (Instant::now(), bytes);
        if let Some(live) = lock(&self.core.0.queue.running).get_mut(&self.job) {
            let smooth = if live.speed == 0 { speed } else { (live.speed * 3 + speed) / 4 };
            (live.progress, live.bytes, live.speed) = (progress, bytes, smooth);
        }
        self.core.emit_job(self.job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_episodes_pass() {
        let info = |duration, video, audio| ffmpeg::Info { duration: Some(duration), video, audio };
        assert!(verify(info(1400.0, true, true), Some(1420.0)).is_ok());
        assert!(verify(info(1400.0, true, true), None).is_ok());
        for (info, expected) in [
            (info(700.0, true, true), Some(1420.0)),
            (info(1400.0, true, false), None),
            (info(1400.0, false, true), None),
            (ffmpeg::Info { duration: None, video: true, audio: true }, None),
        ] {
            assert!(verify(info, expected).is_err());
        }
    }

    #[test]
    fn hopeless_errors_are_not_retried() {
        assert!(!worth_retrying(&Error::NoSpace));
        assert!(!worth_retrying(&anicli::Error::NotFound.into()));
        assert!(worth_retrying(&anicli::Error::Timeout.into()));
    }

    /// Сервер с одним файлом: первый ответ обрывает на середине, потом понимает Range.
    async fn flaky_server(data: &'static [u8], etags: [&'static str; 2]) -> String {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for (turn, etag) in etags.into_iter().enumerate() {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0; 4096];
                let read = socket.read(&mut buffer).await.unwrap();
                let request = String::from_utf8_lossy(&buffer[..read]).to_lowercase();
                let same = request.contains(&format!("if-range: {etag}").to_lowercase());
                let from = request.split("range: bytes=").nth(1).filter(|_| same);
                let from: usize = from.and_then(|text| text.split('-').next()?.parse().ok()).unwrap_or(0);
                let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
                let body = &data[from..];
                let head =
                    format!("HTTP/1.1 {status}\r\nETag: {etag}\r\nContent-Length: {}\r\n\r\n", body.len());
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(if turn == 0 { &body[..body.len() / 2] } else { body }).await.unwrap();
            }
        });
        format!("http://{address}/video.mp4")
    }

    async fn download_twice(etags: [&'static str; 2]) -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        let paths = crate::Paths {
            data: folder.path().join("data"),
            library: folder.path().into(),
            ffmpeg: "ffmpeg".into(),
        };
        let core = Core::open(paths).unwrap();
        let url = flaky_server(b"0123456789abcdefghij", etags).await;
        let video = Video { url, kind: VideoKind::Mp4, quality: 480, headers: Vec::new() };
        let part = folder.path().join("Episode 01.part.mp4");
        let stop = CancellationToken::new();
        let mut meter = Meter::new(&core, 1);
        assert!(core.fetch_file(&video, &part, &stop, &mut meter).await.is_err());
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 10);
        core.fetch_file(&video, &part, &stop, &mut meter).await.unwrap();
        std::fs::read(&part).unwrap()
    }

    #[tokio::test]
    async fn broken_download_continues() {
        assert_eq!(download_twice(["\"one\"", "\"one\""]).await, b"0123456789abcdefghij");
    }

    #[tokio::test]
    async fn changed_file_starts_over() {
        assert_eq!(download_twice(["\"one\"", "\"two\""]).await, b"0123456789abcdefghij");
    }
}
