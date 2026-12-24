//! Управление mpv. Одинаково для всех платформ.

use std::{
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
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

/// Что открыть.
#[derive(Clone, Debug, Default)]
pub struct Media {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub start: f64,
    pub proxy: Option<String>,
}

/// До готовности видео запоминаем последнюю просьбу открыть файл.
enum Gate {
    Waiting(Option<Media>),
    Ready,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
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
    /// До какой секунды видео уже загружено.
    Cached {
        value: f64,
    },
    /// Видео ждёт сеть.
    Buffering {
        value: bool,
    },
    Started,
    Ended,
    Error {
        message: String,
    },
}

/// Настройки, общие для всех способов вывода.
pub fn common_options(init: &MpvInitializer) -> libmpv2::Result<()> {
    for (name, value) in [
        ("hwdec", "auto-safe"),
        ("keep-open", "yes"),
        ("ytdl", "no"),
        ("load-scripts", "no"),
        ("config", "no"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("input-cursor", "no"),
        ("cache", "yes"),
        ("demuxer-max-bytes", "200MiB"),
        ("network-timeout", "30"),
        ("alang", "ru,rus"),
        // Нет звукового устройства — показываем видео без звука.
        ("audio-fallback-to-null", "yes"),
    ] {
        init.set_option(name, value)?;
    }
    Ok(())
}

impl Player {
    /// `emit` вызывается из отдельного потока; когда он возвращает `false`, пересылка прекращается.
    pub fn new(
        mpv: &'static Mpv,
        emit: impl Fn(PlayerEvent) -> bool + Send + 'static,
    ) -> libmpv2::Result<Self> {
        let events = mpv.create_client(Some("events"))?;
        for name in ["time-pos", "duration", "demuxer-cache-time"] {
            events.observe_property(name, Format::Double, 0)?;
        }
        for name in ["pause", "paused-for-cache", "eof-reached"] {
            events.observe_property(name, Format::Flag, 0)?;
        }
        let (running, stopped) = mpsc::channel();
        thread::spawn(move || {
            let _running: mpsc::Sender<()> = running;
            forward_events(&events, emit);
        });
        Ok(Self { mpv, gate: Mutex::new(Gate::Waiting(None)), stopped: Mutex::new(stopped) })
    }

    /// Завершает mpv. Без этого его потоки работают, пока процесс выгружает библиотеки,
    /// и на Linux выход заканчивается падением.
    pub fn quit(&self) {
        if self.mpv.command("quit", &[]).is_ok() {
            let _ = lock(&self.stopped).recv_timeout(Duration::from_secs(3));
        }
    }

    pub fn mark_ready(&self) -> libmpv2::Result<()> {
        let mut gate = lock(&self.gate);
        match std::mem::replace(&mut *gate, Gate::Ready) {
            Gate::Waiting(Some(media)) => self.load(&media),
            _ => Ok(()),
        }
    }

    pub fn open(&self, media: Media) -> libmpv2::Result<()> {
        let mut gate = lock(&self.gate);
        if let Gate::Waiting(pending) = &mut *gate {
            *pending = Some(media);
            return Ok(());
        }
        self.load(&media)
    }

    fn load(&self, media: &Media) -> libmpv2::Result<()> {
        let header = |wanted: &str| {
            let found = media.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case(wanted));
            found.map_or("", |(_, value)| value.as_str())
        };
        // Остальные заголовки mpv принимает списком через запятую.
        let others: Vec<_> = media
            .headers
            .iter()
            .filter(|(name, _)| {
                !name.eq_ignore_ascii_case("referer") && !name.eq_ignore_ascii_case("user-agent")
            })
            .map(|(name, value)| format!("{name}: {}", value.replace(',', "\\,")))
            .collect();
        let start = if media.start > 1.0 { media.start.to_string() } else { "none".to_owned() };
        self.mpv.set_property("referrer", header("referer"))?;
        self.mpv.set_property("user-agent", header("user-agent"))?;
        self.mpv.set_property("http-header-fields", others.join(",").as_str())?;
        self.mpv.set_property("http-proxy", media.proxy.as_deref().unwrap_or_default())?;
        self.mpv.set_property("start", start.as_str())?;
        self.mpv.set_property("pause", false)?;
        self.mpv.command("loadfile", &[&media.url, "replace"])
    }

    pub fn close(&self) -> libmpv2::Result<()> {
        if let Gate::Waiting(pending) = &mut *lock(&self.gate) {
            *pending = None;
        }
        self.mpv.command("stop", &[])
    }

    pub fn set_pause(&self, pause: bool) -> libmpv2::Result<()> {
        self.mpv.set_property("pause", pause)
    }

    pub fn seek(&self, seconds: f64) -> libmpv2::Result<()> {
        self.mpv.command("seek", &[&seconds.max(0.0).to_string(), "absolute+exact"])
    }

    pub fn set_volume(&self, volume: f64) -> libmpv2::Result<()> {
        self.mpv.set_property("volume", volume.clamp(0.0, 100.0))
    }

    pub fn set_speed(&self, speed: f64) -> libmpv2::Result<()> {
        self.mpv.set_property("speed", speed.clamp(0.25, 3.0))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn forward_events(mpv: &Mpv, emit: impl Fn(PlayerEvent) -> bool) {
    loop {
        let event = match mpv.wait_event(-1.0) {
            None => continue,
            Some(Ok(Event::Shutdown)) => return,
            Some(Ok(Event::PropertyChange { name, change, .. })) => match (name, change) {
                ("time-pos", PropertyData::Double(value)) => PlayerEvent::Time { value },
                ("duration", PropertyData::Double(value)) => PlayerEvent::Duration { value },
                ("demuxer-cache-time", PropertyData::Double(value)) => PlayerEvent::Cached { value },
                ("pause", PropertyData::Flag(value)) => PlayerEvent::Pause { value },
                ("paused-for-cache", PropertyData::Flag(value)) => PlayerEvent::Buffering { value },
                ("eof-reached", PropertyData::Flag(true)) => PlayerEvent::Ended,
                _ => continue,
            },
            // К этому моменту показан первый кадр: после открытия или после перемотки.
            Some(Ok(Event::PlaybackRestart)) => PlayerEvent::Started,
            Some(Ok(_)) => continue,
            Some(Err(error)) => {
                tracing::error!("mpv: {error}");
                PlayerEvent::Error { message: "видео не открылось".into() }
            }
        };
        if !emit(event) {
            return;
        }
    }
}
