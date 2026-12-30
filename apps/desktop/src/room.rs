//! Комната управляет плеером, а плеер рассказывает ей, что с ним происходит.

use animebox_together::{Event, Rooms, Screen};
use tauri::{AppHandle, Emitter, Manager};

use crate::{
    discord::Discord,
    lan::Lan,
    player::{Player, PlayerEvent},
};

struct Window(AppHandle);

impl Window {
    fn player(&self, act: impl FnOnce(&Player) -> libmpv2::Result<()>) {
        if let Some(player) = self.0.try_state::<Player>()
            && let Err(error) = act(&player)
        {
            tracing::warn!("комната не управляет плеером: {error}");
        }
    }
}

impl Screen for Window {
    fn pause(&self, pause: bool) {
        self.player(|player| player.set_pause(pause));
    }

    fn seek(&self, seconds: f64) {
        self.player(|player| player.seek(seconds));
    }

    fn speed(&self, speed: f64) {
        self.player(|player| player.set_speed(speed));
    }
}

pub fn rooms(app: &AppHandle) -> Rooms {
    let window = app.clone();
    Rooms::new(Window(app.clone()), move |event| {
        let company = match &event {
            Event::State { view } => Some(view.members.len()),
            Event::Closed { .. } => Some(0),
            Event::Chat { .. } => None,
        };
        if let (Event::Closed { .. }, Some(lan)) = (&event, window.try_state::<Lan>()) {
            lan.forget();
        }
        if let (Some(company), Some(discord)) = (company, window.try_state::<Discord>()) {
            discord.company(company);
        }
        let _ = window.emit("room", event);
    })
}

pub fn on_event(rooms: &Rooms, event: &PlayerEvent) {
    match event {
        PlayerEvent::Started => rooms.started(),
        PlayerEvent::Time { value } => rooms.time(*value),
        PlayerEvent::Duration { value } => rooms.duration(*value),
        PlayerEvent::Pause { value } => rooms.paused(*value),
        PlayerEvent::Buffering { value } => rooms.buffering(*value),
        PlayerEvent::Lost | PlayerEvent::Error { .. } => rooms.unload(),
        _ => {}
    }
}
