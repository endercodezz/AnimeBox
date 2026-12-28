//! Лобби в одной сети: кто мы в нём и откуда брать серию.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use animebox_core::{Core, EpisodeItem, Playable};
use animebox_lan::{Episode, Error, Found, Guest, Host, Knock, PORT, Program, Shelf, networks, search};
use animebox_together::{Error as RoomError, Pass, Rooms, View};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::Serialize;
use tauri::{AppHandle, Emitter, async_runtime::spawn_blocking};
use tokio::sync::oneshot;

const SEARCH: Duration = Duration::from_millis(800);

type Answer<T> = Result<T, String>;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[derive(Default)]
pub struct Lan(Mutex<State>);

#[derive(Default)]
struct State {
    side: Side,
    found: Vec<Found>,
    /// Лобби, куда нас уже впускали: вернуться можно без новой просьбы.
    known: HashMap<String, Arc<Guest>>,
    /// Перестать ждать решения хозяина.
    cancel: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
enum Side {
    #[default]
    None,
    Host(Host),
    Guest(Arc<Guest>),
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Host,
    Guest,
}

#[derive(Serialize)]
pub struct Nearby {
    /// Есть ли вообще Wi-Fi или кабель.
    online: bool,
    lobbies: Vec<Lobby>,
}

#[derive(Serialize)]
struct Lobby {
    id: String,
    name: String,
}

#[derive(Serialize)]
pub struct Shared {
    title: String,
    /// Ссылка или сама картинка.
    poster: Option<String>,
    poster_file: Option<PathBuf>,
    episodes: Vec<EpisodeItem>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum KnockEvent {
    Here { id: u64, name: String },
    Gone { id: u64 },
}

struct Library(Core);

impl Shelf for Library {
    fn program(&self, id: &str) -> Option<Program> {
        let title = self.0.saved_title(id).ok()??;
        let episode = |saved: &animebox_core::LibraryEpisode| Episode {
            number: saved.number,
            voice: saved.voice.clone(),
            quality: saved.quality,
        };
        Some(Program {
            episodes: title.episodes.iter().map(episode).collect(),
            title: title.title,
            poster: title.poster,
            year: title.year,
            description: title.description,
        })
    }

    fn poster(&self, id: &str) -> Option<PathBuf> {
        self.0.saved_title(id).ok()??.poster_file
    }

    fn episode(&self, id: &str, number: f64) -> Option<PathBuf> {
        self.0.saved_file(id, number).ok()?
    }
}

impl Lan {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn role(&self) -> Option<Role> {
        match self.lock().side {
            Side::None => None,
            Side::Host(_) => Some(Role::Host),
            Side::Guest(_) => Some(Role::Guest),
        }
    }

    fn guest(&self) -> Option<Arc<Guest>> {
        match &self.lock().side {
            Side::Guest(guest) => Some(guest.clone()),
            _ => None,
        }
    }

    pub async fn search(&self, sweep: bool) -> Nearby {
        let networks = spawn_blocking(networks).await.unwrap_or_default();
        let known = self.lock().found.clone();
        let found = search(&networks, PORT, SEARCH, sweep, &known).await;
        let lobbies = found.iter().map(|found| Lobby { id: found.id.clone(), name: found.name.clone() });
        let nearby = Nearby { online: !networks.is_empty(), lobbies: lobbies.collect() };
        self.lock().found = found;
        nearby
    }

    pub async fn host(&self, app: AppHandle, core: &Core, rooms: &Rooms, name: &str) -> Answer<View> {
        self.close().await;
        let knocks = move |knock| {
            let event = match knock {
                Knock::Here { id, name } => KnockEvent::Here { id, name },
                Knock::Gone { id } => KnockEvent::Gone { id },
            };
            let _ = app.emit("knock", event);
        };
        let host = Host::open(name, PORT, networks, Library(core.clone()), knocks).await.map_err(text)?;
        let pass = Pass::parse(&host.pass().text()).map_err(text)?;
        self.lock().side = Side::Host(host);
        let joined = rooms.join(&pass, name, None, name).await;
        if joined.is_err() {
            self.close().await;
        }
        joined.map_err(text)
    }

