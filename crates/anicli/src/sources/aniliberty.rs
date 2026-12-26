use serde::Deserialize;

use super::{non_empty, plain_text};
use crate::{
    Episode, Hit, Http, Link, Player, Result, Segment, Shelf, ShelfItem, Title, Video, VideoKind, http::json,
};

const BASE: &str = "https://aniliberty.top";

pub async fn search(http: &Http, query: &str) -> Result<Vec<Hit>> {
    let request = http
        .get(&format!("{BASE}/api/v1/anime/catalog/releases"))
        .query(&[("f[search]", query), ("limit", "25")]);
    let list: List = json(request, "поиск AniLiberty").await?;
    Ok(list.data.into_iter().map(Release::into_hit).collect())
}

pub async fn shelves(http: &Http) -> Result<Vec<Shelf>> {
    let latest = http.get(&format!("{BASE}/api/v1/anime/releases/latest")).query(&[("limit", "20")]);
    let best = http.get(&format!("{BASE}/api/v1/anime/catalog/releases")).query(&[
        ("f[sorting]", "RATING_DESC"),
        ("f[publish_statuses][]", "IS_ONGOING"),
        ("limit", "20"),
    ]);
    let (latest, best) = tokio::try_join!(
        json::<Vec<Release>>(latest, "новинки AniLiberty"),
        json::<List>(best, "лучшее AniLiberty")
    )?;
    Ok(vec![shelf("Новые серии", latest), shelf("Лучшее из того, что выходит", best.data)])
}

fn shelf(name: &str, releases: Vec<Release>) -> Shelf {
    // На главную взрослое не ставим: его можно найти поиском.
    let shown =
        releases.into_iter().filter(|release| !release.age_rating.as_ref().is_some_and(|age| age.is_adult));
    Shelf { name: name.into(), items: shown.map(Release::into_item).collect() }
}

pub async fn title(http: &Http, key: &str) -> Result<Title> {
    let id: u64 = key.parse().map_err(|_| crate::Error::NotFound)?;
    let request = http.get(&format!("{BASE}/api/v1/anime/releases/{id}"));
    Ok(json::<Release>(request, "тайтл AniLiberty").await?.into_title())
}

#[derive(Deserialize)]
struct List {
    data: Vec<Release>,
}

#[derive(Deserialize)]
struct Release {
    id: u64,
    name: Name,
    year: Option<u16>,
    #[serde(rename = "type")]
    kind: Option<Kind>,
    poster: Option<Poster>,
    description: Option<String>,
    age_rating: Option<Age>,
    latest_episode: Option<Latest>,
    #[serde(default)]
    genres: Vec<Genre>,
    #[serde(default)]
    episodes: Vec<RawEpisode>,
}

#[derive(Deserialize)]
struct Age {
    #[serde(default)]
    is_adult: bool,
}

#[derive(Deserialize)]
struct Latest {
    ordinal: Option<f64>,
}

#[derive(Deserialize)]
struct Name {
    main: String,
    english: Option<String>,
}

#[derive(Deserialize)]
struct Kind {
    description: Option<String>,
}

#[derive(Deserialize)]
struct Poster {
    src: Option<String>,
}

#[derive(Deserialize)]
struct Genre {
    name: String,
}

#[derive(Deserialize)]
struct RawEpisode {
    ordinal: f64,
    name: Option<String>,
    hls_480: Option<String>,
    hls_720: Option<String>,
    hls_1080: Option<String>,
    opening: Option<Mark>,
    ending: Option<Mark>,
}

#[derive(Deserialize)]
struct Mark {
    start: Option<f64>,
    stop: Option<f64>,
}

impl Mark {
    fn segment(self) -> Option<Segment> {
        Some(Segment { start: self.start?, end: self.stop? }).filter(|s| s.end > s.start)
    }
}

impl Release {
    fn poster(&self) -> Option<String> {
        self.poster.as_ref()?.src.as_ref().map(|path| format!("{BASE}{path}"))
    }

    fn into_item(self) -> ShelfItem {
        ShelfItem {
            episode: self.latest_episode.as_ref().and_then(|episode| episode.ordinal),
            description: self.description.as_deref().map(plain_text).filter(|text| !text.is_empty()),
            hit: self.into_hit(),
        }
    }

    fn into_hit(self) -> Hit {
        Hit {
            key: self.id.to_string(),
            poster: self.poster(),
            title: self.name.main,
            original: self.name.english,
            year: self.year,
            kind: self.kind.and_then(|kind| kind.description),
        }
    }

    fn into_title(self) -> Title {
        Title {
            poster: self.poster(),
            title: self.name.main,
            original: self.name.english,
            year: self.year,
            description: self.description.as_deref().map(plain_text).unwrap_or_default(),
            genres: self.genres.into_iter().map(|genre| genre.name).collect(),
            episodes: self.episodes.into_iter().map(RawEpisode::into_episode).collect(),
        }
    }
}

impl RawEpisode {
    fn into_episode(self) -> Episode {
        let videos: Vec<_> = [(1080, self.hls_1080), (720, self.hls_720), (480, self.hls_480)]
            .into_iter()
            .filter_map(|(quality, url)| Some(Video::new(VideoKind::Hls, quality, url?)))
            .collect();
        let player = (!videos.is_empty()).then(|| Player {
            voice: "AniLiberty".into(),
            host: "aniliberty".into(),
            link: Link::Direct(videos),
            opening: self.opening.and_then(Mark::segment),
            ending: self.ending.and_then(Mark::segment),
        });
        Episode {
            number: self.ordinal,
            name: self.name.as_deref().and_then(non_empty),
            key: String::new(),
            players: player.into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse_json;

    #[test]
    fn latest_episodes() {
        let mut releases: Vec<Release> =
            parse_json(include_str!("../../tests/fixtures/aniliberty_latest.json"), "").unwrap();
        releases[1].age_rating = Some(Age { is_adult: true });
        let shelf = shelf("Новые серии", releases);
        assert_eq!(shelf.items.len(), 1);
        let item = &shelf.items[0];
        assert_eq!((item.hit.key.as_str(), item.episode), ("10317", Some(12.0)));
        assert!(item.hit.poster.is_some() && item.description.is_some());
    }

    #[test]
    fn search_and_title() {
        let list: List = parse_json(include_str!("../../tests/fixtures/aniliberty_search.json"), "").unwrap();
        let hit = list.data.into_iter().next().unwrap().into_hit();
        assert_eq!((hit.key.as_str(), hit.year), ("413", Some(2007)));
        assert_eq!(hit.original.as_deref(), Some("Naruto: Shippuuden"));

        let release: Release =
            parse_json(include_str!("../../tests/fixtures/aniliberty_title.json"), "").unwrap();
        let title = release.into_title();
        let episode = &title.episodes[0];
        assert_eq!((episode.number, &episode.name), (370.0, &None));
        assert_eq!(episode.players[0].opening, Some(Segment { start: 1.0, end: 100.0 }));
        assert_eq!(episode.players[0].ending, None);
        let Link::Direct(videos) = &episode.players[0].link else { panic!() };
        assert_eq!(videos.iter().map(|v| v.quality).collect::<Vec<_>>(), [720, 480]);
    }
}
