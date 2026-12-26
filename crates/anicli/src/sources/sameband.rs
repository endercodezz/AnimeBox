//! SameBand: своя озвучка, HLS на том же сайте.

use reqwest::Url;
use scraper::Html;
use serde::Deserialize;

use super::{attribute, element_text, first, number, plain_text, select};
use crate::{
    Episode, Error, Hit, Http, Link, Player, Result, Title, Video, VideoKind,
    http::{parse_json, text},
    players::capture,
};

const BASE: &str = "https://sameband.studio";

pub async fn search(http: &Http, query: &str) -> Result<Vec<Hit>> {
    let form = [
        ("do", "search"),
        ("subaction", "search"),
        ("search_start", "0"),
        ("full_search", "0"),
        ("result_from", "1"),
        ("story", query),
    ];
    parse_search(&text(http.post(&format!("{BASE}/index.php?do=search")).form(&form)).await?)
}

pub async fn title(http: &Http, key: &str) -> Result<Title> {
    if !key.starts_with("/anime/") {
        return Err(Error::NotFound);
    }
    let (mut title, player) = parse_title(&text(http.get(&link(key)?)).await?)?;
    if let Some(player) = player {
        let page = text(http.get(&link(&player)?)).await?;
        let list = capture(&page, r#"Playerjs[^>]+?file:\s*["']([^"']+)["']"#)
            .ok_or(Error::Parse("плеер SameBand"))?;
        // У фильма вместо списка сразу лежат ссылки.
        title.episodes = if list.starts_with('[') {
            vec![episode(1.0, None, list)?]
        } else {
            parse_episodes(&text(http.get(&link(list)?)).await?)?
        };
    }
    Ok(title)
}

/// В путях встречаются пробелы и кириллица.
fn link(path: &str) -> Result<String> {
    let base = Url::parse(BASE).expect("адрес задан в коде");
    Ok(base.join(path).map_err(|_| Error::Parse("ссылка SameBand"))?.into())
}

fn parse_search(page: &str) -> Result<Vec<Hit>> {
    if !page.contains("SameBand") {
        return Err(Error::Parse("поиск SameBand"));
    }
    let html = Html::parse_document(page);
    let mut hits = Vec::new();
    for item in html.select(&select("article.shortstory .poster")) {
        let url = attribute(item, "a.image", "href").ok_or(Error::Parse("поиск SameBand"))?;
        let about: Vec<_> = item.select(&select(".info-original")).filter_map(element_text).collect();
        hits.push(Hit {
            key: url.replace(BASE, ""),
            title: item.attr("title").ok_or(Error::Parse("поиск SameBand"))?.trim().to_owned(),
            original: None,
            poster: attribute(item, "a.image img", "src").and_then(|path| link(&path).ok()),
            year: about.iter().find_map(|text| capture(text, r"\b((?:19|20)\d\d)\b")?.parse().ok()),
            kind: None,
        });
    }
    Ok(hits)
}

/// Тайтл без серий и адрес страницы плеера, если он уже есть.
fn parse_title(page: &str) -> Result<(Title, Option<String>)> {
    let html = Html::parse_document(page);
    let root = html.root_element();
    let title = Title {
        title: first(root, "h1").and_then(element_text).ok_or(Error::Parse("название SameBand"))?,
        original: None,
        poster: attribute(root, ".image > img", "src").and_then(|path| link(&path).ok()),
        year: root
            .select(&select(".first-info span"))
            .filter_map(element_text)
            .find_map(|text| text.parse().ok().filter(|year| (1900..2100).contains(year))),
        description: first(root, ".limiter")
            .map(|element| plain_text(&element.inner_html()))
            .unwrap_or_default(),
        genres: root.select(&select("a[href*='/xfsearch/janr/']")).filter_map(element_text).collect(),
        episodes: Vec::new(),
    };
    Ok((title, attribute(root, ".player .player-content iframe", "src")))
}

#[derive(Deserialize)]
struct Item {
    title: String,
    file: String,
}

fn parse_episodes(body: &str) -> Result<Vec<Episode>> {
    let items: Vec<Item> = parse_json(body.trim_start_matches('\u{feff}'), "серии SameBand")?;
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            // Перед названием — картинка и длительность: `<img …><div …>24:59</div>Серия 01`.
            let name = plain_text(item.title.rsplit("</div>").next().unwrap_or_default());
            let parsed = number(name.trim_start_matches(|c: char| !c.is_ascii_digit()));
            let named = !name.to_lowercase().contains("серия") && !name.is_empty();
            episode(parsed.unwrap_or(index as f64 + 1.0), named.then_some(name), &item.file)
        })
        .collect()
}

/// `[480p]/v/anime/….m3u8,[720p]/v/anime/….m3u8`
fn episode(number: f64, name: Option<String>, file: &str) -> Result<Episode> {
    let mut videos = Vec::new();
    for part in file.split(",[") {
        let (quality, path) =
            part.trim_start_matches('[').split_once("p]").ok_or(Error::Parse("видео SameBand"))?;
        let quality = quality.parse().map_err(|_| Error::Parse("видео SameBand"))?;
        let kind = if path.ends_with(".mp4") { VideoKind::Mp4 } else { VideoKind::Hls };
        videos.push(Video::new(kind, quality, link(path)?).header("Referer", &format!("{BASE}/")));
    }
    videos.reverse();
    let player = Player {
        voice: "SameBand".into(),
        host: "sameband".into(),
        link: Link::Direct(videos),
        opening: None,
        ending: None,
    };
    Ok(Episode { number, name, key: String::new(), players: vec![player] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_page() {
        let hits = parse_search(include_str!("../../tests/fixtures/sameband_search.html")).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(
            (hits[0].key.as_str(), hits[0].title.as_str()),
            ("/anime/20-gospozha-kaguja-3.html", "Госпожа Кагуя 3")
        );
        assert_eq!(hits[0].year, Some(2022));
        assert_eq!(hits[0].poster.as_deref(), Some("https://sameband.studio/v/posters/IMG_4829.webp"));
        assert!(matches!(parse_search("<html>Проверка браузера</html>"), Err(Error::Parse(_))));
    }

    #[test]
    fn title_page() {
        let (title, player) = parse_title(include_str!("../../tests/fixtures/sameband_title.html")).unwrap();
        assert_eq!((title.title.as_str(), title.year), ("Госпожа Кагуя 3", Some(2022)));
        assert!(title.description.contains("Любовь — это война"));
        assert!(!title.genres.is_empty() && title.poster.is_some());
        assert_eq!(player.as_deref(), Some("/v/play/Kaguya-sama_wa_Kokurasetai_-_Ultra_Romantic.html"));
    }

    #[test]
    fn episodes() {
        let list = parse_episodes(include_str!("../../tests/fixtures/sameband_list.json")).unwrap();
        assert_eq!((list[1].number, &list[1].name), (2.0, &None));
        let Link::Direct(videos) = &list[0].players[0].link else { panic!() };
        assert_eq!(videos.iter().map(|video| video.quality).collect::<Vec<_>>(), [1080, 720, 480]);
        assert!(videos[0].url.starts_with("https://sameband.studio/v/anime/Kaguya-sama%20wa%20"));
        assert!(videos[0].url.ends_with("_r1080p.m3u8"));
    }
}
