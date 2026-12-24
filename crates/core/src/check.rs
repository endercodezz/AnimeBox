//! Проверка источников и сведения для сообщения об ошибке.

use std::{fmt::Write, path::Path, time::Duration};

use anicli::Source;
use serde::Serialize;
use tokio::time::timeout;

use crate::{Core, Error, Result, ffmpeg, title_id};

/// Журнал последнего запуска в папке данных.
pub const LOG_FILE: &str = "animebox.log";

const CHECK_TIMEOUT: Duration = Duration::from_secs(90);
const LOG_LINES: usize = 40;

#[derive(Clone, Debug, Serialize)]
pub struct SourceInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub enabled: bool,
}

/// Чем закончилась проверка.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Checked {
    /// Видео открывается.
    Works {
        quality: u32,
        host: String,
    },
    /// Поиск ответил, но проверочного тайтла на сайте нет: дальше проверять нечего.
    SearchOnly,
    Broken {
        stage: &'static str,
        error: String,
    },
}

impl Core {
    pub fn sources(&self) -> Result<Vec<SourceInfo>> {
        let disabled = self.settings()?.disabled;
        let info = |source: Source| SourceInfo {
            id: source.id(),
            label: source.label(),
            enabled: !disabled.iter().any(|id| id == source.id()),
        };
        Ok(Source::ALL.into_iter().map(info).collect())
    }

    /// Проходит весь путь от поиска до первых байтов видео.
    pub async fn check_source(&self, id: &str) -> Result<Checked> {
        let source = Source::from_id(id).ok_or(Error::UnknownTitle)?;
        let mut stage = "поиск";
        let answer = timeout(CHECK_TIMEOUT, self.walk(source, &mut stage)).await;
        Ok(match answer.unwrap_or(Err(anicli::Error::Timeout.into())) {
            Ok(checked) => checked,
            Err(error) => {
                tracing::warn!("проверка {}, {stage}: {error}", source.label());
                Checked::Broken { stage, error: error.to_string() }
            }
        })
    }

    async fn walk(&self, source: Source, stage: &mut &'static str) -> Result<Checked> {
        let hits = self.client().search(source, query(source)).await?;
        let Some(hit) = hits.first() else {
            return Ok(Checked::SearchOnly);
        };
        *stage = "список серий";
        let id = title_id(source, &hit.key);
        let title = self.load_title(&id).await?;
        let number = title.episodes.first().ok_or(Error::NoEpisode)?.number;
        *stage = "озвучки";
        self.voices(&id, number).await?;
        *stage = "видео";
        let stream = self.resolve(&id, number, None, self.settings()?.quality).await?;
        let mut request = self.client().http().get(&stream.video.url).header("Range", "bytes=0-1023");
        for (name, value) in &stream.video.headers {
            request = request.header(name, value);
        }
        let mut response = request.send().await?.error_for_status()?;
        if response.chunk().await?.is_none_or(|bytes| bytes.is_empty()) {
            return Err(Error::Download("сервер прислал пустой файл".into()));
        }
        Ok(Checked::Works { quality: stream.video.quality, host: stream.player.host })
    }

    pub async fn ffmpeg_version(&self) -> Result<String> {
        ffmpeg::version(&self.0.paths.ffmpeg).await
    }

    /// Текст, который можно приложить к сообщению об ошибке. Имени пользователя и прокси в нём нет.
    pub async fn diagnostics(&self) -> Result<String> {
        let settings = self.settings()?;
        let paths = &self.0.paths;
        let ffmpeg = self.ffmpeg_version().await.unwrap_or_else(|error| error.to_string());
        let free = fs4::available_space(&settings.library)
            .map_or("неизвестно".into(), |bytes| format!("{:.1} ГБ", bytes as f64 / 1e9));
        let library = self.0.store.library()?;
        let log = tokio::fs::read_to_string(paths.data.join(LOG_FILE)).await.unwrap_or_default();
        let lines: Vec<_> = log.lines().collect();

        let mut text = String::new();
        // Запись в строку не ошибается.
        let _ = write!(
            text,
            "AnimeBox {}\nСистема: {}\nffmpeg: {ffmpeg}\nДанные: {}\nБиблиотека: {}\nСвободно: {free}\n\
             Тайтлов на диске: {}, серий: {}\nПрокси: {}\nВыключенные источники: {}\n\nЖурнал:\n{}\n",
            env!("CARGO_PKG_VERSION"),
            system(),
            paths.data.display(),
            settings.library.display(),
            library.len(),
            library.iter().map(|title| title.episodes.len()).sum::<usize>(),
            if settings.proxy.is_some() { "есть" } else { "нет" },
            if settings.disabled.is_empty() { "нет".into() } else { settings.disabled.join(", ") },
            lines[lines.len().saturating_sub(LOG_LINES)..].join("\n"),
        );
        Ok(match std::env::home_dir() {
            Some(home) => hide_home(&text, &home),
            None => text,
        })
    }
}

/// Тайтл, который точно есть на сайте.
fn query(source: Source) -> &'static str {
    match source {
        // Поиск идёт по названиям на латинице.
        Source::AniLiberty => "Steins",
        // Своих озвучек у студий немного.
        Source::DreamCast => "жизнь с нуля",
        Source::SameBand => "кагуя",
        _ => "Врата Штейна",
    }
}

fn system() -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = release.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="));
    let session = std::env::var("XDG_SESSION_TYPE").map(|kind| format!(", {kind}")).unwrap_or_default();
    let name = name.map_or(std::env::consts::OS, |name| name.trim_matches('"'));
    format!("{name} ({}){session}", std::env::consts::ARCH)
}

/// В пути к домашней папке обычно стоит имя человека.
fn hide_home(text: &str, home: &Path) -> String {
    let home = home.to_string_lossy();
    if home.len() < 4 { text.to_owned() } else { text.replace(&*home, "~") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_hidden() {
        let home = Path::new("/home/anna");
        assert_eq!(hide_home("Данные: /home/anna/.local/share", home), "Данные: ~/.local/share");
        assert_eq!(hide_home("/a/b", Path::new("/")), "/a/b");
    }

    #[tokio::test]
    async fn proxy_password_is_not_shown() {
        let root = tempfile::tempdir().unwrap();
        let paths = crate::Paths {
            data: root.path().join("data"),
            library: root.path().join("library"),
            ffmpeg: "нет-такого-ffmpeg".into(),
        };
        let core = Core::open(paths).unwrap();
        let proxy = Some("http://user:secret@127.0.0.1:3128".into());
        core.save_settings(crate::Settings { proxy, ..core.settings().unwrap() }).unwrap();
        let text = core.diagnostics().await.unwrap();
        assert!(text.contains("Прокси: есть") && !text.contains("secret"), "{text}");
        assert!(text.contains("ffmpeg: ffmpeg не найден"), "{text}");
        assert!(!core.sources().unwrap().iter().any(|source| source.id == "anilib" && source.enabled));
    }
}
