//! Выбор озвучки, плеера и качества.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use anicli::{Link, Player, Segment, Video};
use serde::Serialize;
use tokio::time::timeout;

use crate::{Core, Error, Result, lock, parse_id};

const EXTRACT_TIMEOUT: Duration = Duration::from_secs(30);
const FAILURE_MEMORY: Duration = Duration::from_secs(30 * 60);
/// Сколько озвучек пробуем, если пользователь не выбрал сам.
const AUTO_VOICES: usize = 4;

#[derive(Clone, Debug, Serialize)]
pub struct Voice {
    pub name: String,
    pub subtitles: bool,
}

/// Что передать плееру.
#[derive(Clone, Debug, Serialize)]
pub struct Playable {
    /// Ссылка или путь к файлу.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub local: bool,
    pub voice: String,
    pub host: String,
    pub quality: u32,
    /// Какие ещё качества есть у этого плеера, от лучшего к худшему.
    pub qualities: Vec<u32>,
    /// Где остановились в прошлый раз.
    pub position: f64,
    pub opening: Option<Segment>,
    pub ending: Option<Segment>,
}

impl Playable {
    /// Готовый файл: выбирать качество и плеер не из чего.
    pub fn ready(url: String, local: bool, voice: String, quality: u32, position: f64) -> Self {
        Self {
            url,
            headers: Vec::new(),
            local,
            voice,
            host: String::new(),
            quality,
            qualities: vec![quality],
            position,
            opening: None,
            ending: None,
        }
    }
}

pub struct Stream {
    pub video: Video,
    pub player: Player,
    pub qualities: Vec<u32>,
}

impl Core {
    /// Озвучки серии: сначала та, что смотрели в прошлый раз, потом остальные в порядке сайта.
    /// Субтитры — в конце или в начале, как выбрано в настройках.
    pub async fn voices(&self, id: &str, number: f64) -> Result<Vec<Voice>> {
        let players = self.load_players(id, number).await?;
        let order =
            voice_order(&players, self.0.store.last_voice(id)?.as_deref(), self.settings()?.subtitles_first);
        Ok(order.into_iter().map(|name| Voice { subtitles: is_subtitles(&name), name }).collect())
    }

    /// Скачанная серия открывается с диска, остальные — с сайта.
    /// Без `quality` берём качество из настроек.
    pub async fn play(
        &self,
        id: &str,
        number: f64,
        voice: Option<&str>,
        quality: Option<u32>,
    ) -> Result<Playable> {
        let position = self.place(id, number)?;
        let file = self.0.store.file_details(id, number)?.filter(|(path, ..)| path.is_file());
        let local = |(path, voice, quality): (PathBuf, String, u32)| {
            Playable::ready(path.to_string_lossy().into_owned(), true, voice, quality, position)
        };
        let (file, other) = match file {
            Some(file) if voice.is_none_or(|voice| voice_key(voice) == voice_key(&file.1)) => {
                (Some(file), None)
            }
            other => (None, other),
        };
        if let Some(file) = file {
            return Ok(local(file));
        }
        let quality = quality.unwrap_or(self.settings()?.quality);
        let stream = match (self.resolve(id, number, voice, quality).await, other) {
            // Без сети лучше скачанная серия в другой озвучке, чем никакая.
            (Err(Error::Site(anicli::Error::Network(_) | anicli::Error::Timeout)), Some(other)) => {
                return Ok(local(other));
            }
            (stream, _) => stream?,
        };
        Ok(Playable {
            url: stream.video.url,
            headers: stream.video.headers,
            local: false,
            voice: stream.player.voice,
            host: stream.player.host,
            quality: stream.video.quality,
            qualities: stream.qualities,
            position,
            opening: stream.player.opening,
            ending: stream.player.ending,
        })
    }

    /// Где остановились. Досмотренную серию начинаем сначала.
    pub fn place(&self, id: &str, number: f64) -> Result<f64> {
        let saved = self.0.store.positions(id)?.into_iter().find(|saved| saved.number == number);
        Ok(saved.filter(|saved| saved.position / saved.duration < 0.95).map_or(0.0, |saved| saved.position))
    }

