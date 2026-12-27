//! Вся логика AnimeBox без окна: поиск, выбор озвучки, библиотека, история, загрузки.
#![forbid(unsafe_code)]

mod check;
mod discover;
mod downloads;
mod error;
mod ffmpeg;
mod files;
mod hls;
mod import;
mod library;
mod lists;
mod settings;
mod store;
mod streams;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use anicli::{Client, Hit, Player, Source, Title};
use serde::Serialize;
use tokio::{sync::broadcast, task::JoinSet, time::timeout};

pub use anicli;
pub use check::{Checked, LOG_FILE, SourceInfo};
pub use discover::{FreshShelf, FreshTitle};
pub use downloads::{Job, JobState};
pub use error::{Error, Result};
pub use import::Imported;
pub use library::Rescanned;
pub use lists::{List, ListedTitle};
pub use settings::Settings;
pub use store::{HistoryItem, LibraryEpisode, LibraryTitle, Updated};
pub use streams::{Playable, Voice};

const SEARCH_TIMEOUT: Duration = Duration::from_secs(20);
const TITLE_LIFETIME: Duration = Duration::from_secs(15 * 60);
const ART_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
const ART_TIMEOUT: Duration = Duration::from_secs(10);
const PLAYERS_LIFETIME: Duration = Duration::from_secs(10 * 60);

/// Где лежат данные приложения.
#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    /// Папка для серий, пока пользователь не выбрал свою.
    pub library: PathBuf,
    pub ffmpeg: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    Job { job: Job },
    JobRemoved { id: i64 },
    LibraryChanged,
}

#[derive(Clone)]
pub struct Core(Arc<Inner>);

