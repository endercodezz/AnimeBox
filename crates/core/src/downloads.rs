//! Очередь загрузок. Состояние задач лежит в базе и переживает перезапуск.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use anicli::{Video, VideoKind};
use futures_util::StreamExt;
use reqwest::RequestBuilder;
use serde::Serialize;
use tokio::{io::AsyncWriteExt, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use crate::{
    Core, Error, Event, Result, ffmpeg, files, hls, library::EXTENSIONS, lock, nearby::Loan, store::NewFile,
    streams::Stream,
};

/// Счёт начинается заново, если попытка что-то докачала.
const RETRY_DELAYS: [Duration; 4] =
    [Duration::from_secs(3), Duration::from_secs(10), Duration::from_secs(30), Duration::from_secs(60)];
/// Плееры не дали видео: долгое ожидание тут вряд ли поможет.
const NO_STREAM_RETRIES: usize = 2;
/// Папка с кусочками потока.
const PIECES: &str = "pieces";
/// Расширение недоделанного сжатого файла.
const COMPRESSED: &str = "steamdeck.mkv";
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
    /// Серия скачана и сжимается. Смотреть её уже можно.
    pub compressing: bool,
}

#[derive(Default)]
pub(crate) struct Queue {
    running: Mutex<HashMap<i64, Running>>,
    closed: CancellationToken,
    /// Сжатие занимает весь процессор, поэтому идёт по одной серии.
    compressor: tokio::sync::Mutex<()>,
    /// Какие задачи берут серию у хозяина лобби, а не с сайта. Живёт, пока открыта программа.
    loans: Mutex<HashMap<i64, Loan>>,
}

struct Running {
    stop: CancellationToken,
    task: Option<JoinHandle<()>>,
    progress: Option<f64>,
    bytes: u64,
    speed: u64,
    compressing: bool,
}

