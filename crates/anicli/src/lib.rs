//! Источники аниме и плееры. Производная работа от anicli-api (MIT, vypivshiy).
#![forbid(unsafe_code)]

mod error;
mod http;
mod model;
mod players;
mod shikimori;
mod sources;

pub use error::{Error, Result};
pub use http::{Http, USER_AGENT, is_public_url, percent_decode};
pub use model::{Episode, Hit, Link, Player, Segment, Shelf, ShelfItem, Source, Title, Video, VideoKind};

/// Всё общение с сайтами. Клонируется дёшево.
#[derive(Clone)]
pub struct Client {
    http: Http,
    kodik: players::KodikPaths,
}

impl Client {
    /// `proxy` — адрес вида `http://…` или `socks5://…`; без него системный прокси не используется.
    pub fn new(proxy: Option<&str>) -> Result<Self> {
        Ok(Self { http: Http::new(proxy)?, kodik: Default::default() })
    }

    pub fn http(&self) -> &Http {
        &self.http
    }

    pub async fn search(&self, source: Source, query: &str) -> Result<Vec<Hit>> {
        sources::search(&self.http, source, query).await
    }

    /// Новинки и лучшее. Есть не у всех источников.
    pub async fn shelves(&self, source: Source) -> Result<Vec<Shelf>> {
        sources::shelves(&self.http, source).await
    }

    /// Описание и список серий. `key` берётся из [`Hit::key`].
    pub async fn title(&self, source: Source, key: &str) -> Result<Title> {
        sources::title(&self.http, source, key).await
    }

    /// Крупный постер по точному названию. На самих источниках постеры мелкие.
    pub async fn poster(&self, name: &str, year: Option<u16>) -> Result<Option<String>> {
        shikimori::poster(&self.http, name, year).await
    }

    /// Озвучки серии вместе с плеерами, в которых они есть.
    pub async fn players(&self, source: Source, episode: &Episode) -> Result<Vec<Player>> {
        sources::players(&self.http, source, episode).await
    }

    /// Прямые ссылки на видео.
    pub async fn videos(&self, player: &Player) -> Result<Vec<Video>> {
        let mut videos = match &player.link {
            Link::Direct(videos) => videos.clone(),
            Link::Embed(url) => players::extract(&self.http, &self.kodik, url).await?,
        };
        videos.retain(|video| is_public_url(&video.url));
        if videos.is_empty() {
            return Err(Error::NotFound);
        }
        if player.host == "animevost" && videos.len() > 1 && !self.exists(&videos[0].url).await {
            // Ссылка на HD есть всегда, а сам файл — нет.
            videos.remove(0);
        }
        Ok(videos)
    }

    async fn exists(&self, url: &str) -> bool {
        let request = self.http.get(url).header("Range", "bytes=0-0");
        http::send(request).await.is_ok_and(|response| response.status().is_success())
    }
}
