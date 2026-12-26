//! AniLib (animelib.org). API отвечает 403 всем, кроме собственного сайта.
//! Чужой `Referer` не подставляем: это обход отказа, а не формат запроса.

use serde::Deserialize;
use serde_json::Value;

use super::{non_empty, number, plain_text};
use crate::{
    Episode, Error, Hit, Http, Link, Player, Result, Title, Video, VideoKind,
    http::{absolute, json},
    players::host_label,
};

const API: &str = "https://api.cdnlibs.org/api";
const FILES: &str = "https://video1.cdnlibs.org/.%D0%B0s/";

pub async fn search(http: &Http, query: &str) -> Result<Vec<Hit>> {
    let request = http.get(&format!("{API}/anime")).query(&[("q", query), ("fields[]", "releaseDate")]);
    Ok(json::<Data<Vec<Item>>>(request, "поиск AniLib").await?.data.into_iter().map(Item::into_hit).collect())
}

pub async fn title(http: &Http, key: &str) -> Result<Title> {
    if key.is_empty() || key.contains(['/', '?', '#']) {
        return Err(Error::NotFound);
    }
    let request =
        http.get(&format!("{API}/anime/{key}")).query(&[("fields[]", "summary"), ("fields[]", "genres")]);
    let episodes = http.get(&format!("{API}/episodes")).query(&[("anime_id", key)]);
    let (item, episodes) = tokio::join!(
        json::<Data<Item>>(request, "тайтл AniLib"),
        json::<Data<Vec<RawEpisode>>>(episodes, "серии AniLib"),
    );
    Ok(item?.data.into_title(episodes?.data.into_iter().map(RawEpisode::into_episode).collect()))
}

pub async fn players(http: &Http, episode: &str) -> Result<Vec<Player>> {
    let request = http.get(&format!("{API}/episodes/{episode}"));
    Ok(parse_players(json::<Data<RawPlayers>>(request, "плееры AniLib").await?.data))
}

#[derive(Deserialize)]
struct Data<T> {
    data: T,
}

#[derive(Deserialize)]
struct Item {
    name: String,
    rus_name: Option<String>,
    slug_url: String,
    cover: Option<Cover>,
    #[serde(rename = "type")]
    kind: Option<Kind>,
    #[serde(rename = "releaseDate")]
    released: Option<String>,
    /// Бывает строкой или размеченным документом.
    #[serde(default)]
    summary: Value,
    #[serde(default)]
    genres: Vec<Named>,
}

#[derive(Deserialize)]
struct Cover {
    default: Option<String>,
}

#[derive(Deserialize)]
struct Kind {
    label: String,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

impl Item {
    fn names(&self) -> (String, Option<String>) {
        match self.rus_name.as_deref().and_then(non_empty) {
            Some(name) => (name, non_empty(&self.name)),
            None => (self.name.clone(), None),
        }
    }

    fn year(&self) -> Option<u16> {
        self.released.as_deref()?.get(..4)?.parse().ok()
    }

    fn into_hit(self) -> Hit {
        let (title, original) = self.names();
        Hit {
            title,
            original,
            year: self.year(),
            key: self.slug_url,
            poster: self.cover.and_then(|cover| cover.default),
            kind: self.kind.map(|kind| kind.label),
        }
    }

    fn into_title(self, episodes: Vec<Episode>) -> Title {
        let (title, original) = self.names();
        Title {
            title,
            original,
            year: self.year(),
            poster: self.cover.and_then(|cover| cover.default),
            description: plain_text(self.summary.as_str().unwrap_or_default()),
            genres: self.genres.into_iter().map(|genre| genre.name).collect(),
            episodes,
        }
    }
}

#[derive(Deserialize)]
struct RawEpisode {
    id: u64,
    number: String,
    name: Option<String>,
    item_number: Option<f64>,
}

impl RawEpisode {
    fn into_episode(self) -> Episode {
        Episode {
            number: number(&self.number).or(self.item_number).unwrap_or(1.0),
            name: self.name.as_deref().and_then(non_empty),
            key: self.id.to_string(),
            players: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
struct RawPlayers {
    players: Vec<RawPlayer>,
}

#[derive(Deserialize)]
struct RawPlayer {
    team: Named,
    src: Option<String>,
    /// Только у собственного плеера и только после входа на сайт.
    video: Option<Files>,
}

#[derive(Deserialize)]
struct Files {
    quality: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    href: String,
    quality: u32,
}

fn parse_players(raw: RawPlayers) -> Vec<Player> {
    let player = |raw: RawPlayer| {
        let (host, link) = match raw.video {
            Some(video) => {
                let mut videos: Vec<_> = video.quality.into_iter().map(File::into_video).collect();
                videos.sort_by_key(|video| std::cmp::Reverse(video.quality));
                ("animelib".to_owned(), Link::Direct(videos))
            }
            None => {
                let url = absolute(&raw.src?);
                (host_label(&url), Link::Embed(url))
            }
        };
        Some(Player { voice: raw.team.name, host, link, opening: None, ending: None })
    };
    raw.players.into_iter().filter_map(player).collect()
}

impl File {
    fn into_video(self) -> Video {
        Video::new(VideoKind::Mp4, self.quality, format!("{FILES}{}", self.href.trim_start_matches('/')))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse_json;

    // Ответы составлены по схеме из anicli-api: живой API нам не отвечает.
    #[test]
    fn title_and_episodes() {
        let body = r#"{"data":{"id":316,"name":"Serial Experiments Lain","rus_name":"Эксперименты Лэйн",
            "slug_url":"316--serial-experiments-lain-anime","cover":{"default":"https://cover.example/a.jpg"},
            "type":{"id":1,"label":"TV"},"releaseDate":"1998","summary":"Лэйн &amp; сеть","genres":[{"id":1,"name":"Драма"}]}}"#;
        let item = parse_json::<Data<Item>>(body, "").unwrap().data;
        let episodes = r#"{"data":[{"id":7,"number":"12.5","name":"","item_number":13}]}"#;
        let episodes = parse_json::<Data<Vec<RawEpisode>>>(episodes, "").unwrap().data;
        let title = item.into_title(episodes.into_iter().map(RawEpisode::into_episode).collect());
        assert_eq!((title.title.as_str(), title.year), ("Эксперименты Лэйн", Some(1998)));
        assert_eq!((title.description.as_str(), title.genres.len()), ("Лэйн & сеть", 1));
        assert_eq!((title.episodes[0].number, title.episodes[0].key.as_str()), (12.5, "7"));
    }

    #[test]
    fn both_players() {
        let body = r#"{"data":{"players":[
            {"player":"Kodik","team":{"name":"AniDUB"},"src":"//kodikplayer.com/seria/1/a/720p"},
            {"player":"Animelib","team":{"name":"SHIZA"},"src":null,"video":{"id":1,"quality":[
                {"href":"/a_720.mp4","quality":720},{"href":"/a_1080.mp4","quality":1080}]}}]}}"#;
        let players = parse_players(parse_json::<Data<RawPlayers>>(body, "").unwrap().data);
        assert_eq!((players[0].host.as_str(), players[0].voice.as_str()), ("kodik", "AniDUB"));
        let Link::Direct(videos) = &players[1].link else { panic!() };
        assert_eq!(videos[0].url, "https://video1.cdnlibs.org/.%D0%B0s/a_1080.mp4");
    }
}
