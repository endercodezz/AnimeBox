//! Управление mpv. Одинаково для всех платформ.

use std::{
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::Duration,
};

use libmpv2::{
    Format, Mpv, MpvInitializer,
    events::{Event, PropertyData},
    mpv_error,
};
use serde::Serialize;
use serde_json::Value;

use crate::output;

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
    /// Открыть на паузе: в комнате серию начинают вместе.
    pub paused: bool,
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
    /// Дорожки открытого файла. Приходят и после переключения.
    Tracks {
        audio: Vec<Track>,
        subtitles: Vec<Track>,
    },
    Started,
    Ended,
    /// Видео оборвалось посреди серии: пропала связь.
    Lost,
    Error {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Track {
    pub id: i64,
    pub name: String,
    pub selected: bool,
}

/// Настройки, общие для всех способов вывода.
pub fn common_options(init: &MpvInitializer) -> libmpv2::Result<()> {
    for (name, value) in [
        ("hwdec", "auto-safe"),
        ("keep-open", "yes"),
        ("config", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("input-cursor", "no"),
        // Запас нужен только видео из сети: скачанную серию mpv читает с диска по ходу просмотра.
        ("cache", "auto"),
        ("demuxer-max-bytes", "64MiB"),
        ("demuxer-max-back-bytes", "16MiB"),
        ("network-timeout", "30"),
        ("alang", "ru,rus"),
        ("slang", "ru,rus"),
        // Нет звукового устройства — показываем видео без звука.
        ("audio-fallback-to-null", "yes"),
    ] {
        init.set_option(name, value)?;
    }
    // В сборке mpv без Lua, как для macOS, этих настроек нет: выключать нечего.
    for name in ["ytdl", "load-scripts", "osc"] {
        match init.set_option(name, "no") {
            Err(libmpv2::Error::Raw(mpv_error::OptionNotFound)) => {}
            result => result?,
        }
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
        events.observe_property("track-list", Format::String, 0)?;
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

    pub fn version(&self) -> libmpv2::Result<String> {
        self.mpv.get_property("mpv-version")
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
        // Номера дорожек прошлого файла новому не подходят.
        self.mpv.set_property("aid", "auto")?;
        self.mpv.set_property("sid", "auto")?;
        self.mpv.set_property("pause", media.paused)?;
        self.mpv.command("loadfile", &[&media.url, "replace"])
    }

    /// Готовит место для видео, ещё не зная, что откроется.
    pub fn show(&self) -> libmpv2::Result<()> {
        output::show(self.mpv, true)
    }

    /// Закрывает видео и отдаёт память вывода.
    pub fn hide(&self) -> libmpv2::Result<()> {
        self.close()?;
        output::show(self.mpv, false)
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

    pub fn set_audio(&self, track: i64) -> libmpv2::Result<()> {
        self.mpv.set_property("aid", track)
    }

    pub fn set_subtitles(&self, track: Option<i64>) -> libmpv2::Result<()> {
        match track {
            Some(track) => self.mpv.set_property("sid", track),
            None => self.mpv.set_property("sid", "no"),
        }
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

/// mpv отдаёт список дорожек в JSON.
fn tracks(list: &str) -> PlayerEvent {
    let list: Vec<Value> = serde_json::from_str(list).unwrap_or_default();
    let of = |kind: &str| {
        let list = list.iter().filter(|track| track["type"] == kind);
        let track = |(index, track): (usize, &Value)| {
            let text = |name: &str| track[name].as_str().map(str::trim).filter(|text| !text.is_empty());
            let name = match (text("title"), text("lang").map(language)) {
                (Some(title), Some(language)) => format!("{title} ({language})"),
                (Some(title), None) => title.to_owned(),
                (None, Some(language)) => language.to_owned(),
                (None, None) => format!("Дорожка {}", index + 1),
            };
            Some(Track { id: track["id"].as_i64()?, name, selected: track["selected"] == true })
        };
        list.enumerate().filter_map(track).collect()
    };
    PlayerEvent::Tracks { audio: of("audio"), subtitles: of("sub") }
}

fn language(code: &str) -> &str {
    match code.split('-').next().unwrap_or(code) {
        "ru" | "rus" => "русский",
        "ja" | "jpn" => "японский",
        "en" | "eng" => "английский",
        "uk" | "ukr" => "украинский",
        _ => code,
    }
}

/// mpv присылает время на каждый кадр. Интерфейсу столько не нужно, а каждое событие стоит памяти и процессора.
struct Pace {
    step: f64,
    last: f64,
}

impl Pace {
    fn new(step: f64) -> Self {
        Self { step, last: f64::NEG_INFINITY }
    }

    fn passes(&mut self, value: f64) -> bool {
        let passes = (value - self.last).abs() >= self.step;
        if passes {
            self.last = value;
        }
        passes
    }
}

/// Без связи mpv тоже доходит до «конца» — там, где кончилось скачанное.
/// Небольшой остаток не считаем: длительность в файле бывает неточной.
fn end(time: f64, duration: f64) -> PlayerEvent {
    if duration - time > (duration * 0.05).max(10.0) { PlayerEvent::Lost } else { PlayerEvent::Ended }
}

fn forward_events(mpv: &Mpv, emit: impl Fn(PlayerEvent) -> bool) {
    let (mut time_pace, mut cache_pace) = (Pace::new(0.25), Pace::new(1.0));
    let (mut time, mut duration) = (0.0, 0.0);
    loop {
        let event = match mpv.wait_event(-1.0) {
            None => continue,
            Some(Ok(Event::Shutdown)) => return,
            Some(Ok(Event::PropertyChange { name, change, .. })) => match (name, change) {
                ("time-pos", PropertyData::Double(value)) => {
                    time = value;
                    if !time_pace.passes(value) {
                        continue;
                    }
                    PlayerEvent::Time { value }
                }
                ("duration", PropertyData::Double(value)) => {
                    duration = value;
                    PlayerEvent::Duration { value }
                }
                ("demuxer-cache-time", PropertyData::Double(value)) => {
                    if !cache_pace.passes(value) {
                        continue;
                    }
                    PlayerEvent::Cached { value }
                }
                ("pause", PropertyData::Flag(value)) => PlayerEvent::Pause { value },
                ("paused-for-cache", PropertyData::Flag(value)) => PlayerEvent::Buffering { value },
                ("track-list", PropertyData::Str(list)) => tracks(list),
                ("eof-reached", PropertyData::Flag(true)) => end(time, duration),
                _ => continue,
            },
            // К этому моменту показан первый кадр: после открытия или после перемотки.
            Some(Ok(Event::PlaybackRestart)) => PlayerEvent::Started,
            Some(Ok(Event::StartFile)) => {
                // Первые значения нового файла нужны, даже если они близки к прошлым.
                (time_pace, cache_pace) = (Pace::new(0.25), Pace::new(1.0));
                (time, duration) = (0.0, 0.0);
                continue;
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_connection_is_not_the_end() {
        assert!(matches!(end(12.0, 60.0), PlayerEvent::Lost));
        assert!(matches!(end(1300.0, 1440.0), PlayerEvent::Lost));
        assert!(matches!(end(1439.9, 1440.0), PlayerEvent::Ended));
        assert!(matches!(end(1400.0, 1440.0), PlayerEvent::Ended));
        assert!(matches!(end(0.0, 0.0), PlayerEvent::Ended));
    }

    #[test]
    fn time_is_sent_a_few_times_a_second() {
        let mut pace = Pace::new(0.25);
        let sent = (0..240).filter(|frame| pace.passes(f64::from(*frame) / 24.0)).count();
        assert_eq!(sent, 40);
        assert!(pace.passes(3.0), "перемотка назад видна сразу");
    }

    #[test]
    fn track_names() {
        let list = r#"[{"id":1,"type":"video","selected":true},
            {"id":1,"type":"audio","lang":"jpn","selected":false},
            {"id":2,"type":"audio","title":"AniDUB","lang":"rus","selected":true},
            {"id":3,"type":"audio"},{"id":1,"type":"sub","title":"Надписи","selected":false}]"#;
        let PlayerEvent::Tracks { audio, subtitles } = tracks(list) else { panic!() };
        let names: Vec<_> =
            audio.iter().map(|track| (track.id, track.name.as_str(), track.selected)).collect();
        assert_eq!(names, [(1, "японский", false), (2, "AniDUB (русский)", true), (3, "Дорожка 3", false)]);
        assert_eq!(subtitles[0].name, "Надписи");
    }
}
