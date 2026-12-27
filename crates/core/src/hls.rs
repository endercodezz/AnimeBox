//! Загрузка HLS по кусочкам. Готовые кусочки лежат на диске, поэтому после обрыва или паузы
//! докачиваются только недостающие. В один файл их собирает ffmpeg по локальному плейлисту.

use std::{
    collections::HashMap,
    fmt::Write as _,
    path::Path,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::Duration,
};

use anicli::{Http, Video};
use futures_util::{StreamExt, stream};
use reqwest::{Response, Url};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::{Error, Result};

/// Столько кусочков одной серии качаем одновременно.
const PARALLEL: usize = 4;
const RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(3), Duration::from_secs(8)];
const VIDEO: &str = "video.m3u8";
const AUDIO: &str = "audio.m3u8";
/// От какой серии кусочки в папке.
const ORIGIN: &str = "origin.txt";

/// Что получилось скачать.
pub struct Pieces {
    /// Звук лежит в отдельном плейлисте.
    pub audio: bool,
    pub duration: f64,
    pub size: u64,
}

impl Pieces {
    pub fn playlists<'a>(&self, folder: &'a Path) -> impl Iterator<Item = std::path::PathBuf> + use<'a> {
        [Some(VIDEO), self.audio.then_some(AUDIO)].into_iter().flatten().map(|name| folder.join(name))
    }
}

/// Скачивает недостающие кусочки в `folder`. `None` — такой поток умеет только ffmpeg.
///
/// `origin` отличает одну озвучку от другой: сами плейлисты у них бывают одинаковыми.
pub async fn download(
    http: &Http,
    video: &Video,
    origin: &str,
    folder: &Path,
    stop: &CancellationToken,
    mut progress: impl FnMut(Option<f64>, u64),
) -> Result<Option<Pieces>> {
    let work = async {
        let Some((picture, sound)) = playlists(http, video).await? else {
            return Ok(None);
        };
        let mut origin = format!("{origin}\n{}", picture.origin);
        if let Some(sound) = &sound {
            origin += &sound.origin;
        }
        prepare(folder, &origin).await?;
        tokio::fs::write(folder.join(VIDEO), &picture.text).await?;
        if let Some(sound) = &sound {
            tokio::fs::write(folder.join(AUDIO), &sound.text).await?;
        }

        let duration = picture.duration;
        let total = duration + sound.as_ref().map_or(0.0, |sound| sound.duration);
        let audio = sound.is_some();
        let (mut ready, mut missing) = (0.0, Vec::new());
        let bytes = AtomicU64::new(0);
        for piece in picture.pieces.into_iter().chain(sound.into_iter().flat_map(|sound| sound.pieces)) {
            match tokio::fs::metadata(folder.join(&piece.name)).await {
                Ok(meta) => {
                    ready += piece.duration;
                    bytes.fetch_add(meta.len(), Relaxed);
                }
                Err(_) => missing.push(piece),
            }
        }
        let share = |ready: f64| (total > 0.0).then(|| (ready / total).min(1.0));
        progress(share(ready), bytes.load(Relaxed));

        let mut loads = stream::iter(missing)
            .map(|piece| async {
                let piece = piece;
                fetch(http, video, &piece, folder, &bytes).await?;
                Ok::<_, Error>(piece.duration)
            })
            .buffer_unordered(PARALLEL);
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                done = loads.next() => match done {
                    Some(duration) => ready += duration?,
                    None => break,
                },
            }
            progress(share(ready), bytes.load(Relaxed));
        }
        Ok(Some(Pieces { audio, duration, size: bytes.load(Relaxed) }))
    };
    tokio::select! {
        () = stop.cancelled() => Err(Error::Stopped),
        result = work => result,
    }
}

