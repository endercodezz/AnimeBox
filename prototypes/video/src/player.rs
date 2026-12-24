//! Управление mpv. Одинаково для всех платформ.

use std::{
    sync::{Mutex, PoisonError, mpsc},
    thread,
    time::Duration,
};

use libmpv2::{
    Format, Mpv, MpvInitializer,
    events::{Event, PropertyData},
};
use serde::Serialize;

pub struct Player {
    mpv: &'static Mpv,
    gate: Mutex<Gate>,
    /// Закрывается, когда поток событий получил от mpv завершение.
    stopped: Mutex<mpsc::Receiver<()>>,
}

/// До готовности видео запоминаем последнюю просьбу открыть файл.
enum Gate {
    Waiting(Option<(String, String)>),
    Ready,
}

#[derive(Serialize)]
pub struct Snapshot {
    pub time: f64,
    pub duration: f64,
    pub pause: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum PlayerEvent {
    Time {
        value: f64,
    },
    Duration {
        value: f64,
    },
    Pause {
        value: bool,
    },
    Loaded {
        video: String,
        hwdec: String,
        vo: String,
    },
    Error {
        message: String,
    },
}

/// Настройки, общие для всех способов вывода.
pub fn common_options(init: &MpvInitializer) -> libmpv2::Result<()> {
    if let Ok(path) = std::env::var("MPV_LOG") {
        init.set_option("log-file", path.as_str())?;
    }
    let hwdec = std::env::var("MPV_HWDEC").unwrap_or_else(|_| "auto-safe".into());
    init.set_option("hwdec", hwdec.as_str())?;
    init.set_option("keep-open", "yes")?;
    init.set_option("ytdl", "no")?;
    init.set_option("load-scripts", "no")?;
    init.set_option("osc", "no")?;
    init.set_option("input-default-bindings", "no")?;
    init.set_option("input-vo-keyboard", "no")?;
    init.set_option("input-cursor", "no")
}

impl Player {
    /// `emit` получает события mpv; когда он возвращает `false`, пересылка прекращается.
    pub fn new(
        mpv: &'static Mpv,
        emit: impl Fn(PlayerEvent) -> bool + Send + 'static,
    ) -> libmpv2::Result<Self> {
        let events = mpv.create_client(Some("events"))?;
        events.observe_property("time-pos", Format::Double, 0)?;
        events.observe_property("duration", Format::Double, 0)?;
        events.observe_property("pause", Format::Flag, 0)?;
        let (running, stopped) = mpsc::channel();
        thread::spawn(move || {
            let _running: mpsc::Sender<()> = running;
            forward_events(&events, emit);
        });
        Ok(Self {
            mpv,
            gate: Mutex::new(Gate::Waiting(None)),
            stopped: Mutex::new(stopped),
        })
    }

    /// Останавливает mpv. Без этого его потоки работают, пока процесс выгружает библиотеки,
    /// и на Linux выход заканчивается падением.
    pub fn stop(&self) {
        if self.mpv.command("quit", &[]).is_ok() {
            let stopped = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = stopped.recv_timeout(Duration::from_secs(3));
        }
    }

    pub fn mark_ready(&self) -> libmpv2::Result<()> {
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        match std::mem::replace(&mut *gate, Gate::Ready) {
            Gate::Waiting(Some((target, referrer))) => self.load(&target, &referrer),
            _ => Ok(()),
        }
    }

    /// Состояние для интерфейса, который загрузился позже первых событий.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            time: self.mpv.get_property("time-pos").unwrap_or_default(),
            duration: self.mpv.get_property("duration").unwrap_or_default(),
            pause: self.mpv.get_property("pause").unwrap_or_default(),
        }
    }

    pub fn open(&self, target: &str, referrer: &str) -> libmpv2::Result<()> {
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        if let Gate::Waiting(pending) = &mut *gate {
            *pending = Some((target.to_owned(), referrer.to_owned()));
            return Ok(());
        }
        self.load(target, referrer)
    }

    fn load(&self, target: &str, referrer: &str) -> libmpv2::Result<()> {
        self.mpv.set_property("referrer", referrer)?;
        self.mpv.set_property("user-agent", "AnimeBox-prototype")?;
        self.mpv.set_property("pause", false)?;
        self.mpv.command("loadfile", &[target, "replace"])
    }

    pub fn toggle_pause(&self) -> libmpv2::Result<()> {
        self.mpv.command("cycle", &["pause"])
    }

    pub fn seek(&self, seconds: f64) -> libmpv2::Result<()> {
        self.mpv
            .command("seek", &[&seconds.to_string(), "relative+exact"])
    }
}

fn forward_events(mpv: &Mpv, emit: impl Fn(PlayerEvent) -> bool) {
    loop {
        let event = match mpv.wait_event(-1.0) {
            None => continue,
            Some(Ok(Event::Shutdown)) => return,
            Some(Ok(Event::PropertyChange { name, change, .. })) => match (name, change) {
                ("time-pos", PropertyData::Double(value)) => PlayerEvent::Time { value },
                ("duration", PropertyData::Double(value)) => PlayerEvent::Duration { value },
                ("pause", PropertyData::Flag(value)) => PlayerEvent::Pause { value },
                _ => continue,
            },
            // К этому моменту первый кадр показан и декодер уже выбран.
            Some(Ok(Event::PlaybackRestart)) => {
                let get = |name| mpv.get_property::<String>(name).unwrap_or_default();
                let (video, hwdec, vo) =
                    (get("video-codec"), get("hwdec-current"), get("current-vo"));
                println!("воспроизведение: {video}; hwdec={hwdec}; vo={vo}");
                PlayerEvent::Loaded { video, hwdec, vo }
            }
            Some(Ok(_)) => continue,
            Some(Err(error)) => {
                eprintln!("ошибка mpv: {error}");
                PlayerEvent::Error {
                    message: error.to_string(),
                }
            }
        };
        if !emit(event) {
            return;
        }
    }
}
