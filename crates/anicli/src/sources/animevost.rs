use serde::Deserialize;
use serde_json::Value;

use super::{non_empty, number, plain_text};
use crate::{
    Episode, Error, Hit, Http, Link, Player, Result, Title, Video, VideoKind,
    http::{json, parse_json, text},
};

const API: &str = "https://api.animevost.org/v1";

pub async fn search(http: &Http, query: &str) -> Result<Vec<Hit>> {
    let body = text(http.post(&format!("{API}/search")).form(&[("name", query)])).await;
    match body {
        // Так сайт отвечает, когда ничего не нашёл.
        Err(Error::NotFound) => Ok(Vec::new()),
        body => Ok(parse_items(&body?)?.into_iter().map(Item::into_hit).collect()),
    }
}

pub async fn title(http: &Http, key: &str) -> Result<Title> {
    let id: u64 = key.parse().map_err(|_| Error::NotFound)?;
    let form = [("id", id)];
    let (info, playlist) = tokio::join!(
        text(http.post(&format!("{API}/info")).form(&form)),
        json::<Vec<RawEpisode>>(http.post(&format!("{API}/playlist")).form(&form), "серии AnimeVost"),
    );
    let item = parse_items(&info?)?.into_iter().next().ok_or(Error::NotFound)?;
    let (name, original) = item.names();
    Ok(Title {
        title: name,
        original,
        poster: item.poster,
        year: item.year.and_then(|year| year.get(..4)?.parse().ok()),
        description: plain_text(&item.description.unwrap_or_default()),
        genres: item.genre.unwrap_or_default().split(',').filter_map(non_empty).collect(),
        episodes: parse_episodes(playlist?),
    })
}

#[derive(Deserialize)]
struct Answer {
    data: Option<Vec<Item>>,
    /// Ошибки приходят с кодом 200.
    error: Option<Value>,
}

#[derive(Deserialize)]
struct Item {
    id: u64,
    title: String,
    description: Option<String>,
    genre: Option<String>,
    year: Option<String>,
    #[serde(rename = "urlImagePreview")]
    poster: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

impl Item {
    /// «Наруто / Naruto [1-220 из 220]» → русское и оригинальное название.
    fn names(&self) -> (String, Option<String>) {
        let clean = self.title.split('[').next().unwrap_or_default();
        match clean.split_once(" / ") {
            Some((name, original)) => (name.trim().into(), non_empty(original)),
            None => (clean.trim().into(), None),
        }
    }

    fn into_hit(self) -> Hit {
        let (title, original) = self.names();
        Hit {
            key: self.id.to_string(),
            title,
            original,
            poster: self.poster,
            year: self.year.and_then(|year| year.get(..4)?.parse().ok()),
            kind: self.kind,
        }
    }
}

fn parse_items(body: &str) -> Result<Vec<Item>> {
    let answer: Answer = parse_json(body, "ответ AnimeVost")?;
    if answer.error.is_some() {
        return Err(Error::Site("AnimeVost сообщил об ошибке".into()));
    }
    answer.data.ok_or(Error::Parse("ответ AnimeVost"))
}

#[derive(Deserialize)]
struct RawEpisode {
    name: String,
    hd: Option<String>,
    std: Option<String>,
}

fn parse_episodes(list: Vec<RawEpisode>) -> Vec<Episode> {
    list.into_iter()
        .enumerate()
        .map(|(index, raw)| {
            let videos: Vec<_> = [(720, raw.hd), (480, raw.std)]
                .into_iter()
                .filter_map(|(quality, url)| Some(Video::new(VideoKind::Mp4, quality, non_empty(&url?)?)))
                .collect();
            let parsed = number(&raw.name);
            Episode {
                number: parsed.unwrap_or(index as f64 + 1.0),
                name: if parsed.is_none() { non_empty(&raw.name) } else { None },
                key: String::new(),
                players: vec![Player {
                    voice: "AnimeVost".into(),
                    host: "animevost".into(),
                    link: Link::Direct(videos),
                    opening: None,
                    ending: None,
                }],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_and_episodes() {
        let items = parse_items(include_str!("../../tests/fixtures/animevost_search.json")).unwrap();
        let hit = items.into_iter().next().unwrap().into_hit();
        assert_eq!((hit.title.as_str(), hit.original.as_deref()), ("Наруто", Some("Naruto")));
        assert_eq!((hit.key.as_str(), hit.year), ("7", Some(2002)));

        let list = parse_json(include_str!("../../tests/fixtures/animevost_playlist.json"), "").unwrap();
        let episodes = parse_episodes(list);
        assert_eq!((episodes[1].number, &episodes[1].name), (2.0, &None));
        let Link::Direct(videos) = &episodes[0].players[0].link else { panic!() };
        assert_eq!(videos[0].quality, 720);
    }

    #[test]
    fn error_with_code_200() {
        assert!(matches!(parse_items(r#"{"error":"boom"}"#), Err(Error::Site(_))));
    }
}
