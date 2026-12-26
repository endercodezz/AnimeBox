//! Подборки для главной: новые серии, лучшее, текущий сезон.

use std::{collections::HashMap, time::Duration};

use anicli::{Error, Shelf, ShelfItem, Source};
use serde::Serialize;
use tokio::{task::JoinSet, time::timeout};

use crate::{Core, title_id};

pub(crate) const LIFETIME: Duration = Duration::from_secs(20 * 60);
const TIMEOUT: Duration = Duration::from_secs(15);
/// Порядок полок на главной.
const SOURCES: [Source; 2] = [Source::AniLiberty, Source::AnimeGo];

#[derive(Clone, Debug, Serialize)]
pub struct FreshShelf {
    pub source: &'static str,
    pub name: String,
    pub items: Vec<FreshTitle>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FreshTitle {
    pub id: String,
    #[serde(flatten)]
    pub item: ShelfItem,
}

impl Core {
    /// Что нового на включённых сайтах. Главная нужна и без сети, поэтому сбой сайта — просто меньше полок.
    pub async fn discover(&self) -> Vec<FreshShelf> {
        let disabled = self.settings().map(|settings| settings.disabled).unwrap_or_default();
        let enabled = SOURCES.into_iter().filter(|source| !disabled.iter().any(|id| id == source.id()));
        let enabled: Vec<_> = enabled.collect();
        let mut found: HashMap<Source, Vec<Shelf>> = HashMap::new();
        let mut tasks = JoinSet::new();
        for &source in &enabled {
            if let Some(shelves) = self.0.shelves.get(source.id()) {
                found.insert(source, shelves);
                continue;
            }
            let client = self.client();
            tasks.spawn(async move {
                let answer = timeout(TIMEOUT, client.shelves(source)).await;
                (source, answer.unwrap_or(Err(Error::Timeout)))
            });
        }
        while let Some(answer) = tasks.join_next().await {
            match answer {
                Ok((source, Ok(shelves))) => {
                    self.0.shelves.set(source.id(), &shelves);
                    found.insert(source, shelves);
                }
                Ok((source, Err(error))) => tracing::warn!("новинки, {}: {error}", source.label()),
                Err(error) => tracing::error!("новинки: {error}"),
            }
        }
        let shelves = enabled.into_iter().flat_map(|source| {
            found.remove(&source).unwrap_or_default().into_iter().map(move |shelf| FreshShelf {
                source: source.label(),
                name: shelf.name,
                items: shelf
                    .items
                    .into_iter()
                    .map(|item| FreshTitle { id: title_id(source, &item.hit.key), item })
                    .collect(),
            })
        });
        shelves.filter(|shelf| !shelf.items.is_empty()).collect()
    }
}
