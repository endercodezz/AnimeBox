use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use super::{number, plain_text};
use crate::{
    Episode, Error, Hit, Http, Link, Player, Result, Segment, Title,
    http::{absolute, parse_json, text},
    players::host_label,
};

const API: &str = "https://api.yani.tv";

pub async fn search(http: &Http, query: &str) -> Result<Vec<Hit>> {
    let request = http.get(&format!("{API}/anime")).query(&[("q", query), ("offset", "0"), ("limit", "20")]);
    let items: Vec<Item> = parse_answer(&text(request).await?)?;
    Ok(items.into_iter().map(Item::into_hit).collect())
}

pub async fn title(http: &Http, key: &str) -> Result<Title> {
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        return Err(Error::NotFound);
    }
    let item: Item = parse_answer(&text(http.get(&format!("{API}/anime/{key}"))).await?)?;
    // Серии отдают только по номеру.
    let videos = text(http.get(&format!("{API}/anime/{}/videos", item.anime_id))).await?;
    Ok(Title {
        poster: item
            .poster
            .as_ref()
            .and_then(|poster| poster.fullsize.as_deref())
            .map(absolute)
            .or_else(|| item.poster()),
        title: item.title,
        original: item.other_titles.into_iter().next(),
        year: item.year,
        description: plain_text(&item.description.unwrap_or_default()),
        genres: item.genres.into_iter().map(|genre| genre.title).collect(),
        episodes: parse_episodes(parse_answer(&videos)?),
    })
}

#[derive(Deserialize)]
struct Answer<T> {
    response: Option<T>,
    /// Ошибки приходят с кодом 200.
    error: Option<Value>,
}

fn parse_answer<T: DeserializeOwned>(body: &str) -> Result<T> {
    let answer: Answer<T> = parse_json(body, "ответ Yummy Anime")?;
    if answer.error.is_some() {
        return Err(Error::Site("Yummy Anime сообщил об ошибке".into()));
    }
    answer.response.ok_or(Error::Parse("ответ Yummy Anime"))
}

#[derive(Deserialize)]
struct Item {
    anime_id: u64,
    /// Имя в адресе страницы. Оно же ключ: по нему тайтлы хранила версия 2.0.
    anime_url: String,
    title: String,
    description: Option<String>,
    year: Option<u16>,
    poster: Option<Poster>,
    #[serde(rename = "type")]
    kind: Option<Kind>,
    #[serde(default)]
    genres: Vec<Genre>,
    #[serde(default)]
    other_titles: Vec<String>,
}

#[derive(Deserialize)]
struct Poster {
    big: Option<String>,
    /// Исходный, около 1200 точек в ширину. В списках хватает `big`.
    fullsize: Option<String>,
}

#[derive(Deserialize)]
struct Kind {
    name: Option<String>,
}

#[derive(Deserialize)]
struct Genre {
    title: String,
}

impl Item {
    fn poster(&self) -> Option<String> {
        self.poster.as_ref()?.big.as_deref().map(absolute)
    }

    fn into_hit(self) -> Hit {
        Hit {
            poster: self.poster(),
            key: self.anime_url,
            title: self.title,
            original: None,
            year: self.year,
            kind: self.kind.and_then(|kind| kind.name),
        }
    }
}

#[derive(Deserialize)]
struct RawVideo {
    number: String,
    iframe_url: String,
    data: Data,
    skips: Option<Skips>,
}

#[derive(Deserialize)]
struct Data {
    dubbing: String,
}

#[derive(Default, Deserialize)]
struct Skips {
    opening: Option<Mark>,
    ending: Option<Mark>,
}

#[derive(Deserialize)]
struct Mark {
    time: f64,
    length: f64,
}

impl Mark {
    fn segment(self) -> Option<Segment> {
        (self.length > 0.0).then_some(Segment { start: self.time, end: self.time + self.length })
    }
}

fn parse_episodes(videos: Vec<RawVideo>) -> Vec<Episode> {
    let mut episodes: Vec<Episode> = Vec::new();
    for video in videos {
        let url = absolute(&video.iframe_url);
        // Плеер Alloha не поддерживается.
        if url.contains("alloha") {
            continue;
        }
        let number = number(&video.number).unwrap_or(1.0);
        let skips = video.skips.unwrap_or_default();
        let player = Player {
            voice: video.data.dubbing,
            host: host_label(&url),
            link: Link::Embed(url),
            opening: skips.opening.and_then(Mark::segment),
            ending: skips.ending.and_then(Mark::segment),
        };
        match episodes.iter_mut().find(|episode| episode.number == number) {
            Some(episode) => episode.players.push(player),
            None => episodes.push(Episode { number, name: None, key: String::new(), players: vec![player] }),
        }
    }
    episodes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_and_videos() {
        let items: Vec<Item> = parse_answer(include_str!("../../tests/fixtures/yummy_search.json")).unwrap();
        let hit = items.into_iter().next().unwrap().into_hit();
        assert_eq!((hit.key.as_str(), hit.title.as_str()), ("naruto-tv-1", "Наруто"));
        assert!(hit.poster.unwrap().starts_with("https://static.yani.tv/"));

        let episodes =
            parse_episodes(parse_answer(include_str!("../../tests/fixtures/yummy_videos.json")).unwrap());
        assert_eq!(episodes[0].number, 1.0);
        assert!(episodes[0].players.iter().all(|player| player.host != "alloha"));
        assert!(episodes[0].players.iter().any(|player| player.host == "kodik"));
    }

    #[test]
    fn half_episode_stays_separate() {
        let body = r#"{"response":[
            {"number":"12","iframe_url":"//kodikplayer.com/a","data":{"dubbing":"A"},"skips":null},
            {"number":"12.5","iframe_url":"//kodikplayer.com/b","data":{"dubbing":"A"},"skips":null}]}"#;
        let episodes = parse_episodes(parse_answer(body).unwrap());
        assert_eq!(episodes.iter().map(|e| e.number).collect::<Vec<_>>(), [12.0, 12.5]);
    }

    #[test]
    fn error_with_code_200() {
        assert!(matches!(parse_answer::<Vec<Item>>(r#"{"error":{"code":1}}"#), Err(Error::Site(_))));
    }
}
