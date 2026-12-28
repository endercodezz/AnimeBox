//! Лобби в одной сети: кто мы в нём и откуда брать серию.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use animebox_core::{Core, EpisodeItem, Loan, Playable};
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
            extension: saved.path.extension().unwrap_or_default().to_string_lossy().to_lowercase(),
            compressed: saved
                .path
                .file_stem()
                .is_some_and(|name| name.to_string_lossy().contains(".steamdeck")),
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

    /// Гость забирает серии себе. Возвращает, сколько добавлено в загрузки.
    pub async fn save(&self, core: &Core, id: &str, numbers: &[f64]) -> Answer<usize> {
        let guest = self.guest().ok_or("лобби уже закрыто")?;
        let (program, poster) = tokio::join!(guest.program(id), guest.poster(id));
        let program = program.map_err(text)?;
        remember(core, id, &program)?;
        let (http, poster) = (guest.downloads().map_err(text)?, poster.map(Arc::new));
        let wanted = program.episodes.into_iter().filter(|episode| numbers.contains(&episode.number));
        let loans = wanted.map(|episode| Loan {
            url: guest.episode(id, episode.number),
            number: episode.number,
            voice: episode.voice,
            quality: episode.quality,
            extension: episode.extension,
            compressed: episode.compressed,
            poster: poster.clone(),
            http: http.clone(),
        });
        core.save_loans(id, loans.collect()).map_err(text)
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

fn remember(core: &Core, id: &str, program: &Program) -> Answer<()> {
    core.remember(id, &program.title, program.poster.as_deref(), program.year, &program.description)
        .map_err(text)
}

/// Серия с диска хозяина.
async fn borrow(core: &Core, guest: &Guest, id: &str, number: f64) -> Answer<Playable> {
    let program = guest.program(id).await.map_err(text)?;
    let episode = program.episodes.iter().find(|episode| episode.number == number);
    let episode = episode.ok_or_else(|| Error::NoEpisode.to_string())?;
    remember(core, id, &program)?;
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

#[cfg(test)]
mod tests {
    use std::{
        fs,
        net::{Ipv4Addr, UdpSocket},
        path::Path,
        process::Command,
    };

    use animebox_core::{Event, JobState, Paths};
    use animebox_lan::Network;
    use tokio::{sync::mpsc::unbounded_channel, time::timeout};

    use super::*;

    const HERE: Network = Network { own: Ipv4Addr::LOCALHOST, everyone: Ipv4Addr::LOCALHOST };
    const ID: &str = "animego:/anime/keyon-1";

    fn open(root: &Path) -> Core {
        let paths = Paths { data: root.join("data"), library: root.join("library"), ffmpeg: "ffmpeg".into() };
        Core::open(paths).unwrap()
    }

    /// Хозяин и гость целиком: от библиотеки одного до библиотеки другого.
    #[tokio::test]
    #[ignore = "нужен ffmpeg"]
    async fn guest_keeps_the_episode_of_the_host() {
        let root = std::env::temp_dir().join(format!("animebox-save-{}", std::process::id()));
        let shelf = root.join("host/library/Кэйон!");
        fs::create_dir_all(&shelf).unwrap();
        let clip = "-f lavfi -i testsrc2=duration=2 -f lavfi -i sine=duration=2 -c:v mjpeg";
        let file = shelf.join("Episode 01.mkv");
        assert!(Command::new("ffmpeg").args(clip.split(' ')).arg(&file).output().unwrap().status.success());
        let poster = [0xff, 0xd8, 0xff, 1, 2, 3];
        fs::write(shelf.join("poster.jpg"), poster).unwrap();
        let note = format!(
            r#"{{"id":"{ID}","title":"Кэйон!","year":2009,"episodes":[{{"number":1,"voice":"AniDUB","quality":720,"file":"Episode 01.mkv"}}]}}"#
        );
        fs::write(shelf.join("animebox.json"), note).unwrap();
        let (owner, friend) = (open(&root.join("host")), open(&root.join("guest")));
        assert_eq!(owner.rescan().unwrap().added, 1);

        let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (send, mut knocks) = unbounded_channel();
        let host = Host::open("Дима", port, || vec![HERE], Library(owner), move |knock| _ = send.send(knock));
        let host = host.await.unwrap();
        host.show(ID);
        let found = search(&[HERE], port, Duration::from_millis(400), false, &[]).await.remove(0);
        let allow = async {
            let Some(Knock::Here { id, .. }) = knocks.recv().await else { panic!() };
            host.answer(id, true);
        };
        let guest = tokio::join!(Guest::knock(&found, "Аня"), allow).0.unwrap();
        let lan = Lan::default();
        assert!(lan.save(&friend, ID, &[1.0]).await.is_err());
        lan.lock().side = Side::Guest(Arc::new(guest));

        let mut events = friend.events();
        assert_eq!(lan.save(&friend, ID, &[1.0, 2.0]).await.unwrap(), 1);
        let done = async {
            loop {
                if let Ok(Event::Job { job }) = events.recv().await
                    && matches!(job.state, JobState::Done | JobState::Failed)
                {
                    return job;
                }
            }
        };
        let job = timeout(Duration::from_secs(20), done).await.unwrap();
        assert_eq!((job.state, job.error), (JobState::Done, None));
        let saved = friend.library().unwrap().remove(0);
        assert_eq!((saved.title.as_str(), saved.year), ("Кэйон!", Some(2009)));
        assert_eq!(fs::read(saved.poster_file.unwrap()).unwrap(), poster);
        assert_eq!(fs::read(&saved.episodes[0].path).unwrap(), fs::read(&file).unwrap());
        assert_eq!((saved.episodes[0].voice.as_str(), saved.episodes[0].quality), ("AniDUB", 720));
        assert!(lan.shared(&friend, ID).await.unwrap().episodes[0].downloaded);
        drop((host, lan, friend));
        let _ = fs::remove_dir_all(root);
    }
}
