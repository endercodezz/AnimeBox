pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("сайт не отвечает")]
    Timeout,
    #[error("нет связи с сайтом")]
    Network(#[source] reqwest::Error),
    #[error("сайт отказал в доступе ({0})")]
    Blocked(u16),
    #[error("сайт ответил ошибкой {0}")]
    Http(u16),
    #[error("не найдено")]
    NotFound,
    #[error("сайт изменился: не удалось разобрать «{0}»")]
    Parse(&'static str),
    #[error("плеер {0} не поддерживается")]
    Unsupported(String),
    #[error("{0}")]
    Site(String),
    #[error("неверный адрес прокси")]
    Proxy,
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        // Адрес может содержать подпись ссылки, в журнал он попасть не должен.
        let error = error.without_url();
        if error.is_timeout() {
            Self::Timeout
        } else if error.is_decode() {
            Self::Parse("ответ")
        } else {
            Self::Network(error)
        }
    }
}
