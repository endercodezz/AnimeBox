//! CdnVideoHub. На AnimeGO и Yummy Anime он встроен по-разному, дальше всё общее.

use regex::Regex;
use reqwest::Url;
use serde::Deserialize;
use std::{collections::HashMap, sync::LazyLock};

use super::capture;
use crate::{
    Error, Http, Result, Video, VideoKind,
    http::{json, text},
};

const API: &str = "https://plapi.cdnvideohub.com/api/v1/player/sv";

static ANIMEGO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https?://(?:www\.)?animego\.\w+/cdn-iframe/\d+/(?:([^/?]+)/)?(\d+)/(\d+)")
        .expect("выражение задано в коде")
});

pub fn is_yummy(url: &str) -> bool {
    url.contains("/iframeCVH.html?")
}

struct Request {
    publisher: String,
    aggregator: String,
    title: String,
    season: Option<u32>,
    episode: f64,
    voice: String,
}

pub async fn extract(http: &Http, url: &str) -> Result<Vec<Video>> {
    let request = if !is_yummy(url) {
        from_animego(url, &text(http.get(url).header("Referer", "https://animego.me")).await?)?
    } else {
        let page = text(http.get(url)).await?;
        let script = capture(&page, r#"(?i)<script[^>]+src="(/assets/[^"]*cvh[^"]*\.js)""#)
            .ok_or(Error::Parse("страница CVH"))?;
        let script =
            Url::parse(url).and_then(|base| base.join(script)).map_err(|_| Error::Parse("страница CVH"))?;
        from_yummy(url, &text(http.get(script.as_str())).await?)?
    };
    let playlist: Playlist = json(
        http.get(&format!("{API}/playlist")).query(&[
            ("pub", &request.publisher),
            ("aggr", &request.aggregator),
            ("id", &request.title),
        ]),
        "список CVH",
    )
    .await?;
    let id = find(&playlist, &request).ok_or(Error::NotFound)?;
    let answer: Answer = json(http.get(&format!("{API}/video/{id}")), "видео CVH").await?;
    Ok(videos(answer.sources))
}

fn query(url: &str, name: &str) -> Option<String> {
    Url::parse(url).ok()?.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

/// Озвучка в пути бывает и с пробелами, и с `%20`.
fn percent_decode(text: &str) -> String {
    let query = format!("https://a/?v={}", text.replace('+', "%2B"));
    self::query(&query, "v").unwrap_or_default()
}

fn from_animego(url: &str, page: &str) -> Result<Request> {
    let path = ANIMEGO.captures(url).ok_or(Error::Parse("адрес CVH"))?;
    let attribute = |name: &str| {
        capture(page, &format!(r#"<video-player[^>]*\s{name}="([^"]+)""#))
            .map(str::to_owned)
            .ok_or(Error::Parse("страница CVH"))
    };
    Ok(Request {
        publisher: attribute("data-publisher-id")?,
        aggregator: attribute("data-aggregator")?,
        title: attribute("data-title-id")?,
        season: path[2].parse().ok(),
        episode: path[3].parse().map_err(|_| Error::Parse("адрес CVH"))?,
        voice: match path.get(1) {
            Some(voice) => percent_decode(voice.as_str()),
            None => query(url, "dubbing").unwrap_or_default(),
        },
    })
}

fn from_yummy(url: &str, script: &str) -> Result<Request> {
    let parameter = |name| query(url, name).ok_or(Error::Parse("адрес CVH"));
    Ok(Request {
        publisher: capture(script, r#""data-publisher-id":\s*"?(\d+)"#)
            .ok_or(Error::Parse("скрипт CVH"))?
            .into(),
        aggregator: capture(script, r#""data-aggregator":\s*"([^"]+)""#)
            .ok_or(Error::Parse("скрипт CVH"))?
            .into(),
        title: parameter("anime_id")?,
        season: query(url, "season").and_then(|season| season.parse().ok()),
        episode: parameter("episode")?.parse().map_err(|_| Error::Parse("адрес CVH"))?,
        voice: parameter("dubbing_code")?,
    })
}

#[derive(Deserialize)]
struct Playlist {
    items: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    vk_id: String,
    voice_studio: Option<String>,
    season: Option<u32>,
    episode: Option<f64>,
}

fn find<'a>(playlist: &'a Playlist, request: &Request) -> Option<&'a str> {
    let same = |a: &str, b: &str| {
        let key = |text: &str| text.to_lowercase().replace([' ', '-', '_', '.'], "");
        key(a) == key(b)
    };
    playlist
        .items
        .iter()
        .find(|item| {
            item.episode == Some(request.episode)
                && (request.season.is_none() || item.season == request.season)
                && same(item.voice_studio.as_deref().unwrap_or_default(), &request.voice)
        })
        .map(|item| item.vk_id.as_str())
}

#[derive(Deserialize)]
struct Answer {
    sources: HashMap<String, Option<String>>,
}

fn videos(sources: HashMap<String, Option<String>>) -> Vec<Video> {
    let get = |name: &str| sources.get(name).cloned().flatten().filter(|url| !url.is_empty());
    let mut videos: Vec<_> = [
        ("mpeg4kUrl", 2160),
        ("mpeg2kUrl", 1440),
        ("mpegQhdUrl", 1440),
        ("mpegFullHdUrl", 1080),
        ("mpegHighUrl", 720),
        ("mpegMediumUrl", 480),
        ("mpegLowUrl", 360),
        ("mpegLowestUrl", 240),
        ("mpegTinyUrl", 144),
    ]
    .into_iter()
    .filter_map(|(name, quality)| Some(Video::new(VideoKind::Mp4, quality, get(name)?)))
    .collect();
    if videos.is_empty() {
        videos.extend(get("hlsUrl").map(|url| Video::new(VideoKind::Hls, 1080, url)));
        videos.extend(get("dashUrl").map(|url| Video::new(VideoKind::Dash, 1080, url)));
    }
    videos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animego_page_and_choice() {
        let url = "https://animego.me/cdn-iframe/60254/2/3?dubbing=Dream%20Cast";
        let page = r#"<video-player id="x" data-title-id="60254" data-publisher-id="746" ident="cvh" data-aggregator="mali"></video-player>"#;
        let request = from_animego(url, page).unwrap();
        assert_eq!((request.season, request.episode, request.voice.as_str()), (Some(2), 3.0, "Dream Cast"));
        let playlist: Playlist = serde_json::from_str(
            r#"{"items":[{"vkId":"1","voiceStudio":"DreamCast","season":1,"episode":3},
                         {"vkId":"2","voiceStudio":"DreamCast","season":2,"episode":3}]}"#,
        )
        .unwrap();
        assert_eq!(find(&playlist, &request), Some("2"));
    }

    #[test]
    fn animego_voice_in_the_path() {
        let page = r#"<video-player data-title-id="1" data-publisher-id="2" data-aggregator="mali">"#;
        for url in [
            "https://animego.me/cdn-iframe/1/Dream Cast/1/7",
            "https://animego.me/cdn-iframe/1/Dream%20Cast/1/7",
        ] {
            let request = from_animego(url, page).unwrap();
            assert_eq!(
                (request.season, request.episode, request.voice.as_str()),
                (Some(1), 7.0, "Dream Cast")
            );
        }
    }

    #[test]
    fn yummy_script() {
        let url = "https://ru.yummyani.me/iframeCVH.html?dubbing_code=Sanae&anime_id=339&episode=1";
        let request = from_yummy(url, r#"{"data-aggregator": "mali","data-publisher-id": 745}"#).unwrap();
        assert_eq!(
            (request.publisher.as_str(), request.title.as_str(), request.season),
            ("745", "339", None)
        );
    }

    #[test]
    fn quality_is_height() {
        let sources =
            [("mpeg4kUrl", "https://a/4"), ("mpegHighUrl", "https://a/7"), ("hlsUrl", "https://a/h")]
                .map(|(name, url)| (name.to_owned(), Some(url.to_owned())));
        let list = videos(sources.into_iter().collect());
        assert_eq!(list.iter().map(|v| v.quality).collect::<Vec<_>>(), [2160, 720]);
    }
}
