//! Что сейчас играет. Отсюда место остановки попадает в историю.

use std::sync::{Mutex, MutexGuard, PoisonError};

use animebox_core::Core;

use crate::player::PlayerEvent;

const SAVE_EVERY: f64 = 10.0;

#[derive(Default)]
pub struct Session(Mutex<State>);

#[derive(Default)]
struct State {
    /// Растёт с каждой просьбой открыть или закрыть видео: ответ на старую просьбу не нужен.
    turn: u64,
    playing: Option<Playing>,
}

struct Playing {
    id: String,
    number: f64,
    voice: String,
    time: f64,
    duration: f64,
    saved: f64,
    /// Пока новый файл не показал кадр, время может относиться к прошлому.
    started: bool,
}

impl Session {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Начинает новую просьбу и сохраняет место в том, что играло.
    /// `change` меняет плеер под той же блокировкой, чтобы просьбы не перемешались.
    pub fn next_turn<T>(&self, core: &Core, change: impl FnOnce() -> T) -> (u64, T) {
        let mut state = self.lock();
        if let Some(playing) = state.playing.take() {
            playing.save(core);
        }
        state.turn += 1;
        (state.turn, change())
    }

    /// `None`, если за время поиска ссылки попросили уже другое: тогда `open` не вызывается.
    pub fn start<T>(
        &self,
        turn: u64,
        id: &str,
        number: f64,
        voice: &str,
        open: impl FnOnce() -> T,
    ) -> Option<T> {
        let mut state = self.lock();
        if state.turn != turn {
            return None;
        }
        state.playing = Some(Playing {
            id: id.to_owned(),
            number,
            voice: voice.to_owned(),
            time: 0.0,
            duration: 0.0,
            saved: 0.0,
            started: false,
        });
        Some(open())
    }

    pub fn on_event(&self, core: &Core, event: &PlayerEvent) {
        let mut state = self.lock();
        let Some(playing) = &mut state.playing else {
            return;
        };
        match event {
            PlayerEvent::Started => playing.started = true,
            PlayerEvent::Duration { value } => playing.duration = *value,
            PlayerEvent::Time { value } if playing.started => {
                playing.time = *value;
                if (playing.time - playing.saved).abs() >= SAVE_EVERY {
                    playing.saved = playing.time;
                    playing.save(core);
                }
            }
            PlayerEvent::Pause { value: true } | PlayerEvent::Lost => playing.save(core),
            PlayerEvent::Ended => {
                playing.time = playing.duration;
                playing.save(core);
            }
            _ => {}
        }
    }
}

impl Playing {
    fn save(&self, core: &Core) {
        if !self.started || self.time < 1.0 {
            return;
        }
        if let Err(error) = core.save_position(&self.id, self.number, &self.voice, self.time, self.duration) {
            tracing::error!("место просмотра не сохранено: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use animebox_core::Paths;

    #[test]
    fn late_answer_does_not_replace_the_new_request() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let _guard = runtime.enter();
        let folder = std::env::temp_dir().join(format!("animebox-session-{}", std::process::id()));
        let paths = Paths { data: folder.clone(), library: folder.clone(), ffmpeg: "ffmpeg".into() };
        let core = Core::open(paths).unwrap();
        let session = Session::default();
        let (first, ()) = session.next_turn(&core, || ());
        let (second, ()) = session.next_turn(&core, || ());
        assert!(session.start(first, "a", 1.0, "", || panic!("старое видео открылось")).is_none());
        assert!(session.start(second, "b", 1.0, "", || ()).is_some());

        // Обрыв связи — не конец серии: место остаётся прежним.
        let place = || {
            let state = session.lock();
            state.playing.as_ref().map(|playing| playing.time)
        };
        session.on_event(&core, &PlayerEvent::Started);
        session.on_event(&core, &PlayerEvent::Duration { value: 1400.0 });
        session.on_event(&core, &PlayerEvent::Time { value: 300.0 });
        session.on_event(&core, &PlayerEvent::Lost);
        assert_eq!(place(), Some(300.0));
        session.on_event(&core, &PlayerEvent::Ended);
        assert_eq!(place(), Some(1400.0));
        drop(core);
        let _ = std::fs::remove_dir_all(folder);
    }
}