impl Running {
    fn show(&self, job: &mut Job) {
        (job.progress, job.bytes, job.speed) = (self.progress, self.bytes, self.speed);
        job.compressing = self.compressing;
    }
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
                // Номер мог достаться от прежней задачи.
                lock(&self.0.queue.loans).remove(&job);
                added += 1;
                self.emit_job(job);
            }
        }
        self.pump();
        Ok(added)
    }

    /// Ставит в очередь серии с компьютера хозяина лобби. Аниме уже должно быть известно: см. `remember`.
    pub fn save_loans(&self, id: &str, loans: Vec<Loan>) -> Result<usize> {
        let quality = self.settings()?.quality;
        let ready = self.0.store.downloaded(id)?;
        let mut added = 0;
        for loan in loans {
            if ready.contains(&loan.number) || !EXTENSIONS.contains(&loan.extension.as_str()) {
                continue;
            }
            // Под этой блокировкой задача не начнётся раньше, чем узнает, откуда качать.
            let mut known = lock(&self.0.queue.loans);
            if let Some(job) = self.0.store.add_job(id, loan.number, Some(&loan.voice), quality)? {
                known.insert(job, loan);
                drop(known);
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
                live.show(job);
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
        lock(&self.0.queue.loans).remove(&id);
        if job.state != JobState::Done
            && let Ok(folder) = self.folder(&job)
        {
            for extension in EXTENSIONS.into_iter().chain(["etag", COMPRESSED]) {
                let _ = tokio::fs::remove_file(files::part(&folder, job.number, extension)).await;
            }
            remove_pieces(&files::part(&folder, job.number, PIECES)).await;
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
        // После запуска лобби уже не будет, а сама качать с сайта то, что просили у друга, программа не должна.
        let loans = std::mem::take(&mut *lock(&self.0.queue.loans));
        for job in loans.into_keys() {
            let state = self.0.store.job(job).ok().flatten().map(|job| job.state);
            if matches!(state, Some(JobState::Queued | JobState::Running | JobState::Paused)) {
                self.set_state(job, JobState::Failed, Some(&from_site("программу закрыли")));
            }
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
            // Сжатие сеть не занимает, поэтому место в очереди загрузок освобождает.
            if loading(&running) >= limit {
                break;
            }
            if job.state != JobState::Queued || running.contains_key(&job.id) {
                continue;
            }
            let stop = self.0.queue.closed.child_token();
            // Пока смотрели список, её могли поставить на паузу.
            if !self.0.store.claim_job(job.id)? {
                continue;
            }
            let (core, id, token) = (self.clone(), job.id, stop.clone());
            let task = tokio::spawn(async move {
                core.run(job, token).await;
                lock(&core.0.queue.running).remove(&id);
                core.emit_job(id);
                core.pump();
            });
            running.insert(
                id,
                Running { stop, task: Some(task), progress: None, bytes: 0, speed: 0, compressing: false },
            );
        }
        Ok(())
    }

    async fn run(&self, job: Job, stop: CancellationToken) {
        self.emit_job(job.id);
        let mut attempt = 0;
        let mut best = self.saved(&job).await;
        let error = loop {
            // От другого плеера кусочки не подойдут, поэтому, пока есть что докачивать, держимся за этот.
            let blame = best == 0 || attempt >= 2;
            match self.fetch(&job, &stop, blame).await {
                Ok(()) => {
                    self.emit(Event::LibraryChanged);
                    let note = match self.compress(&job, &stop).await {
                        Ok(()) => None,
                        Err(Error::Stopped) => return,
                        // Серия скачана: без сжатия её тоже можно смотреть.
                        Err(error) => {
                            tracing::warn!("{}, серия {}, сжатие: {error}", job.title, job.number);
                            Some(format!("не удалось сжать: {error}"))
                        }
                    };
                    self.set_state(job.id, JobState::Done, note.as_deref());
                    self.emit(Event::LibraryChanged);
                    return;
                }
                // Состояние уже поставил тот, кто остановил. При выходе остаётся «идёт» — продолжим после запуска.
                Err(Error::Stopped) => return,
                Err(error) => {
                    tracing::warn!("{}, серия {}: {error}", job.title, job.number);
                    let saved = self.saved(&job).await;
                    if saved > best {
                        (best, attempt) = (saved, 0);
                    }
                    let Some(delay) = retry_delay(&error, attempt) else {
                        break error;
                    };
                    attempt += 1;
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = tokio::time::sleep(delay) => {}
                    }
                }
            }
        };
        let mut text = error.to_string();
        if matches!(error, Error::NoLender) {
            lock(&self.0.queue.loans).remove(&job.id);
            text = from_site(&text);
        }
        self.set_state(job.id, JobState::Failed, Some(&text));
    }

    /// `blame` — запомнить сбой плеера, чтобы в следующий раз взять другой.
    async fn fetch(&self, job: &Job, stop: &CancellationToken, blame: bool) -> Result<()> {
        // Остановили во время сжатия: качать заново незачем.
        if self.0.store.file(&job.title_id, job.number)?.is_some_and(|path| path.is_file()) {
            return Ok(());
        }
        let folder = self.folder(job)?;
        let loan = lock(&self.0.queue.loans).get(&job.id).cloned();
        let stream = match &loan {
            Some(loan) => loan.stream(),
            // Ссылки живут недолго, поэтому берём свежую на каждую попытку.
            None => tokio::select! {
                () = stop.cancelled() => return Err(Error::Stopped),
                stream = self.resolve(&job.title_id, job.number, job.voice.as_deref(), job.quality) => stream?,
            },
        };
        let blame = blame && loan.is_none();
        tokio::fs::create_dir_all(&folder).await?;
        check_space(&folder, 0)?;

        let mut meter = Meter::new(self, job.id);
        let direct = stream.video.kind == VideoKind::Mp4;
        let extension = match &loan {
            Some(loan) => &loan.extension,
            None if direct => "mp4",
            None => "mkv",
        };
        let pieces = files::part(&folder, job.number, PIECES);
        let part = files::part(&folder, job.number, extension);
        let fetched = if direct {
            let client = self.client();
            let url = &stream.video.url;
            let request = loan.as_ref().map_or_else(|| client.http().get(url), |loan| loan.http.get(url));
            let update = |share, bytes| meter.update(share, bytes);
            match self.fetch_file(request, &stream.video, &part, stop, update).await {
                Err(Error::Site(_) | Error::Download(_)) if loan.is_some() => Err(Error::NoLender),
                fetched => fetched.map(|()| None),
            }
        } else {
            self.fetch_stream(&stream, &pieces, &part, stop, &mut meter).await
        };
        let expected = match fetched {
            Ok(expected) => expected,
            Err(error) => {
                if blame
                    && !matches!(error, Error::Stopped | Error::NoSpace | Error::NoFfmpeg | Error::File(_))
                {
                    self.report_failure(&stream.player.host);
                }
                return Err(error);
            }
        };

        if let Err(error) = verify(ffmpeg::probe(&self.0.paths.ffmpeg, &part).await?, expected) {
            let _ = tokio::fs::remove_file(&part).await;
            // Среди кусочков есть испорченный, поэтому качаем все заново.
            remove_pieces(&pieces).await;
            if loan.is_none() {
                self.report_failure(&stream.player.host);
            }
            return Err(error);
        }
        // Дальше останавливаться нельзя: файл готов, осталось его записать.
        lock(&self.0.queue.loans).remove(&job.id);
        let previous = self.0.store.file(&job.title_id, job.number)?;
        // По имени видно, что серия уже сжата: второй раз её не сжимаем.
        let name = match &loan {
            Some(loan) if loan.compressed => files::compressed_name(job.number),
            _ => files::episode_name(job.number),
        };
        let target = files::free_path(&folder, &name, extension, previous.as_deref());
        tokio::fs::rename(&part, &target).await?;
        let _ = tokio::fs::remove_file(files::part(&folder, job.number, "etag")).await;
        remove_pieces(&pieces).await;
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
        if let Some(poster) = loan.and_then(|loan| loan.poster).filter(|_| files::poster(&folder).is_none())
            && let Err(error) = files::save_poster(&folder, &poster)
        {
            tracing::warn!("постер хозяина: {error}");
        }
        self.fetch_poster(&job.title_id, &folder).await;
        Ok(())
    }

    /// Заменяет скачанную серию уменьшенной, если она действительно меньше.
    async fn compress(&self, job: &Job, stop: &CancellationToken) -> Result<()> {
        let settings = self.settings()?;
        let Some((original, voice, quality)) = self.0.store.file_details(&job.title_id, job.number)? else {
            return Ok(());
        };
        let name = files::compressed_name(job.number);
        let done = original.file_stem().is_some_and(|stem| stem.to_string_lossy().starts_with(&name));
        let Some(folder) = original.parent().filter(|_| settings.compress && !done) else {
            return Ok(());
        };
        let mut meter = Meter::new(self, job.id);
        if let Some(live) = lock(&self.0.queue.running).get_mut(&job.id) {
            (live.compressing, live.progress, live.bytes, live.speed) = (true, None, 0, 0);
        }
        self.emit_job(job.id);
        self.pump();
        let _turn = tokio::select! {
            () = stop.cancelled() => return Err(Error::Stopped),
            turn = self.0.queue.compressor.lock() => turn,
        };

        let size = tokio::fs::metadata(&original).await?.len();
        check_space(folder, size)?;
        let part = files::part(folder, job.number, COMPRESSED);
        let work = async {
            let ffmpeg = &self.0.paths.ffmpeg;
            let (height, crf) = (settings.compress_height, settings.compress_crf);
            let update = |share, bytes| meter.update(share, bytes);
            let expected = ffmpeg::compress(ffmpeg, &original, &part, height, crf, stop, update).await?;
            verify(ffmpeg::probe(ffmpeg, &part).await?, expected)?;
            let compressed = tokio::fs::metadata(&part).await?.len();
            if compressed >= size {
                tracing::info!("{}, серия {}: сжатие не уменьшило файл", job.title, job.number);
                return Ok(());
            }
            // Серию могли удалить или скачать заново.
            if self.0.store.file(&job.title_id, job.number)?.as_ref() != Some(&original) {
                return Ok(());
            }
            let target = files::free_path(folder, &name, "mkv", None);
            tokio::fs::rename(&part, &target).await?;
            if let Err(error) = remove_when_closed(&original, stop).await {
                let _ = tokio::fs::remove_file(&target).await;
                return Err(error);
            }
            self.0.store.save_file(&NewFile {
                id: &job.title_id,
                number: job.number,
                voice: &voice,
                quality: quality.min(height),
                path: &target,
                size: compressed,
            })?;
            self.write_note(&job.title_id);
            Ok(())
        };
        let result = work.await;
        let _ = tokio::fs::remove_file(&part).await;
        result
    }

    /// HLS качаем сами, чтобы продолжать с места остановки. DASH и необычные потоки качает ffmpeg.
    /// Возвращает длительность, которая должна получиться.
    async fn fetch_stream(
        &self,
        stream: &Stream,
        folder: &Path,
        part: &Path,
        stop: &CancellationToken,
        meter: &mut Meter<'_>,
    ) -> Result<Option<f64>> {
        let ffmpeg = &self.0.paths.ffmpeg;
        if stream.video.kind == VideoKind::Hls {
            let origin = format!("{} {} {}", stream.player.host, stream.player.voice, stream.video.quality);
            let client = self.client();
            let update = |share, bytes| meter.update(share, bytes);
            let pieces = hls::download(client.http(), &stream.video, &origin, folder, stop, update).await?;
            if let Some(pieces) = pieces {
                // Пока серия собирается, на диске лежат и кусочки, и готовый файл.
                check_space(folder, pieces.size)?;
                let playlists: Vec<_> = pieces.playlists(folder).collect();
                if let Err(error) = ffmpeg::join(ffmpeg, &playlists, part, stop).await {
                    if matches!(error, Error::Download(_)) {
                        remove_pieces(folder).await;
                    }
                    return Err(error);
                }
                return Ok(Some(pieces.duration));
            }
        }
        let proxy = self.settings()?.proxy;
        let update = |share, bytes| meter.update(share, bytes);
        ffmpeg::download(ffmpeg, &stream.video, proxy.as_deref(), part, stop, update).await
    }

    /// Сколько байт переживёт новую попытку.
    async fn saved(&self, job: &Job) -> u64 {
        let Ok(folder) = self.folder(job) else {
            return 0;
        };
        let part = |extension| files::part(&folder, job.number, extension);
        let mut size = 0;
        if part("etag").is_file() {
            for extension in EXTENSIONS {
                size += tokio::fs::metadata(part(extension)).await.map_or(0, |meta| meta.len());
            }
        }
        if let Ok(mut entries) = tokio::fs::read_dir(part(PIECES)).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                if entry.path().extension().is_some_and(|extension| extension != "tmp") {
                    size += entry.metadata().await.map_or(0, |meta| meta.len());
                }
            }
        }
        size
    }

    /// Скачивает пакет обновления в `part`. Прерванный продолжится с места остановки, даже после перезапуска.
    pub async fn fetch_package(
        &self,
        url: &str,
        part: &Path,
        progress: impl FnMut(Option<f64>),
    ) -> Result<()> {
        self.fetch_patiently(url, part, &RETRY_DELAYS, progress).await
    }

    async fn fetch_patiently(
        &self,
        url: &str,
        part: &Path,
        delays: &[Duration],
        mut progress: impl FnMut(Option<f64>),
    ) -> Result<()> {
        let video = Video { url: url.into(), kind: VideoKind::Mp4, quality: 0, headers: Vec::new() };
        let stop = CancellationToken::new();
        let saved = async || tokio::fs::metadata(part).await.map_or(0, |meta| meta.len());
        let (mut attempt, mut best) = (0, saved().await);
        loop {
            let client = self.client();
            let load =
                self.fetch_file(client.http().get(url), &video, part, &stop, |share, _| progress(share));
            let Err(error) = load.await else { return Ok(()) };
            // Сервер без докачки каждый раз шлёт файл с начала: это не продвижение.
            let now = saved().await;
            if now > best {
                (best, attempt) = (now, 0);
            }
            let Some(delay) = delays.get(attempt).filter(|_| worth_retrying(&error)) else {
                return Err(error);
            };
            attempt += 1;
            tracing::warn!("загрузка пакета прервалась: {error}");
            tokio::time::sleep(*delay).await;
        }
    }

    /// Обычный файл качаем сами, с продолжением с места остановки.
    async fn fetch_file(
        &self,
        mut request: RequestBuilder,
        video: &Video,
        part: &Path,
        stop: &CancellationToken,
        mut progress: impl FnMut(Option<f64>, u64),
    ) -> Result<()> {
        let tag_file = part.with_extension("etag");
        let tag = tokio::fs::read_to_string(&tag_file).await.ok();
        let have = tokio::fs::metadata(part).await.map_or(0, |meta| meta.len());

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
        let tag = strong.or_else(|| headers.get("last-modified").and_then(|date| date.to_str().ok()));
        let mut options = tokio::fs::OpenOptions::new();
        // Сначала убираем старое содержимое, потом меняем метку: иначе после сбоя к нему приклеился бы новый файл.
        let mut file = match done {
            0 => options.write(true).create(true).truncate(true).open(part).await?,
            _ => options.append(true).open(part).await?,
        };
        match tag {
            Some(tag) => tokio::fs::write(&tag_file, tag).await?,
            None => _ = tokio::fs::remove_file(&tag_file).await,
        }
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
            progress(total.map(|total| done as f64 / total as f64), done);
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
            live.show(&mut job);
        }
        self.emit(Event::Job { job });
    }
}

