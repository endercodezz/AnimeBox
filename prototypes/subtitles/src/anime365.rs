//! Поиск и файлы субтитров Anime365. Без входа и без обхода чего-либо: отказ сайта — это ошибка.

use std::time::Duration;

use anicli::Client;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, de::DeserializeOwned};

const BASE: &str = "https://smotret-anime.org";

#[derive(Deserialize)]
struct Answer<T> {
    data: T,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    pub id: u64,
    pub my_anime_list_id: Option<u64>,
    pub year: Option<u16>,
    #[serde(default)]
    pub titles: serde_json::Value,
    #[serde(default)]
    episodes: Vec<Episode>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Episode {
    id: u64,
    episode_int: Option<serde_json::Value>,
    episode_type: Option<String>,
    is_active: u8,
}

#[derive(Deserialize)]
struct Translations {
    translations: Vec<Translation>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Translation {
    pub id: u64,
    pub type_kind: String,
    pub type_lang: String,
    pub authors_summary: Option<String>,
    pub quality_type: Option<String>,
    pub duration: Option<serde_json::Value>,
    pub is_active: u8,
}

impl Translation {
    pub fn seconds(&self) -> f64 {
        match &self.duration {
            Some(serde_json::Value::String(text)) => text.parse().unwrap_or(0.0),
            Some(value) => value.as_f64().unwrap_or(0.0),
            None => 0.0,
        }
    }
}

async fn text(client: &Client, path: &str, query: &[(&str, &str)]) -> Result<String> {
    // Сайт чужой: не чаще запроса в секунду.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let request = client.http().get(&format!("{BASE}{path}")).query(query);
    let response = request.timeout(Duration::from_secs(30)).send().await?;
    if !response.status().is_success() {
        bail!("Anime365 ответил {}", response.status());
    }
    Ok(response.text().await?)
}

async fn api<T: DeserializeOwned>(client: &Client, path: &str, query: &[(&str, &str)]) -> Result<T> {
    let body = text(client, path, query).await?;
    Ok(serde_json::from_str::<Answer<T>>(&body).with_context(|| format!("ответ {path}"))?.data)
}

pub async fn by_mal(client: &Client, id: u64) -> Result<Option<Series>> {
    let found: Vec<Series> = api(client, "/api/series", &[("myAnimeListId", &id.to_string())]).await?;
    Ok(found.into_iter().find(|series| series.my_anime_list_id == Some(id)))
}

pub async fn by_name(client: &Client, name: &str) -> Result<Vec<Series>> {
    api(client, "/api/series", &[("query", name), ("limit", "10")]).await
}

/// Русские субтитры серии.
pub async fn subtitles(client: &Client, series: u64, number: f64) -> Result<Vec<Translation>> {
    let series: Series = api(client, &format!("/api/series/{series}"), &[]).await?;
    let same = |episode: &&Episode| {
        let value = episode.episode_int.as_ref();
        let found = value.and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
        found == Some(number) && episode.is_active == 1 && episode.episode_type.as_deref() != Some("preview")
    };
    let episode = series.episodes.iter().find(same).context("на Anime365 нет такой серии")?;
    let list: Translations = api(client, &format!("/api/episodes/{}", episode.id), &[]).await?;
    let mut list = list.translations;
    list.retain(|item| item.type_kind == "sub" && item.type_lang == "ru" && item.is_active == 1);
    Ok(list)
}

pub async fn ass(client: &Client, id: u64) -> Result<String> {
    let body = text(client, &format!("/translations/ass/{id}"), &[("download", "1")]).await?;
    if !body.contains("Dialogue:") {
        bail!("вместо субтитров пришло что-то другое");
    }
    Ok(body)
}