/// Чужие кусочки в серию попасть не должны.
async fn prepare(folder: &Path, origin: &str) -> Result<()> {
    let file = folder.join(ORIGIN);
    if tokio::fs::read_to_string(&file).await.is_ok_and(|saved| saved == origin) {
        return Ok(());
    }
    if folder.exists() {
        tokio::fs::remove_dir_all(folder).await?;
    }
    tokio::fs::create_dir_all(folder).await?;
    tokio::fs::write(file, origin).await?;
    Ok(())
}

async fn playlists(http: &Http, video: &Video) -> Result<Option<(Playlist, Option<Playlist>)>> {
    let (url, text) = load(http, video, &video.url).await?;
    let Some(master) = Master::parse(&text, video.quality) else {
        return Ok(Playlist::parse(&text, &url, "v").map(|playlist| (playlist, None)));
    };
    let nested = |link: String| {
        let address = allowed(&url, &link);
        async move { load(http, video, address?.as_str()).await }
    };
    let (address, text) = nested(master.video).await?;
    let Some(picture) = Playlist::parse(&text, &address, "v") else {
        return Ok(None);
    };
    let Some(audio) = master.audio else {
        return Ok(Some((picture, None)));
    };
    let (address, text) = nested(audio).await?;
    Ok(Playlist::parse(&text, &address, "a").map(|sound| (picture, Some(sound))))
}

/// Адрес возвращаем после переадресаций: от него считаются относительные ссылки.
async fn load(http: &Http, video: &Video, url: &str) -> Result<(Url, String)> {
    let response = request(http, video, url, None).await?;
    let address = response.url().clone();
    let text = response.text().await?;
    if !text.trim_start_matches('\u{feff}').starts_with("#EXTM3U") {
        return Err(anicli::Error::Parse("плейлист").into());
    }
    Ok((address, text))
}

async fn request(http: &Http, video: &Video, url: &str, range: Option<(u64, u64)>) -> Result<Response> {
    let mut request = http.get(url);
    for (name, value) in &video.headers {
        request = request.header(name, value);
    }
    if let Some((from, length)) = range {
        request = request.header("Range", format!("bytes={from}-{}", from + length - 1));
    }
    let response = request.send().await?;
    match (response.status().as_u16(), range) {
        (206, _) | (200..=299, None) => Ok(response),
        // Весь файл вместо куска нам не подходит.
        (status, _) => Err(Error::Download(format!("сервер ответил {status}"))),
    }
}

/// Кусочек появляется под своим именем, только когда скачан целиком.
async fn fetch(http: &Http, video: &Video, piece: &Piece, folder: &Path, bytes: &AtomicU64) -> Result<()> {
    let part = folder.join(format!("{}.tmp", piece.name));
    let mut attempt = 0;
    loop {
        let mut got = 0;
        let load = async {
            let response = request(http, video, piece.url.as_str(), piece.range).await?;
            let mut file = tokio::fs::File::create(&part).await?;
            let mut body = response.bytes_stream();
            while let Some(chunk) = body.next().await {
                let chunk = chunk?;
                file.write_all(&chunk).await?;
                got += chunk.len() as u64;
                bytes.fetch_add(chunk.len() as u64, Relaxed);
            }
            file.flush().await?;
            if got == 0 || piece.range.is_some_and(|(_, length)| length != got) {
                return Err(Error::Download("кусок серии пришёл не полностью".into()));
            }
            Ok(())
        };
        let Err(error) = load.await else {
            tokio::fs::rename(&part, folder.join(&piece.name)).await?;
            return Ok(());
        };
        bytes.fetch_sub(got, Relaxed);
        // Ответ с ошибкой значит, что ссылка устарела: нужна свежая, её возьмёт очередь.
        let network = matches!(error, Error::Site(_));
        let Some(delay) = RETRY_DELAYS.get(attempt).filter(|_| network) else {
            return Err(error);
        };
        attempt += 1;
        tokio::time::sleep(*delay).await;
    }
}