/// В Windows нельзя удалить серию, которую сейчас смотрят: ждём, пока её закроют.
async fn remove_when_closed(path: &Path, stop: &CancellationToken) -> Result<()> {
    loop {
        match tokio::fs::remove_file(path).await {
            Err(error) if cfg!(windows) && error.kind() != std::io::ErrorKind::NotFound => {
                tracing::info!("серия занята, ждём: {error}");
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => return Ok(()),
        }
        tokio::select! {
            () = stop.cancelled() => return Err(Error::Stopped),
            () = tokio::time::sleep(Duration::from_secs(5)) => {}
        }
    }
}

/// Чем кончится повтор загрузки, которая шла от хозяина лобби.
fn from_site(reason: &str) -> String {
    format!("{reason}. Если повторить, серия скачается с сайта")
}

fn loading(running: &HashMap<i64, Running>) -> usize {
    running.values().filter(|running| !running.compressing).count()
}

async fn remove_pieces(folder: &Path) {
    let _ = tokio::fs::remove_dir_all(folder).await;
}

fn retry_delay(error: &Error, attempt: usize) -> Option<Duration> {
    let limit = if matches!(error, Error::NoStream(_)) { NO_STREAM_RETRIES } else { RETRY_DELAYS.len() };
    RETRY_DELAYS[..limit].get(attempt).copied().filter(|_| worth_retrying(error))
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

    #[test]
    fn retries_are_limited() {
        let network = Error::Site(anicli::Error::Timeout);
        assert!(retry_delay(&network, 3).is_some() && retry_delay(&network, 4).is_none());
        let silent = Error::NoStream(String::new());
        assert!(retry_delay(&silent, 1).is_some() && retry_delay(&silent, 2).is_none());
        assert!(retry_delay(&Error::NoSpace, 0).is_none());
    }

    #[test]
    fn compression_does_not_hold_the_queue() {
        let job = |compressing| Running {
            stop: CancellationToken::new(),
            task: None,
            progress: None,
            bytes: 0,
            speed: 0,
            compressing,
        };
        assert_eq!(loading(&HashMap::from([(1, job(true)), (2, job(false)), (3, job(true))])), 1);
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

    fn open_core(folder: &Path) -> Core {
        let paths =
            crate::Paths { data: folder.join("data"), library: folder.into(), ffmpeg: "ffmpeg".into() };
        Core::open(paths).unwrap()
    }

    #[tokio::test]
    async fn server_without_ranges_is_not_asked_forever() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/package", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::Relaxed);
                let _ = socket.read(&mut [0; 4096]).await;
                let half = b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n0123456789";
                let _ = socket.write_all(half).await;
            }
        });
        let folder = tempfile::tempdir().unwrap();
        let core = open_core(folder.path());
        let part = folder.path().join("9.0.0.part");
        let delays = [Duration::from_millis(1); 3];
        let load = core.fetch_patiently(&url, &part, &delays, |_| ());
        assert!(tokio::time::timeout(Duration::from_secs(20), load).await.unwrap().is_err());
        // Первая попытка продвинулась, остальные три — нет.
        assert_eq!(asked.load(Ordering::Relaxed), 4);
    }

    #[tokio::test]
    async fn old_part_is_emptied_before_the_new_tag() {
        let folder = tempfile::tempdir().unwrap();
        let core = open_core(folder.path());
        let url = flaky_server(b"0123456789abcdefghij", ["\"new\"", "\"new\""]).await;
        let video = Video { url, kind: VideoKind::Mp4, quality: 480, headers: Vec::new() };
        let part = folder.path().join("Episode 01.part.mp4");
        std::fs::write(&part, "старая серия").unwrap();
        // На месте метки папка: записать её не выйдет, как при сбое в этот момент.
        std::fs::create_dir(part.with_extension("etag")).unwrap();
        assert!(
            core.fetch_file(
                core.client().http().get(&video.url),
                &video,
                &part,
                &CancellationToken::new(),
                |_, _| ()
            )
            .await
            .is_err()
        );
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 0);
    }

    async fn download_twice(etags: [&'static str; 2]) -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        let core = open_core(folder.path());
        let url = flaky_server(b"0123456789abcdefghij", etags).await;
        let video = Video { url, kind: VideoKind::Mp4, quality: 480, headers: Vec::new() };
        let part = folder.path().join("Episode 01.part.mp4");
        let stop = CancellationToken::new();
        assert!(
            core.fetch_file(core.client().http().get(&video.url), &video, &part, &stop, |_, _| ())
                .await
                .is_err()
        );
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 10);
        core.fetch_file(core.client().http().get(&video.url), &video, &part, &stop, |_, _| ()).await.unwrap();
        std::fs::read(&part).unwrap()
    }

    /// Готовая серия в очереди и ядро с включённым сжатием.
    async fn ready_to_compress(folder: &Path, clip: &[&str]) -> (Core, Job, PathBuf) {
        let paths = crate::Paths {
            data: folder.join("data"),
            library: folder.join("library"),
            ffmpeg: "ffmpeg".into(),
        };
        let core = Core::open(paths).unwrap();
        let path = folder.join("library/Тайтл/Episode 01.mkv");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let made = std::process::Command::new("ffmpeg").args(clip).arg(&path).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let id = "animego:/anime/1";
        core.0.store.save_title(id, &anicli::Title { title: "Тайтл".into(), ..Default::default() }).unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        let file = NewFile { id, number: 1.0, voice: "AniDUB", quality: 1080, path: &path, size };
        core.0.store.save_file(&file).unwrap();
        core.save_settings(crate::Settings { compress: true, ..core.settings().unwrap() }).unwrap();
        let job = core.0.store.add_job(id, 1.0, None, 1080).unwrap().unwrap();
        (core.clone(), core.0.store.job(job).unwrap().unwrap(), path)
    }

    const ID: &str = "animego:/anime/1";

    fn loan(url: String) -> Loan {
        Loan {
            number: 1.0,
            url,
            voice: "AniDUB".into(),
            quality: 720,
            extension: "mkv".into(),
            compressed: true,
            poster: Some(std::sync::Arc::new(vec![0xff, 0xd8, 0xff, 0])),
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
        }
    }

    #[tokio::test]
    #[ignore = "нужен ffmpeg"]
    async fn episode_of_the_host_gets_into_the_library() {
        let folder = tempfile::tempdir().unwrap();
        let clip = folder.path().join("clip.mkv");
        let made = std::process::Command::new("ffmpeg").args(CLIP).arg(&clip).output().unwrap();
        assert!(made.status.success());
        let data: &'static [u8] = std::fs::read(&clip).unwrap().leak();
        let core = open_core(folder.path());
        core.remember(ID, "Кэйон!", None, Some(2009), "").unwrap();
        // Первый раз связь рвётся на середине, потом загрузка продолжается.
        let url = flaky_server(data, ["\"one\"", "\"one\""]).await;
        let mut events = core.events();
        assert_eq!(core.save_loans(ID, vec![loan(url.clone())]).unwrap(), 1);
        assert_eq!(core.save_loans(ID, vec![loan(url.clone())]).unwrap(), 0);
        let done = async {
            loop {
                if let Ok(Event::Job { job }) = events.recv().await
                    && matches!(job.state, JobState::Done | JobState::Failed)
                {
                    return job;
                }
            }
        };
        let job = tokio::time::timeout(Duration::from_secs(20), done).await.unwrap();
        assert_eq!((job.state, job.error), (JobState::Done, None));
        let title = core.library().unwrap().remove(0);
        assert_eq!((title.title.as_str(), title.year), ("Кэйон!", Some(2009)));
        assert!(title.poster_file.unwrap().ends_with("poster.jpg"));
        assert!(title.episodes[0].path.ends_with("Episode 01.steamdeck.mkv"));
        assert_eq!((title.episodes[0].voice.as_str(), title.episodes[0].quality), ("AniDUB", 720));
        assert_eq!(std::fs::read(&title.episodes[0].path).unwrap(), data);
        assert!(core.progress(ID, [1.0]).unwrap()[0].downloaded);
        assert_eq!(core.save_loans(ID, vec![loan(url)]).unwrap(), 0);
        assert!(lock(&core.0.queue.loans).is_empty());
    }

    /// Программу закрыли: после запуска она не качает с сайта то, что просили у хозяина.
    #[tokio::test]
    async fn unfinished_loan_waits_for_the_viewer() {
        let folder = tempfile::tempdir().unwrap();
        let core = open_core(folder.path());
        core.remember(ID, "Кэйон!", None, None, "").unwrap();
        let bad = Loan { extension: "../../a.exe".into(), ..loan(String::new()) };
        assert_eq!(core.save_loans(ID, vec![bad]).unwrap(), 0);
        core.save_loans(ID, vec![loan("http://127.0.0.1:1/".into())]).unwrap();
        core.shutdown().await;
        let job = core.jobs().unwrap().remove(0);
        assert_eq!(job.state, JobState::Failed);
        assert!(job.error.unwrap().contains("с сайта"));
    }

    const CLIP: [&str; 10] = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=1920x1080:duration=2:rate=24",
        "-f",
        "lavfi",
        "-i",
        "sine=duration=2",
        "-c:v",
        "mjpeg",
    ];

    #[tokio::test]
    #[ignore = "нужен ffmpeg с libx265"]
    async fn downloaded_episode_is_compressed() {
        let folder = tempfile::tempdir().unwrap();
        let (core, job, original) = ready_to_compress(folder.path(), &CLIP).await;
        core.compress(&job, &CancellationToken::new()).await.unwrap();
        let (path, voice, quality) = core.0.store.file_details(&job.title_id, 1.0).unwrap().unwrap();
        assert!(path.ends_with("Episode 01.steamdeck.mkv") && path.is_file() && !original.exists());
        assert_eq!((voice.as_str(), quality), ("AniDUB", 720));
        // Второй раз сжимать нечего.
        core.compress(&job, &CancellationToken::new()).await.unwrap();
        assert_eq!(core.0.store.file(&job.title_id, 1.0).unwrap(), Some(path));
    }

    #[tokio::test]
    #[ignore = "нужен ffmpeg с libx265"]
    async fn failed_compression_keeps_the_episode() {
        let folder = tempfile::tempdir().unwrap();
        // Без звука сжатие отказывается работать.
        let (core, job, original) =
            ready_to_compress(folder.path(), &[&CLIP[..4], &CLIP[8..]].concat()).await;
        assert!(core.compress(&job, &CancellationToken::new()).await.is_err());
        let stopped = CancellationToken::new();
        stopped.cancel();
        assert!(matches!(core.compress(&job, &stopped).await, Err(Error::Stopped)));
        assert_eq!(core.0.store.file(&job.title_id, 1.0).unwrap().as_ref(), Some(&original));
        assert_eq!(std::fs::read_dir(original.parent().unwrap()).unwrap().count(), 1);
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
