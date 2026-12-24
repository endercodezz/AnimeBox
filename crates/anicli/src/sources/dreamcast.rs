//! Dream Cast. Список серий лежит на странице в зашифрованном виде, а ключи к нему — в скрипте плеера.
//! Разбор шифра — barsikus007 и anicli-api.

use base64::{Engine, engine::general_purpose::STANDARD};
use scraper::Html;
use serde::Deserialize;
use serde_json::Value;

use super::{attribute, element_text, first, non_empty, number, plain_text, select};
use crate::{
    Episode, Error, Hit, Http, Link, Player, Result, Title, Video, VideoKind,
    http::{absolute, json, parse_json, percent_decode, text},
    players::capture,
};

const BASE: &str = "https://dreamerscast.com";
const LETTERS: &[u8; 52] = b"ABCDEFGHIJKLMabcdefghijklmNOPQRSTUVWXYZnopqrstuvwxyz";

pub async fn search(http: &Http, query: &str) -> Result<Vec<Hit>> {
    let form = [("search", query), ("status", ""), ("pageSize", "16"), ("pageNumber", "1")];
    let request = http.post(&format!("{BASE}/")).header("X-Requested-With", "XMLHttpRequest").form(&form);
    let answer: Answer = json(request, "поиск Dream Cast").await?;
    Ok(answer.releases.into_iter().map(Release::into_hit).collect())
}

pub async fn title(http: &Http, key: &str) -> Result<Title> {
    if !key.starts_with("/home/release/") {
        return Err(Error::NotFound);
    }
    let page = text(http.get(&format!("{BASE}{key}"))).await?;
    let mut title = parse_title(&page)?;
    // У анонсов плеера ещё нет.
    if let Some(playlist) = capture(&page, r#"new Playerjs\("(.*?)"\)"#) {
        let script =
            capture(&page, r#"src="(/js/playerjs[^"]*)""#).ok_or(Error::Parse("плеер Dream Cast"))?;
        title.episodes = parse_episodes(playlist, &text(http.get(&format!("{BASE}{script}"))).await?)?;
    }
    Ok(title)
}

#[derive(Deserialize)]
struct Answer {
    releases: Vec<Release>,
}

#[derive(Deserialize)]
struct Release {
    russian: Option<String>,
    original: String,
    image: Option<String>,
    dateissue: Option<u16>,
    url: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}

impl Release {
    fn into_hit(self) -> Hit {
        let russian = self.russian.as_deref().and_then(non_empty);
        Hit {
            key: self.url,
            original: russian.is_some().then(|| self.original.clone()),
            title: russian.unwrap_or(self.original),
            poster: self.image.as_deref().map(absolute),
            year: self.dateissue,
            kind: self.kind,
        }
    }
}

fn parse_title(page: &str) -> Result<Title> {
    let html = Html::parse_document(page);
    let root = html.root_element();
    let name =
        first(root, ".postInfo h3").and_then(element_text).ok_or(Error::Parse("название Dream Cast"))?;
    let (title, original) = match name.rsplit_once(" / ") {
        Some((title, original)) => (title.to_owned(), non_empty(original)),
        None => (name, None),
    };
    let links = |part: &str| {
        root.select(&select(&format!("a[href*='{part}']"))).filter_map(element_text).collect::<Vec<_>>()
    };
    Ok(Title {
        title,
        original,
        poster: attribute(root, ".details_poster img", "src").map(|url| absolute(&url)),
        year: links("dateissue=").first().and_then(|year| year.parse().ok()),
        description: first(root, ".postDesc")
            .map(|element| plain_text(&element.inner_html()))
            .unwrap_or_default(),
        genres: links("genre="),
        episodes: Vec::new(),
    })
}

fn parse_episodes(playlist: &str, script: &str) -> Result<Vec<Episode>> {
    let what = Error::Parse("серии Dream Cast");
    let playlist: Value = parse_json(&decode_playlist(playlist, script).ok_or(what)?, "серии Dream Cast")?;
    let items = match &playlist["file"] {
        // Единственная серия приходит строкой, а не списком.
        Value::String(file) => vec![(None, file.as_str())],
        Value::Array(items) => {
            items.iter().filter_map(|item| Some((item["title"].as_str(), item["file"].as_str()?))).collect()
        }
        _ => return Err(Error::Parse("серии Dream Cast")),
    };
    Ok(items
        .into_iter()
        .enumerate()
        .map(|(index, (name, file))| {
            let name = name.unwrap_or_default();
            let parsed = number(name.trim_start_matches(|c: char| !c.is_ascii_digit()));
            let named = !name.to_lowercase().contains("серия") && !name.is_empty();
            Episode {
                number: parsed.unwrap_or(index as f64 + 1.0),
                name: named.then(|| name.to_owned()),
                key: String::new(),
                players: vec![Player {
                    voice: "Dream Cast".into(),
                    host: "dreamcast".into(),
                    link: Link::Direct(videos(file)),
                    opening: None,
                    ending: None,
                }],
            }
        })
        .collect())
}

/// «https://…/manifest.mpd or https://…/master.m3u8». HLS надёжнее, поэтому он первый.
fn videos(file: &str) -> Vec<Video> {
    let mut videos: Vec<_> = file
        .split_whitespace()
        .filter(|word| word.starts_with("http"))
        .map(|url| {
            let kind = if url.ends_with(".mpd") { VideoKind::Dash } else { VideoKind::Hls };
            Video::new(kind, 1080, url).header("Referer", &format!("{BASE}/"))
        })
        .collect();
    videos.sort_by_key(|video| video.kind == VideoKind::Dash);
    videos
}

/// В строку вставлен мусор: `//` и ключ в base64. Ключи `bk0`…`bk4` записаны в настройках плеера.
fn decode_playlist(playlist: &str, script: &str) -> Option<String> {
    let script = unpack(script)?;
    let settings: Value =
        serde_json::from_str(&decode_settings(capture(&script, r"u:\s*\\'(#[01][^'\\]+)")?)?).ok()?;
    let mut text = playlist.get(2..)?.to_owned();
    for index in (0..5).rev() {
        if let Some(key) =
            settings[format!("bk{index}")].as_str().filter(|key| !matches!(*key, "" | "undefined"))
        {
            // Ключи состоят из букв и цифр, поэтому кодировать их для адреса не нужно.
            text = text.replace(&format!("//{}", STANDARD.encode(key)), "");
        }
    }
    Some(percent_decode(&String::from_utf8(STANDARD.decode(text).ok()?).ok()?))
}

/// Распаковывает скрипт `eval(function(p,a,c,k,e,d){…}('…',62,100,'…'.split('|'),0,{}))`:
/// каждое слово в нём — номер настоящего слова в словаре.
fn unpack(script: &str) -> Option<String> {
    let (_, packed) = script.split_once("return p}('")?;
    let (head, _) = packed.split_once("'.split('|')")?;
    let (head, words) = head.rsplit_once(",'")?;
    let (code, numbers) = head.rsplit_once("',")?;
    let base: usize = numbers.split(',').next()?.parse().ok()?;
    let words: Vec<_> = words.split('|').collect();

    let mut result = String::with_capacity(code.len() * 2);
    let outside = |c: char| !c.is_ascii_alphanumeric() && c != '_';
    for part in code.split_inclusive(outside) {
        let end = part.trim_end_matches(outside).len();
        let (word, rest) = part.split_at(end);
        let index = word.bytes().try_fold(0_usize, |total, byte| {
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'z' => byte - b'a' + 10,
                b'A'..=b'Z' => byte - b'A' + 36,
                _ => return None,
            };
            total.checked_mul(base)?.checked_add(digit.into())
        });
        let real = index
            .filter(|_| !word.is_empty())
            .and_then(|index| words.get(index))
            .filter(|word| !word.is_empty());
        result.push_str(real.unwrap_or(&word));
        result.push_str(rest);
    }
    Some(result)
}

