//! Плеер: окно libmpv или, для проверок, libmpv без картинки и звука.

use std::{
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use animebox_together::{Rooms, Screen};
use libmpv2::{
    Format, Mpv,
    events::{Event, PropertyData},
};

#[derive(Clone)]
pub struct Player(pub &'static Mpv, Arc<(Mutex<Seen>, Condvar)>);

#[derive(Default)]
struct Seen {
    frames: u32,
    stalls: u32,
}

impl Player {
    pub fn new(hidden: bool, cache: u32) -> anyhow::Result<Self> {
        let (ahead, back) = (format!("{cache}MiB"), format!("{}MiB", cache / 4));
        let mpv = Mpv::with_initializer(|init| {
            // Как в приложении.
            for (name, value) in [
                ("hwdec", "auto-safe"),
                ("keep-open", "yes"),
                ("config", "no"),
                ("input-default-bindings", "no"),
                ("cache", "auto"),
                ("demuxer-max-bytes", ahead.as_str()),
                ("demuxer-max-back-bytes", back.as_str()),
                ("network-timeout", "30"),
                ("audio-fallback-to-null", "yes"),
                ("vo", if hidden { "null" } else { "gpu" }),
                ("ao", if hidden { "null" } else { "" }),
                ("force-window", if hidden { "no" } else { "yes" }),
                ("geometry", "50%"),
            ] {
                init.set_option(name, value)?;
            }
            Ok(())
        })?;
        Ok(Self(Box::leak(Box::new(mpv)), Arc::default()))
    }

    /// Рассказывает лобби, что происходит с плеером.
    pub fn report(&self, rooms: Rooms) -> anyhow::Result<()> {
        let events = self.0.create_client(Some("events"))?;
        events.observe_property("time-pos", Format::Double, 0)?;
        events.observe_property("duration", Format::Double, 0)?;
        events.observe_property("pause", Format::Flag, 0)?;
        events.observe_property("paused-for-cache", Format::Flag, 0)?;
        let seen = self.1.clone();
        // Лобби создаёт задачи tokio и из этого потока.
        let runtime = tokio::runtime::Handle::current();
        std::thread::spawn(move || {
            let _inside = runtime.enter();
            let mut last = f64::MIN;
            loop {
                match events.wait_event(-1.0) {
                    Some(Ok(Event::Shutdown)) => return,
                    Some(Ok(Event::PlaybackRestart)) => {
                        rooms.started();
                        seen.0.lock().unwrap().frames += 1;
                        seen.1.notify_all();
                    }
                    Some(Ok(Event::PropertyChange { name, change, .. })) => match (name, change) {
                        ("time-pos", PropertyData::Double(value)) if (value - last).abs() >= 0.25 => {
                            last = value;
                            rooms.time(value);
                        }
                        ("duration", PropertyData::Double(value)) => rooms.duration(value),
                        ("pause", PropertyData::Flag(value)) => rooms.paused(value),
                        ("paused-for-cache", PropertyData::Flag(value)) => {
                            seen.0.lock().unwrap().stalls += u32::from(value);
                            rooms.buffering(value);
                        }
                        _ => {}
                    },
                    Some(Err(error)) => println!("mpv: {error}"),
                    _ => {}
                }
            }
        });
        Ok(())
    }

    pub fn load(&self, from: &str, start: f64) -> anyhow::Result<()> {
        self.0.set_property("start", start.to_string().as_str())?;
        self.0.set_property("pause", true)?;
        self.0.command("loadfile", &[from])?;
        Ok(())
    }

    pub fn time(&self) -> f64 {
        self.0.get_property("time-pos").unwrap_or(-1.0)
    }

    pub fn frames(&self) -> u32 {
        self.1.0.lock().unwrap().frames
    }

    /// Сколько раз видео останавливалось, чтобы докачать.
    pub fn stalls(&self) -> u32 {
        self.1.0.lock().unwrap().stalls
    }

    /// Ждёт кадр после открытия или перемотки. `before` — сколько их было до неё.
    pub fn wait_frame(&self, before: u32) -> Option<Duration> {
        let started = Instant::now();
        let seen = self.1.0.lock().unwrap();
        let (_seen, late) =
            self.1.1.wait_timeout_while(seen, Duration::from_secs(30), |seen| seen.frames <= before).unwrap();
        (!late.timed_out()).then(|| started.elapsed())
    }
}

impl Screen for Player {
    fn pause(&self, pause: bool) {
        let _ = self.0.set_property("pause", pause);
    }

    fn seek(&self, seconds: f64) {
        let _ = self.0.command("seek", &[&seconds.to_string(), "absolute+exact"]);
    }

    fn speed(&self, speed: f64) {
        let _ = self.0.set_property("speed", speed);
    }
}
