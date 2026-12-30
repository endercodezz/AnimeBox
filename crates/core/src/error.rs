pub type Result<T> = std::result::Result<T, Error>;

/// Текст ошибки видит пользователь.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Site(#[from] anicli::Error),
    #[error("неизвестный тайтл")]
    UnknownTitle,
    #[error("такой серии нет")]
    NoEpisode,
    #[error("эта серия не скачана, а рядом можно включить только скачанные")]
    NotSaved,
    #[error("озвучки «{0}» у этой серии нет")]
    NoVoice(String),
    #[error("ни один плеер не отдал видео: {0}")]
    NoStream(String),
    #[error("не хватает места на диске")]
    NoSpace,
    #[error("ffmpeg не найден")]
    NoFfmpeg,
    #[error("загрузка не удалась: {0}")]
    Download(String),
    #[error("компьютер хозяина не отвечает")]
    NoLender,
    #[error("ошибка базы данных: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("ошибка файла: {0}")]
    File(#[from] std::io::Error),
    #[error("{0}")]
    Settings(&'static str),
    #[error("{0}")]
    Import(&'static str),
    #[error(
        "в папке данных лежит база AnimeBox 2.0 или старше: уберите её в другое место и перенесите данные через настройки"
    )]
    OldDatabase,
    #[error("остановлено")]
    Stopped,
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Site(error.into())
    }
}
