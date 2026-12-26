//! Совместный просмотр. Между людьми ходят только команды и чат: видео каждый берёт с сайта сам.
//!
//! Время комнаты держит сервер. Участник знает разницу между своими часами и часами сервера и подстраивает плеер.
#![forbid(unsafe_code)]

mod address;
#[cfg(feature = "client")]
mod client;
mod follow;
mod key;
mod pass;
mod seal;

pub use address::{Address, BadAddress};
#[cfg(feature = "client")]
pub use client::{Error, Event, Rooms, Screen, View};
pub use follow::{Follow, follow};
pub use key::{Question, check, prove};
pub use pass::{BadPass, EXTENSION, MIN_PASSWORD, Pass, is_entry, new_password};
pub use seal::{Kind, Seal, random_code};

use serde::{Deserialize, Serialize};

/// Меняется, когда старые программы перестают понимать новый сервер.
pub const PROTOCOL: u32 = 1;
/// Порт сервера, если в адресе его нет.
pub const PORT: u16 = 7733;
/// Путь, по которому сервер ждёт участников. По остальным — страница для браузера.
pub const PATH: &str = "/room";
pub const MAX_NAME: usize = 24;
pub const MAX_TEXT: usize = 500;
/// Длина кода лобби.
pub const CODE: usize = 8;
/// Самое длинное зашифрованное имя, название или сообщение.
pub const MAX_SEALED: usize = 5000;
/// Самое длинное сообщение в байтах.
pub const MAX_MESSAGE: usize = 8 * 1024;

/// Что смотрит комната.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub id: String,
    pub number: f64,
    pub voice: String,
    pub title: String,
}

impl Media {
    /// Серия та же, даже если озвучка другая.
    pub fn same_episode(&self, id: &str, number: f64) -> bool {
        self.id == id && self.number == number
    }

    /// Пришло от чужого человека: длинное и странное не пропускаем.
    pub fn is_sane(&self) -> bool {
        let short = |text: &str, limit: usize| text.len() <= limit && !text.chars().any(char::is_control);
        !self.id.is_empty()
            && short(&self.id, 400)
            && short(&self.voice, 200)
            && short(&self.title, 600)
            && (0.0..100_000.0).contains(&self.number)
    }
}

/// `M` — зашифрованная строка на сервере и в пути, `Media` — у участников.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playback<M = String> {
    /// Растёт с каждой новой серией и перемоткой: команда для того, что было раньше, уже не нужна.
    pub turn: u64,
    pub media: Option<M>,
    /// Секунда серии в момент `at` по часам сервера.
    pub position: f64,
    pub at: f64,
    pub paused: bool,
    /// Ждём, пока у всех откроется серия или закончится перемотка.
    pub waiting: bool,
    pub speed: f64,
    /// Кто изменил.
    pub by: Option<u32>,
}

impl<M> Default for Playback<M> {
    fn default() -> Self {
        Self {
            turn: 0,
            media: None,
            position: 0.0,
            at: 0.0,
            paused: true,
            waiting: false,
            speed: 1.0,
            by: None,
        }
    }
}

impl<M> Playback<M> {
    pub fn map<N>(self, open: impl FnOnce(M) -> Option<N>) -> Playback<N> {
        let Self { turn, media, position, at, paused, waiting, speed, by } = self;
        Playback { turn, media: media.and_then(open), position, at, paused, waiting, speed, by }
    }

    pub fn stands(&self) -> bool {
        self.paused || self.waiting
    }

    /// Где комната сейчас. `now` — часы сервера.
    pub fn position_at(&self, now: f64) -> f64 {
        if self.stands() { self.position } else { self.position + (now - self.at).max(0.0) * self.speed }
    }
}

/// Имя в пути зашифровано.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub id: u32,
    pub name: String,
}