    pub async fn enter(&self, rooms: &Rooms, id: &str, name: &str) -> Answer<Option<View>> {
        let (lobby, known) = {
            let state = self.lock();
            let lobby = state.found.iter().find(|found| found.id == id).cloned();
            (lobby.ok_or("этого лобби уже нет")?, state.known.get(id).cloned())
        };
        let guest = match known {
            Some(guest) => Arc::new(guest.again(&lobby).map_err(text)?),
            None => {
                let (cancel, cancelled) = oneshot::channel();
                self.lock().cancel = Some(cancel);
                let guest = tokio::select! {
                    guest = Guest::knock(&lobby, name) => Arc::new(guest.map_err(text)?),
                    Ok(()) = cancelled => return Ok(None),
                };
                self.lock().known.insert(id.to_owned(), guest.clone());
                guest
            }
        };
        let gone = |error| {
            tracing::warn!("лобби рядом: {error}");
            match error {
                // Лобби ответило отказом: например, в нём нет мест.
                RoomError::Refused(reason) => reason.to_string(),
                _ => Error::Silent.to_string(),
            }
        };
        let lobbies = rooms.lobbies(guest.pass()).await.map_err(gone)?;
        let code = lobbies.into_iter().next().ok_or("хозяин уже закрыл лобби")?.code;
        // Серия может включиться сразу после входа, поэтому откуда её брать, решаем до него.
        self.lock().side = Side::Guest(guest.clone());
        let joined = rooms.join(guest.pass(), name, Some(&code), "").await;
        if joined.is_err() {
            self.forget();
        }
        joined.map(Some).map_err(gone)
    }

    pub fn cancel(&self) {
        if let Some(cancel) = self.lock().cancel.take() {
            let _ = cancel.send(());
        }
    }

    pub fn answer(&self, knock: u64, allow: bool) {
        if let Side::Host(host) = &self.lock().side {
            host.answer(knock, allow);
        }
    }

    /// Лобби закрылось само.
    pub fn forget(&self) {
        // Хозяин перестаёт раздавать, когда его удаляют. Делаем это, уже отпустив блокировку.
        let _side = std::mem::take(&mut self.lock().side);
    }

    /// Выходим. Хозяин заодно прощается с гостями.
    pub async fn close(&self) {
        let side = std::mem::take(&mut self.lock().side);
        if let Side::Host(host) = side {
            host.close().await;
        }
    }

    /// Серия в лобби рядом. `None` — мы не в нём, и серию надо искать как обычно.
    pub async fn play(&self, core: &Core, id: &str, number: f64) -> Option<Answer<Playable>> {
        match self.role()? {
            Role::Host => {
                let found = core.play_saved(id, number).map_err(text);
                if let (Ok(_), Side::Host(host)) = (&found, &self.lock().side) {
                    host.show(id);
                }
                Some(found)
            }
            Role::Guest => {
                let guest = self.guest()?;
                Some(borrow(core, &guest, id, number).await)
            }
        }
    }

    pub async fn shared(&self, core: &Core, id: &str) -> Answer<Shared> {
        let Some(guest) = self.guest() else {
            let (core, id) = (core.clone(), id.to_owned());
            let saved = move || -> animebox_core::Result<Option<Shared>> {
                let Some(title) = core.saved_title(&id)? else { return Ok(None) };
                let episodes = core.progress(&id, title.episodes.iter().map(|episode| episode.number))?;
                let (title, poster, poster_file) = (title.title, title.poster, title.poster_file);
                Ok(Some(Shared { title, poster, poster_file, episodes }))
            };
            let saved = spawn_blocking(saved).await.map_err(text)?.map_err(text)?;
            return saved.ok_or_else(|| "это аниме не скачано".into());
        };
        let (program, poster) = tokio::join!(guest.program(id), guest.poster(id));
        let program = program.map_err(text)?;
        let episodes = core.progress(id, program.episodes.iter().map(|episode| episode.number));
        Ok(Shared {
            title: program.title,
            poster: poster.as_deref().and_then(picture),
            poster_file: None,
            episodes: episodes.map_err(text)?,
        })
    }
}

/// Серия с диска хозяина.
async fn borrow(core: &Core, guest: &Guest, id: &str, number: f64) -> Answer<Playable> {
    let program = guest.program(id).await.map_err(text)?;
    let episode = program.episodes.iter().find(|episode| episode.number == number);
    let episode = episode.ok_or_else(|| Error::NoEpisode.to_string())?;
    core.remember(id, &program.title, program.poster.as_deref(), program.year, &program.description)
        .map_err(text)?;
    let place = core.place(id, number).map_err(text)?;
    let url = guest.episode(id, number);
    Ok(Playable::ready(url, false, episode.voice.clone(), episode.quality, place))
}

/// Картинка прямо в тексте: страница программы не ходит на чужие адреса без шифрования.
fn picture(data: &[u8]) -> Option<String> {
    let kind = match data {
        [0xff, 0xd8, 0xff, ..] => "jpeg",
        [0x89, b'P', b'N', b'G', ..] => "png",
        [b'R', b'I', b'F', b'F', ..] => "webp",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "avif",
        _ => return None,
    };
    Some(format!("data:image/{kind};base64,{}", BASE64_STANDARD.encode(data)))
}