/// Плейлист приходит с чужого сайта: в локальную сеть и к файлам он вести не должен.
fn allowed(base: &Url, link: &str) -> Result<Url> {
    base.join(link)
        .ok()
        .filter(|url| {
            let same =
                url.scheme() == base.scheme() && url.host() == base.host() && url.port() == base.port();
            same || anicli::is_public_url(url.as_str())
        })
        .ok_or(Error::Site(anicli::Error::Parse("ссылка в плейлисте")))
}

struct Master {
    video: String,
    audio: Option<String>,
}

impl Master {
    /// Лучшее качество не выше `quality`. `None` — в плейлисте сразу кусочки.
    fn parse(text: &str, quality: u32) -> Option<Self> {
        let mut variants = Vec::new();
        let mut sounds = Vec::new();
        let mut waiting = None;
        for line in lines(text) {
            if let Some(list) = line.strip_prefix("#EXT-X-STREAM-INF:") {
                waiting = Some(attributes(list));
            } else if let Some(list) = line.strip_prefix("#EXT-X-MEDIA:") {
                sounds.push(attributes(list));
            } else if !line.starts_with('#')
                && let Some(list) = waiting.take()
            {
                let height = list.get("RESOLUTION").and_then(|size| size.split_once('x')?.1.parse().ok());
                let bandwidth = list.get("BANDWIDTH").and_then(|speed| speed.parse::<u64>().ok());
                variants.push((
                    height.unwrap_or(0_u32),
                    bandwidth.unwrap_or(0),
                    line,
                    list.get("AUDIO").copied(),
                ));
            }
        }
        let best = variants.iter().filter(|variant| variant.0 <= quality).max_by_key(|v| (v.0, v.1));
        let (_, _, video, group) = best.or_else(|| variants.iter().min_by_key(|v| (v.0, v.1)))?;
        let ours = |list: &&HashMap<&str, &str>| {
            list.get("TYPE") == Some(&"AUDIO") && group.is_some() && list.get("GROUP-ID") == group.as_ref()
        };
        let sound = sounds
            .iter()
            .filter(ours)
            .find(|list| list.get("DEFAULT") == Some(&"YES"))
            .or_else(|| sounds.iter().find(ours));
        // Без ссылки звук лежит вместе с видео.
        let audio = sound.and_then(|list| list.get("URI")).map(|link| (*link).to_owned());
        Some(Self { video: (*video).to_owned(), audio })
    }
}

#[derive(Debug, PartialEq)]
struct Piece {
    name: String,
    url: Url,
    /// Начало и длина, если кусочек — часть большого файла.
    range: Option<(u64, u64)>,
    duration: f64,
}

struct Playlist {
    /// Тот же плейлист, но с именами файлов вместо ссылок.
    text: String,
    pieces: Vec<Piece>,
    duration: f64,
    /// Подписи в ссылках каждый раз новые, а длительности и имена кусочков — нет.
    origin: String,
}