/// `#0` — base64 со своим порядком букв, `#1` — то же со сдвигом алфавита.
fn decode_settings(code: &str) -> Option<String> {
    // Сдвиг получается из строки, зашитой в плеер.
    let shift = if code.starts_with("#1") { 24 } else { 0 };
    let standard = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let text: String = code
        .get(2..)?
        .bytes()
        .map(|byte| match LETTERS.iter().position(|letter| *letter == byte) {
            Some(place) => standard[(place + shift) % 52] as char,
            // Плюс в коде записан решёткой.
            None if byte == b'#' => '+',
            None => byte as char,
        })
        .collect();
    String::from_utf8(STANDARD.decode(text).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = include_str!("../../tests/fixtures/dreamcast_title.html");
    const SCRIPT: &str = include_str!("../../tests/fixtures/dreamcast_player.js");

    #[test]
    fn search_answer() {
        let answer: Answer =
            parse_json(include_str!("../../tests/fixtures/dreamcast_search.json"), "").unwrap();
        let hit = answer.releases.into_iter().next().unwrap().into_hit();
        assert_eq!(hit.key, "/home/release/554-re-zero-kara-hajimeru-isekai-seikatsu-4");
        assert_eq!(hit.original.as_deref(), Some("Re:Zero kara Hajimeru Isekai Seikatsu 4th Season"));
        assert_eq!(hit.year, Some(2026));
        assert!(hit.title.starts_with("Re:Zero. Жизнь"));
        assert!(hit.poster.unwrap().starts_with("https://cache.dreamerscast.com/"));
    }

    #[test]
    fn title_page() {
        let title = parse_title(PAGE).unwrap();
        assert_eq!(title.title, "Re:Zero. Жизнь с нуля в альтернативном мире 4");
        assert_eq!(title.original.as_deref(), Some("Re:Zero kara Hajimeru Isekai Seikatsu 4th Season"));
        assert_eq!((title.year, title.genres[0].as_str()), (Some(2026), "Психологическое"));
        assert!(title.description.contains("Субару") && title.poster.is_some());
        assert!(matches!(parse_title("<html></html>"), Err(Error::Parse(_))));
    }

    #[test]
    fn plus_is_written_as_a_hash() {
        assert_eq!(decode_settings("#0Sn4#").as_deref(), Some("~~>"));
    }

    #[test]
    fn encrypted_episodes() {
        let playlist = capture(PAGE, r#"new Playerjs\("(.*?)"\)"#).unwrap();
        let episodes = parse_episodes(playlist, SCRIPT).unwrap();
        assert_eq!(episodes.iter().map(|episode| episode.number).collect::<Vec<_>>(), [1.0, 2.0]);
        let Link::Direct(videos) = &episodes[0].players[0].link else { panic!() };
        assert_eq!((videos[0].kind, videos[1].kind), (VideoKind::Hls, VideoKind::Dash));
        assert!(videos[0].url.ends_with("/master.m3u8"));
        assert!(matches!(parse_episodes(playlist, "var a = 1"), Err(Error::Parse(_))));
    }
}