    /// Плеер дал ссылку, но видео не открылось: в следующий раз пробуем другой.
    pub fn report_failure(&self, host: &str) {
        let mut failures = lock(&self.0.failures);
        let entry = failures.entry(host.to_owned()).or_insert((0, Instant::now()));
        *entry = (entry.0 + 1, Instant::now());
    }

    fn penalty(&self, host: &str) -> u32 {
        let base = match host {
            "kodik" | "aniliberty" | "animevost" | "dreamcast" | "sameband" | "animelib" => 0,
            "aniboom" => 1,
            "aksor" | "csst" => 3,
            // Сейчас чаще всего отказывает, а каждая попытка — несколько запросов.
            "cvh" => 6,
            "sibnet" => 8,
            _ => 5,
        };
        let failures = lock(&self.0.failures);
        let recent = failures.get(host).filter(|(_, when)| when.elapsed() < FAILURE_MEMORY);
        base + recent.map_or(0, |(count, _)| 10 * count.min(&5))
    }

    async fn load_players(&self, id: &str, number: f64) -> Result<Vec<Player>> {
        let cache_key = format!("{id}#{number}");
        if let Some(players) = self.0.players.get(&cache_key) {
            return Ok(players);
        }
        let (source, _) = parse_id(id)?;
        let title = self.load_title(id).await?;
        let episode =
            title.episodes.iter().find(|episode| episode.number == number).ok_or(Error::NoEpisode)?;
        let players = self.client().players(source, episode).await?;
        self.0.players.set(&cache_key, &players);
        Ok(players)
    }

    /// Рабочая ссылка. Выбранная вручную озвучка другой не подменяется.
    pub(crate) async fn resolve(
        &self,
        id: &str,
        number: f64,
        voice: Option<&str>,
        quality: u32,
    ) -> Result<Stream> {
        let players = self.load_players(id, number).await?;
        let last = self.0.store.last_voice(id)?;
        let voices = match voice {
            Some(voice) if players.iter().any(|p| voice_key(&p.voice) == voice_key(voice)) => {
                vec![voice.to_owned()]
            }
            Some(voice) => return Err(Error::NoVoice(voice.to_owned())),
            None => {
                let mut voices = voice_order(&players, last.as_deref(), self.settings()?.subtitles_first);
                voices.truncate(AUTO_VOICES);
                voices
            }
        };
        let client = self.client();
        let mut reason = String::from("нет подходящих плееров");
        for voice in voices {
            let mut candidates: Vec<_> =
                players.iter().filter(|player| voice_key(&player.voice) == voice_key(&voice)).collect();
            candidates.sort_by_key(|player| self.penalty(&player.host));
            for player in candidates {
                let answer = timeout(EXTRACT_TIMEOUT, client.videos(player)).await;
                match answer.unwrap_or(Err(anicli::Error::Timeout)) {
                    Ok(videos) => {
                        let qualities = qualities(&videos);
                        if let Some(video) = pick(videos, quality) {
                            return Ok(Stream { video, player: player.clone(), qualities });
                        }
                    }
                    Err(error) => {
                        tracing::warn!("{} ({}): {error}", player.host, player.voice);
                        reason = format!("{} — {error}", player.host);
                        if matches!(player.link, Link::Embed(_)) && !matches!(error, anicli::Error::NotFound)
                        {
                            self.report_failure(&player.host);
                        }
                    }
                }
            }
        }
        // Список плееров мог устареть.
        self.0.players.remove(&format!("{id}#{number}"));
        Err(Error::NoStream(reason))
    }
}