impl Playlist {
    /// `None`, если встретилось то, чего мы не умеем: прямой эфир, DRM, пропуски, чужие адреса.
    fn parse(text: &str, base: &Url, prefix: &str) -> Option<Self> {
        let mut list = Self { text: String::new(), pieces: Vec::new(), duration: 0.0, origin: String::new() };
        let (mut length, mut range, mut ended, mut fragments) = (None, None, false, false);
        // Где кончился прошлый кусочек этого же файла.
        let mut end: Option<(Url, u64)> = None;
        for line in lines(text) {
            let (tag, value) = line.split_once(':').unwrap_or((line, ""));
            match tag {
                _ if !line.starts_with('#') => {
                    let url = allowed(base, line).ok()?;
                    let range = match range.take() {
                        None => None,
                        Some((length, Some(from))) => Some((from, length)),
                        Some((length, None)) => Some((
                            end.take().filter(|(file, _)| *file == url).map_or(0, |(_, at)| at),
                            length,
                        )),
                    };
                    end = range.map(|(from, length)| (url.clone(), from + length));
                    let extension = if fragments { "m4s" } else { "ts" };
                    let name = list.add(prefix, extension, url, range, length.take()?);
                    list.line(&name);
                }
                "#EXTINF" => {
                    let seconds: f64 = value.split(',').next()?.trim().parse().ok()?;
                    length = Some(seconds).filter(|seconds| seconds.is_finite() && *seconds >= 0.0);
                    list.line(&format!("#EXTINF:{seconds},"));
                }
                "#EXT-X-BYTERANGE" => range = Some(byte_range(value)?),
                "#EXT-X-MAP" => {
                    let list_of = attributes(value);
                    let range = match list_of.get("BYTERANGE") {
                        Some(range) => {
                            byte_range(range).map(|(length, from)| Some((from.unwrap_or(0), length)))?
                        }
                        None => None,
                    };
                    let url = allowed(base, list_of.get("URI")?).ok()?;
                    let name = list.add(prefix, "mp4", url, range, 0.0);
                    list.line(&format!("#EXT-X-MAP:URI=\"{name}\""));
                    fragments = true;
                }
                "#EXT-X-KEY" => {
                    let list_of = attributes(value);
                    match *list_of.get("METHOD")? {
                        "NONE" => list.line("#EXT-X-KEY:METHOD=NONE"),
                        "AES-128" if list_of.get("KEYFORMAT").is_none_or(|format| *format == "identity") => {
                            let url = allowed(base, list_of.get("URI")?).ok()?;
                            let name = list.add(prefix, "key", url, None, 0.0);
                            let vector = match list_of.get("IV") {
                                Some(iv) if iv.chars().all(|c| c.is_ascii_alphanumeric()) => {
                                    format!(",IV={iv}")
                                }
                                Some(_) => return None,
                                None => String::new(),
                            };
                            list.line(&format!("#EXT-X-KEY:METHOD=AES-128,URI=\"{name}\"{vector}"));
                        }
                        _ => return None,
                    }
                }
                "#EXTM3U" | "#EXT-X-DISCONTINUITY" => list.line(tag),
                "#EXT-X-VERSION" | "#EXT-X-TARGETDURATION" | "#EXT-X-MEDIA-SEQUENCE" => {
                    list.line(&format!("{tag}:{}", value.trim().parse::<u64>().ok()?));
                }
                "#EXT-X-ENDLIST" => ended = true,
                "#EXT-X-GAP" | "#EXT-X-I-FRAMES-ONLY" | "#EXT-X-PART" | "#EXT-X-SKIP" => return None,
                _ => {}
            }
        }
        list.line("#EXT-X-ENDLIST");
        (ended && list.duration > 0.0).then_some(list)
    }

    fn line(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
    }

    /// Одинаковый ключ или заголовок нужен многим кусочкам, а качаем его один раз.
    fn add(
        &mut self,
        prefix: &str,
        extension: &str,
        url: Url,
        range: Option<(u64, u64)>,
        duration: f64,
    ) -> String {
        if duration == 0.0
            && let Some(known) = self.pieces.iter().find(|piece| piece.url == url && piece.range == range)
        {
            return known.name.clone();
        }
        let name = format!("{prefix}{:05}.{extension}", self.pieces.len());
        let file = url.path_segments().and_then(|mut parts| parts.next_back()).unwrap_or_default();
        let _ = writeln!(self.origin, "{name} {duration} {range:?} {file}");
        self.duration += duration;
        self.pieces.push(Piece { name: name.clone(), url, range, duration });
        name
    }
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|line| !line.is_empty())
}

/// `длина[@начало]`
fn byte_range(text: &str) -> Option<(u64, Option<u64>)> {
    let (length, from) = match text.trim().split_once('@') {
        Some((length, from)) => (length, Some(from.parse().ok()?)),
        None => (text.trim(), None),
    };
    let length = length.parse().ok().filter(|length| *length > 0)?;
    from.unwrap_or(0_u64).checked_add(length)?;
    Some((length, from))
}