struct Inner {
    paths: Paths,
    store: store::Store,
    client: Mutex<Client>,
    titles: Cache<Title>,
    players: Cache<Vec<Player>>,
    shelves: Cache<Vec<anicli::Shelf>>,
    art: Cache<Option<String>>,
    failures: Mutex<HashMap<String, (u32, Instant)>>,
    queue: downloads::Queue,
    events: broadcast::Sender<Event>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SourceResult {
    pub source: &'static str,
    pub label: &'static str,
    pub hits: Vec<FoundTitle>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FoundTitle {
    pub id: String,
    #[serde(flatten)]
    pub hit: Hit,
}

#[derive(Clone, Debug, Serialize)]
pub struct TitlePage {
    pub id: String,
    pub source: &'static str,
    pub title: String,
    pub original: Option<String>,
    pub poster: Option<String>,
    pub year: Option<u16>,
    pub description: String,
    pub genres: Vec<String>,
    pub list: Option<List>,
    pub episodes: Vec<EpisodeItem>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EpisodeItem {
    pub number: f64,
    pub name: Option<String>,
    pub position: f64,
    pub duration: f64,
    pub watched: bool,
    pub downloaded: bool,
}

impl Core {
    /// Вызывать внутри tokio: прерванные загрузки сразу продолжаются.
    pub fn open(paths: Paths) -> Result<Self> {
        std::fs::create_dir_all(&paths.data)?;
        let store = store::Store::open(&paths.data.join("animebox.db"))?;
        let settings = store.settings(&paths.library)?;
        let core = Self(Arc::new(Inner {
            client: Mutex::new(Client::new(settings.proxy.as_deref())?),
            store,
            paths,
            titles: Cache::new(TITLE_LIFETIME),
            players: Cache::new(PLAYERS_LIFETIME),
            shelves: Cache::new(discover::LIFETIME),
            art: Cache::new(ART_LIFETIME),
            failures: Mutex::default(),
            queue: downloads::Queue::default(),
            events: broadcast::channel(256).0,
        }));
        core.start_downloads()?;
        Ok(core)
    }

    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.0.events.subscribe()
    }

    fn emit(&self, event: Event) {
        // Ошибка значит только то, что никто не слушает.
        let _ = self.0.events.send(event);
    }

    fn client(&self) -> Client {
        lock(&self.0.client).clone()
    }

    pub fn settings(&self) -> Result<Settings> {
        self.0.store.settings(&self.0.paths.library)
    }

    pub fn save_settings(&self, settings: Settings) -> Result<Settings> {
        let settings = settings.checked()?;
        // Новый клиент открывает соединения заново, поэтому без нужды прежний не меняем.
        let client = (self.settings()?.proxy != settings.proxy)
            .then(|| Client::new(settings.proxy.as_deref()))
            .transpose()?;
        std::fs::create_dir_all(&settings.library)?;
        self.0.store.save_settings(&settings)?;
        if let Some(client) = client {
            *lock(&self.0.client) = client;
        }
        self.pump();
        Ok(settings)
    }

    /// Программу обновили до `version`, а «Что нового» ещё не закрывали.
    pub fn updated(&self, version: &str) -> Result<Option<Updated>> {
        self.0.store.updated(version)
    }

    pub fn news_seen(&self, version: &str) -> Result<()> {
        self.0.store.save_seen_version(version)
    }

    /// Ищет сразу везде. Сбой одного сайта не мешает остальным: у каждого свой результат.
    /// `found` получает ответы по мере готовности: медленный сайт не задерживает быстрые.
    pub async fn search(&self, query: &str, mut found: impl FnMut(&SourceResult)) -> Vec<SourceResult> {
        let query = query.trim().to_owned();
        if query.is_empty() {
            return Vec::new();
        }
        let disabled = self.settings().map(|settings| settings.disabled).unwrap_or_default();
        let sources: Vec<_> =
            Source::ALL.into_iter().filter(|source| !disabled.iter().any(|id| id == source.id())).collect();
        let mut tasks = JoinSet::new();
        for source in sources.clone() {
            let (client, query) = (self.client(), query.clone());
            tasks.spawn(async move {
                let answer = timeout(SEARCH_TIMEOUT, client.search(source, &query)).await;
                (source, answer.unwrap_or(Err(anicli::Error::Timeout)))
            });
        }
        let mut results = Vec::new();
        while let Some(answer) = tasks.join_next().await {
            match answer {
                Ok((source, answer)) => {
                    let result = search_result(source, answer);
                    found(&result);
                    results.push((source, result));
                }
                Err(error) => tracing::error!("поиск прерван: {error}"),
            }
        }
        let mut in_order = |source| {
            let place = results.iter().position(|(found, _)| *found == source);
            place.map_or_else(
                || search_result(source, Err(anicli::Error::Parse("поиск"))),
                |place| results.swap_remove(place).1,
            )
        };
        sources.into_iter().map(&mut in_order).collect()
    }

    pub async fn title(&self, id: &str) -> Result<TitlePage> {
        let (source, _) = parse_id(id)?;
        let title = self.load_title(id).await?;
        let history = self.0.store.positions(id)?;
        let downloaded = self.0.store.downloaded(id)?;
        let find = |number: f64| history.iter().find(|saved| saved.number == number);
        Ok(TitlePage {
            id: id.to_owned(),
            source: source.label(),
            list: self.0.store.list_of(id)?,
            episodes: title
                .episodes
                .iter()
                .map(|episode| EpisodeItem {
                    number: episode.number,
                    name: episode.name.clone(),
                    position: find(episode.number).map_or(0.0, |saved| saved.position),
                    duration: find(episode.number).map_or(0.0, |saved| saved.duration),
                    watched: find(episode.number).is_some_and(|saved| saved.watched),
                    downloaded: downloaded.contains(&episode.number),
                })
                .collect(),
            title: title.title,
            original: title.original,
            poster: title.poster,
            year: title.year,
            description: title.description,
            genres: title.genres,
        })
    }

    /// Крупный постер для главной и страницы аниме. `None` — показываем постер с сайта.
    pub async fn art(&self, title: &str, original: Option<&str>, year: Option<u16>) -> Option<String> {
        let key = format!("{title}\n{year:?}");
        if let Some(art) = self.0.art.get(&key) {
            return art;
        }
        for name in [Some(title), original].into_iter().flatten() {
            match timeout(ART_TIMEOUT, self.client().poster(name, year)).await {
                Ok(Ok(None)) => {}
                Ok(Ok(art)) => {
                    self.0.art.set(&key, &art);
                    return art;
                }
                // Без сети ответ не запоминаем: постер появится, когда она вернётся.
                Ok(Err(error)) => {
                    tracing::debug!("крупный постер: {error}");
                    return None;
                }
                Err(_) => return None,
            }
        }
        self.0.art.set(&key, &None);
        None
    }

    /// Тайтл с сайта. Заодно запоминаем название и постер: они нужны истории и библиотеке.
    async fn load_title(&self, id: &str) -> Result<Title> {
        if let Some(title) = self.0.titles.get(id) {
            return Ok(title);
        }
        let (source, key) = parse_id(id)?;
        let title = self.client().title(source, key).await?;
        self.0.store.save_title(id, &title)?;
        self.0.titles.set(id, &title);
        Ok(title)
    }

    /// Название и постер тайтла, который уже открывали.
    pub fn title_name(&self, id: &str) -> Result<Option<(String, Option<String>)>> {
        self.0.store.title_name(id)
    }

    pub fn history(&self) -> Result<Vec<HistoryItem>> {
        self.0.store.history()
    }

    pub fn save_position(
        &self,
        id: &str,
        number: f64,
        voice: &str,
        position: f64,
        duration: f64,
    ) -> Result<()> {
        if !(position.is_finite() && duration.is_finite() && position >= 0.0 && duration > 0.0) {
            return Ok(());
        }
        self.0.store.save_position(id, number, voice, position.min(duration), duration)
    }

    pub fn forget(&self, id: &str) -> Result<()> {
        self.0.store.forget(id)
    }

    pub fn library(&self) -> Result<Vec<LibraryTitle>> {
        self.0.store.library()
    }

    pub fn delete_episode(&self, id: &str, number: f64) -> Result<()> {
        if let Some(path) = self.0.store.file(id, number)? {
            files::delete_episode(&path)?;
            self.0.store.remove_file(id, number)?;
            self.write_note(id);
            self.emit(Event::LibraryChanged);
        }
        Ok(())
    }
}

fn search_result(source: Source, answer: anicli::Result<Vec<Hit>>) -> SourceResult {
    let (hits, error) = match answer {
        Ok(hits) => (hits, None),
        Err(error) => {
            tracing::warn!("{}: {error}", source.label());
            (Vec::new(), Some(error.to_string()))
        }
    };
    let hits = hits.into_iter().map(|hit| FoundTitle { id: title_id(source, &hit.key), hit });
    SourceResult { source: source.id(), label: source.label(), hits: hits.collect(), error }
}

/// `animego:/anime/keyon-2512` — на этом держатся история и библиотека.
fn title_id(source: Source, key: &str) -> String {
    format!("{}:{key}", source.id())
}

fn parse_id(id: &str) -> Result<(Source, &str)> {
    id.split_once(':')
        .and_then(|(source, key)| Some((Source::from_id(source)?, key)))
        .ok_or(Error::UnknownTitle)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Память на несколько минут, чтобы не запрашивать одну страницу при каждом нажатии.
struct Cache<T> {
    lifetime: Duration,
    items: Mutex<HashMap<String, (Instant, T)>>,
}

impl<T: Clone> Cache<T> {
    fn new(lifetime: Duration) -> Self {
        Self { lifetime, items: Mutex::default() }
    }

    fn get(&self, key: &str) -> Option<T> {
        let items = lock(&self.items);
        items.get(key).filter(|(saved, _)| saved.elapsed() < self.lifetime).map(|(_, value)| value.clone())
    }

    fn set(&self, key: &str, value: &T) {
        let mut items = lock(&self.items);
        items.retain(|_, (saved, _)| saved.elapsed() < self.lifetime);
        items.insert(key.to_owned(), (Instant::now(), value.clone()));
    }

    fn remove(&self, key: &str) {
        lock(&self.items).remove(key);
    }
}