/// Сайты пишут одно название по-разному: «Озвучка AniLibria», «Anilibria», «Dream Cast», «DreamCast».
pub(crate) fn voice_key(name: &str) -> String {
    let name = name.trim().to_lowercase();
    let name = name.strip_prefix("озвучка ").unwrap_or(&name);
    name.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn is_subtitles(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("субтитр") || name.contains("subtitle")
}

fn voice_order(players: &[Player], last: Option<&str>, subtitles_first: bool) -> Vec<String> {
    let mut voices: Vec<String> = Vec::new();
    for player in players {
        if !voices.iter().any(|voice| voice_key(voice) == voice_key(&player.voice)) {
            voices.push(player.voice.clone());
        }
    }
    let last = last.map(voice_key);
    // Другой вид сам включается, только если выбранного в настройках нет.
    voices.sort_by_key(|voice| {
        (last.as_ref() != Some(&voice_key(voice)), is_subtitles(voice) != subtitles_first)
    });
    voices
}

fn qualities(videos: &[Video]) -> Vec<u32> {
    let mut list: Vec<_> = videos.iter().map(|video| video.quality).collect();
    list.sort_unstable_by(|a, b| b.cmp(a));
    list.dedup();
    list
}

/// Ближайшее качество не выше желаемого, а если такого нет — самое низкое.
fn pick(videos: Vec<Video>, quality: u32) -> Option<Video> {
    let best = videos.iter().map(|video| video.quality).filter(|q| *q <= quality).max();
    let target = best.or_else(|| videos.iter().map(|video| video.quality).min())?;
    videos.into_iter().find(|video| video.quality == target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anicli::VideoKind;

    fn player(voice: &str) -> Player {
        Player {
            voice: voice.into(),
            host: "kodik".into(),
            link: Link::Embed(String::new()),
            opening: None,
            ending: None,
        }
    }

    #[test]
    fn same_voice_under_different_names() {
        assert_eq!(voice_key("Озвучка AniLibria"), voice_key("Anilibria"));
        assert_eq!(voice_key("Dream Cast"), voice_key("DreamCast"));
        assert_ne!(voice_key("AniDUB"), voice_key("AniLibria"));
    }

    #[test]
    fn order_last_then_preferred_kind_then_site() {
        let players = ["Субтитры", "AniDUB", "AniLibria", "anidub", "SHIZA"].map(player);
        assert_eq!(voice_order(&players, Some("Shiza"), false), ["SHIZA", "AniDUB", "AniLibria", "Субтитры"]);
        // Прошлый выбор важнее настройки.
        assert_eq!(voice_order(&players, Some("Shiza"), true), ["SHIZA", "Субтитры", "AniDUB", "AniLibria"]);
        assert_eq!(voice_order(&players, None, true), ["Субтитры", "AniDUB", "AniLibria", "SHIZA"]);
        assert_eq!(voice_order(&players[1..3], None, true), ["AniDUB", "AniLibria"]);
    }

    #[tokio::test]
    async fn without_network_another_voice_plays_from_disk() {
        let root = tempfile::tempdir().unwrap();
        let paths = crate::Paths {
            data: root.path().join("data"),
            library: root.path().join("library"),
            ffmpeg: "ffmpeg".into(),
        };
        let core = Core::open(paths).unwrap();
        // Такой прокси не отвечает, как и сеть в поезде.
        let settings = core.settings().unwrap();
        core.save_settings(crate::Settings { proxy: Some("http://127.0.0.1:1".into()), ..settings }).unwrap();
        let id = "animego:/anime/keyon-1";
        core.0.store.save_title(id, &anicli::Title::default()).unwrap();
        let path = root.path().join("library/Episode 01.mkv");
        std::fs::write(&path, "видео").unwrap();
        let file =
            crate::store::NewFile { id, number: 1.0, voice: "AniDUB", quality: 720, path: &path, size: 1 };
        core.0.store.save_file(&file).unwrap();
        let found = core.play(id, 1.0, Some("AniLibria"), None).await.unwrap();
        assert!(found.local && found.voice == "AniDUB");
        assert!(core.play(id, 2.0, Some("AniLibria"), None).await.is_err());
    }

    #[test]
    fn quality_choice() {
        let video = |quality| Video { url: String::new(), kind: VideoKind::Hls, quality, headers: vec![] };
        let list = vec![video(720), video(480), video(360)];
        for (wanted, expected) in [(1080, 720), (480, 480), (500, 480), (240, 360)] {
            assert_eq!(pick(list.clone(), wanted).unwrap().quality, expected);
        }
        assert!(pick(Vec::new(), 720).is_none());
        assert_eq!(qualities(&[video(360), video(720), video(720)]), [720, 360]);
    }
}