/// `ИМЯ=значение,ИМЯ="значение, с запятой"`
fn attributes(mut text: &str) -> HashMap<&str, &str> {
    let mut list = HashMap::new();
    while let Some((name, rest)) = text.split_once('=') {
        let (value, tail) = match rest.strip_prefix('"') {
            Some(quoted) => {
                let (value, tail) = quoted.split_once('"').unwrap_or((quoted, ""));
                (value, tail.strip_prefix(',').unwrap_or(tail))
            }
            None => rest.split_once(',').unwrap_or((rest, "")),
        };
        list.insert(name.trim(), value);
        text = tail;
    }
    list
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, atomic::AtomicBool};

    use tokio::io::AsyncReadExt;

    use super::*;

    fn base() -> Url {
        Url::parse("https://cdn.example/show/01/list.m3u8?sign=1").unwrap()
    }

    #[test]
    fn links_become_local_names() {
        let text = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-MEDIA-SEQUENCE:1\n#EXTINF:6.000,\n./720.mp4:hls:seg-1.ts?s=1\n\
                    #EXTINF:4.5,\r\nEpisode 01.ts\n#EXT-X-ENDLIST\n";
        let list = Playlist::parse(text, &base(), "v").unwrap();
        assert_eq!(list.duration, 10.5);
        assert_eq!(list.pieces[0].url.as_str(), "https://cdn.example/show/01/720.mp4:hls:seg-1.ts?s=1");
        assert_eq!(list.pieces[1].url.as_str(), "https://cdn.example/show/01/Episode%2001.ts");
        assert_eq!(
            list.text,
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-MEDIA-SEQUENCE:1\n#EXTINF:6,\nv00000.ts\n#EXTINF:4.5,\nv00001.ts\n\
             #EXT-X-ENDLIST\n"
        );
        // Новая подпись — та же серия.
        let again = Playlist::parse(&text.replace("s=1", "s=2"), &base(), "v").unwrap();
        assert_eq!(again.origin, list.origin);
        let other = Playlist::parse(&text.replace("4.5", "4.6"), &base(), "v").unwrap();
        assert_ne!(other.origin, list.origin);
    }

    #[test]
    fn keys_headers_and_ranges() {
        let text = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k?a=1,2\",IV=0x01\n#EXT-X-MAP:URI=\"all.mp4\",BYTERANGE=\"100@0\"\n\
                    #EXTINF:5,\n#EXT-X-BYTERANGE:50@100\nall.mp4\n\
                    #EXT-X-KEY:METHOD=AES-128,URI=\"k?a=1,2\",IV=0x02\n#EXTINF:5,\n#EXT-X-BYTERANGE:70\nall.mp4\n#EXT-X-ENDLIST";
        let list = Playlist::parse(text, &base(), "v").unwrap();
        let ranges: Vec<_> = list.pieces.iter().map(|piece| (piece.name.as_str(), piece.range)).collect();
        assert_eq!(
            ranges,
            [
                ("v00000.key", None),
                ("v00001.mp4", Some((0, 100))),
                ("v00002.m4s", Some((100, 50))),
                ("v00003.m4s", Some((150, 70)))
            ]
        );
        assert!(list.text.contains("URI=\"v00000.key\",IV=0x02"));
        assert!(!list.text.contains("BYTERANGE"));
    }

    #[test]
    fn unknown_streams_are_left_to_ffmpeg() {
        let list = |body: &str| Playlist::parse(&format!("#EXTM3U\n{body}"), &base(), "v");
        assert!(list("#EXTINF:5,\na.ts\n#EXT-X-ENDLIST").is_some());
        for body in [
            "#EXTINF:5,\na.ts",
            "#EXT-X-ENDLIST",
            "a.ts\n#EXT-X-ENDLIST",
            "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"\n#EXTINF:5,\na.ts\n#EXT-X-ENDLIST",
            "#EXTINF:5,\nfile:///etc/passwd\n#EXT-X-ENDLIST",
            "#EXTINF:5,\nhttp://192.168.0.1/a.ts\n#EXT-X-ENDLIST",
            "#EXT-X-GAP\n#EXTINF:5,\na.ts\n#EXT-X-ENDLIST",
        ] {
            assert!(list(body).is_none(), "{body}");
        }
    }

    /// Отдаёт плейлист и три кусочка. Второй отдаёт, только когда разрешат. Считает запросы.
    async fn server(broken: Arc<AtomicBool>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0; 4096];
                let read = socket.read(&mut buffer).await.unwrap();
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let path = request.split(' ').nth(1).unwrap().split('?').next().unwrap().to_owned();
                let (status, body) = match path.as_str() {
                    "/list.m3u8" => (
                        "200 OK",
                        "#EXTM3U\n#EXTINF:5,\n1.ts\n#EXTINF:5,\n2.ts\n#EXTINF:5,\n3.ts\n#EXT-X-ENDLIST"
                            .to_owned(),
                    ),
                    "/2.ts" if broken.load(Relaxed) => ("403 Forbidden", String::new()),
                    piece => ("200 OK", format!("кусочек {piece}")),
                };
                seen.lock().unwrap().push(path);
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all((head + &body).as_bytes()).await.unwrap();
            }
        });
        (format!("http://{address}/list.m3u8?sign="), log)
    }

    #[tokio::test]
    async fn only_missing_pieces_are_loaded_again() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("Episode 01.part.pieces");
        let broken = Arc::new(AtomicBool::new(true));
        let (url, log) = server(broken.clone()).await;
        let http = Http::new(None).unwrap();
        let stop = CancellationToken::new();
        let video = |sign: &str| Video {
            url: format!("{url}{sign}"),
            kind: anicli::VideoKind::Hls,
            quality: 720,
            headers: Vec::new(),
        };
        let first = download(&http, &video("1"), "AniDUB", &folder, &stop, |_, _| ()).await;
        assert!(first.is_err());
        // Кто не успел до ошибки, скачается во второй раз; первый кусочек кладём сами.
        tokio::fs::write(folder.join("v00000.ts"), "готов").await.unwrap();

        broken.store(false, Relaxed);
        log.lock().unwrap().clear();
        let mut shares = Vec::new();
        let done =
            download(&http, &video("2"), "AniDUB", &folder, &stop, |share, _| shares.push(share.unwrap()))
                .await
                .unwrap()
                .unwrap();
        assert_eq!((done.duration, done.audio), (15.0, false));
        assert!(shares[0] >= 5.0 / 15.0 && *shares.last().unwrap() == 1.0);
        assert!(!log.lock().unwrap().contains(&"/1.ts".to_owned()));
        assert_eq!(std::fs::read_to_string(folder.join("v00000.ts")).unwrap(), "готов");
        assert_eq!(std::fs::read_to_string(folder.join("v00001.ts")).unwrap(), "кусочек /2.ts");

        // У другой озвучки такой же плейлист, но кусочки не её.
        download(&http, &video("3"), "AniLibria", &folder, &stop, |_, _| ()).await.unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("v00000.ts")).unwrap(), "кусочек /1.ts");
        stop.cancel();
        let stopped = download(&http, &video("4"), "AniLibria", &folder, &stop, |_, _| ()).await;
        assert!(matches!(stopped, Err(Error::Stopped)));
    }

    /// Раздаёт папку, как обычный сайт.
    async fn files(root: std::path::PathBuf) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0; 4096];
                let read = socket.read(&mut buffer).await.unwrap();
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let body = std::fs::read(root.join(&request.split(' ').nth(1).unwrap()[1..])).unwrap();
                let head =
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                socket.write_all(&[head.as_bytes(), &body].concat()).await.unwrap();
            }
        });
        format!("http://{address}")
    }

    /// Собирает поток, скачивает его и возвращает контрольные суммы картинки и звука до и после.
    async fn there_and_back(site: &Path, args: &[&str], list: &str) -> [String; 2] {
        let ffmpeg = |args: &[&str]| {
            let done = std::process::Command::new("ffmpeg").current_dir(site).args(args).output().unwrap();
            assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
            String::from_utf8(done.stdout).unwrap()
        };
        let source = "-y -f lavfi -i testsrc2=size=320x180:duration=12:rate=24 -f lavfi -i sine=duration=12 -g 48 -c:v libx264 -c:a aac";
        let source: Vec<_> = source.split(' ').collect();
        ffmpeg(&[&source[..], args, &["-hls_time", "2", "-hls_playlist_type", "vod"], &[list]].concat());

        let url = format!("{}/{}", files(site.to_owned()).await, list.replace("%v", "master"));
        let video = Video { url, kind: anicli::VideoKind::Hls, quality: 1080, headers: Vec::new() };
        let (folder, stop) = (site.join("pieces"), CancellationToken::new());
        let http = Http::new(None).unwrap();
        let pieces = download(&http, &video, "", &folder, &stop, |_, _| ()).await.unwrap().unwrap();
        assert!((pieces.duration - 12.0).abs() < 0.2, "{}", pieces.duration);
        let lists: Vec<_> = pieces.playlists(&folder).collect();
        crate::ffmpeg::join("ffmpeg".as_ref(), &lists, &site.join("done.mkv"), &stop).await.unwrap();

        let sums = |input: &[&str], sound: &str| {
            let output = [
                "-map",
                "0:v:0",
                "-map",
                sound,
                "-c:v",
                "rawvideo",
                "-c:a",
                "pcm_s16le",
                "-f",
                "streamhash",
                "-",
            ];
            ffmpeg(&[input, &output].concat())
        };
        let original = if pieces.audio {
            sums(&["-i", "v_0.m3u8", "-i", "v_1.m3u8"], "1:a:0")
        } else {
            sums(&["-allowed_extensions", "ALL", "-i", list], "0:a:0")
        };
        [original, sums(&["-i", "done.mkv"], "0:a:0")]
    }

    #[tokio::test]
    #[ignore = "нужен ffmpeg с libx264"]
    async fn joined_episode_matches_the_stream() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("site.key"), [7; 16]).unwrap();
        std::fs::write(home.path().join("keys"), "site.key\nsite.key\n").unwrap();
        let [before, after] = there_and_back(home.path(), &["-hls_key_info_file", "keys"], "list.m3u8").await;
        assert_eq!(before, after);

        let home = tempfile::tempdir().unwrap();
        let split =
            ["-map", "0:v", "-map", "1:a", "-hls_segment_type", "fmp4", "-master_pl_name", "v_master.m3u8"];
        let split = [&split[..], &["-var_stream_map", "v:0,agroup:s a:0,agroup:s,default:yes"]].concat();
        let [before, after] = there_and_back(home.path(), &split, "v_%v.m3u8").await;
        assert_eq!(before, after);
    }

    #[test]
    fn quality_and_sound_from_master() {
        let text = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x, y\",URI=\"other.m3u8\"\n\
                    #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",DEFAULT=YES,URI=\"sound.m3u8\"\n\
                    #EXT-X-STREAM-INF:BANDWIDTH=9,RESOLUTION=1920x1080,CODECS=\"av01,mp4a\",AUDIO=\"a\"\n1080.m3u8\n\
                    #EXT-X-STREAM-INF:BANDWIDTH=5,RESOLUTION=1280x720\n720.m3u8\n\
                    #EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=1,URI=\"i.m3u8\"\n";
        let pick = |quality| Master::parse(text, quality).map(|master| (master.video, master.audio)).unwrap();
        assert_eq!(pick(1080), ("1080.m3u8".into(), Some("sound.m3u8".into())));
        assert_eq!(pick(1079), ("720.m3u8".into(), None));
        assert_eq!(pick(480).0, "720.m3u8");
        assert!(Master::parse("#EXTM3U\n#EXTINF:5,\na.ts", 1080).is_none());
    }
}
