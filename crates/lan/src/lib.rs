//! Совместный просмотр в одной сети, без интернета. Лобби и серия лежат на компьютере хозяина.
//!
//! Хозяин отвечает на поиск, сам решает, кого впустить, и раздаёт серии открытого аниме. Время, пауза и чат идут
//! через обычный сервер лобби, запущенный внутри программы.
#![forbid(unsafe_code)]

mod find;
mod guest;
mod host;
mod networks;
mod secret;

pub use find::{Found, search};
pub use guest::Guest;
pub use host::{Host, Knock, Shelf};
pub use networks::{Network, networks};

use serde::{Deserialize, Serialize};

/// Порт, на котором хозяин ждёт вопрос «есть ли тут лобби».
pub const PORT: u16 = 7733;
/// Меняется, когда старые программы перестают понимать новые.
const PROTOCOL: u32 = 1;

pub type Result<T> = std::result::Result<T, Error>;

/// Текст ошибки видит пользователь.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("система не дала случайных чисел для шифрования")]
    NoRandom,
    #[error("на этом компьютере уже открыто другое лобби")]
    Busy,
    #[error("компьютер хозяина не отвечает: проверьте, что вы в одной сети")]
    Silent,
    #[error("хозяин не впустил. Попроситься снова можно через полминуты")]
    Denied,
    #[error("хозяин не ответил")]
    Ignored,
    #[error("этой серии у хозяина нет")]
    NoEpisode,
    #[error("у хозяина другая версия, обновите AnimeBox")]
    Protocol,
    #[error("лобби не открылось: {0}")]
    Network(#[from] std::io::Error),
}

/// Аниме, которое сейчас открыто у хозяина: гостю неоткуда больше это взять.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub title: String,
    /// Постер на сайте. Пригодится, когда у гостя появится интернет.
    pub poster: Option<String>,
    pub year: Option<u16>,
    pub description: String,
    pub episodes: Vec<Episode>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    pub number: f64,
    pub voice: String,
    pub quality: u32,
    /// Какой это файл: `mkv` или `mp4`.
    pub extension: String,
    /// Уже сжата для Steam Deck.
    pub compressed: bool,
}