/// Строка в списке лобби. `M` — как у `Playback`. Название и имена в пути зашифрованы.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lobby<M = String> {
    pub code: String,
    pub title: String,
    pub people: Vec<String>,
    pub media: Option<M>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FromMember {
    /// Ответ на `Hello`: показать, какие есть лобби. После списка сервер прощается.
    Look {
        protocol: u32,
        proof: Vec<u8>,
    },
    /// Ответ на `Hello`: войти. Без `room` создаётся новое лобби с названием `title`.
    Join {
        protocol: u32,
        name: String,
        room: Option<String>,
        title: String,
        /// Случайная метка программы: по ней хост остаётся хостом, если связь пропала и вернулась.
        #[serde(default)]
        who: String,
        /// Доказательство, что у участника есть пропуск.
        proof: Vec<u8>,
    },
    Open {
        turn: u64,
        media: String,
        position: f64,
    },
    Control {
        turn: u64,
        position: f64,
        paused: bool,
        speed: f64,
    },
    Seek {
        turn: u64,
        position: f64,
    },
    /// Серия открылась или перемотка закончилась.
    Ready {
        turn: u64,
    },
    /// Плеер закрыт: при перемотке меня не ждите.
    Away,
    Say {
        text: String,
    },
    Ping {
        sent: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FromServer {
    /// Первое сообщение.
    Hello {
        protocol: u32,
        question: Question,
    },
    /// По одному на каждое лобби, а в конце — `Listed`.
    Lobby(Lobby),
    Listed,
    Joined {
        room: String,
        title: String,
        you: u32,
    },
    Members {
        /// Создатель лобби, а если он ушёл — тот, кто здесь дольше всех.
        #[serde(default)]
        host: Option<u32>,
        members: Vec<Member>,
    },
    Playback(Playback),
    Chat {
        from: u32,
        text: String,
    },
    Pong {
        sent: f64,
        now: f64,
    },
    Refused {
        reason: Refusal,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    Key,
    NoRoom,
    RoomFull,
    ServerFull,
    /// Версии программы и сервера не подходят друг другу.
    Protocol,
    TooFast,
    #[serde(other)]
    Other,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Key => "сервер не принял пропуск: попросите у его владельца новый файл .animebox",
            Self::NoRoom => "этого лобби уже нет",
            Self::RoomFull => "в лобби больше нет мест",
            Self::ServerFull => "сервер заполнен, попробуйте позже",
            Self::Protocol => "у сервера другая версия, обновите AnimeBox или сервер",
            Self::TooFast => "слишком много команд подряд",
            Self::Other => "сервер отказал",
        })
    }
}

/// Имя или сообщение без управляющих знаков. Длинное обрезаем.
pub fn clean(text: &str, limit: usize) -> String {
    let kept = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control());
    kept.collect::<String>().trim().chars().take(limit).collect()
}

/// Код без дефисов и в верхнем регистре: так его можно набирать как угодно.
pub fn clean_code(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_moves_only_while_playing() {
        let mut playback =
            Playback::<Media> { position: 100.0, at: 10.0, paused: false, speed: 1.5, ..Playback::default() };
        assert_eq!(playback.position_at(20.0), 115.0);
        assert_eq!(playback.position_at(9.0), 100.0, "часы чуть разошлись");
        playback.waiting = true;
        assert_eq!(playback.position_at(20.0), 100.0);
    }

    #[test]
    fn foreign_text_is_cleaned() {
        assert_eq!(clean("  Вася\n\u{7}Пупкин ", 24), "Вася Пупкин");
        assert_eq!(clean(&"я".repeat(99), MAX_NAME).chars().count(), MAX_NAME);
        assert_eq!(clean_code(" abcd-2345 "), "ABCD2345");
        let media =
            Media { id: "animego:/anime/a-1".into(), number: 1.0, voice: String::new(), title: "А".into() };
        assert!(media.is_sane());
        assert!(!Media { number: f64::NAN, ..media.clone() }.is_sane());
        assert!(!Media { id: "x".repeat(500), ..media }.is_sane());
    }

    #[test]
    fn new_refusals_do_not_break_old_programs() {
        let message: FromServer = serde_json::from_str(r#"{"kind":"refused","reason":"banned"}"#).unwrap();
        assert_eq!(message, FromServer::Refused { reason: Refusal::Other });
    }
}
