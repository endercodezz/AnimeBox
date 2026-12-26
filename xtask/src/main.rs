//! Сборка и проверка пакетов: `cargo xtask --help`.
#![forbid(unsafe_code)]

mod dist;
mod manifest;
mod notes;
mod smoke;
mod verify;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Parser;

#[derive(Parser)]
#[command(name = "cargo xtask", about = "Сборка и проверка пакетов AnimeBox")]
enum Args {
    /// Напечатать версию, если она везде одинаковая.
    Version,
    /// Собрать пакеты для этой системы в `target/dist`.
    Dist {
        /// Распакованная сборка ffmpeg: внутри `bin/ffmpeg` и `LICENSE.txt`.
        #[arg(long)]
        ffmpeg: PathBuf,
    },
    /// Проверить имена и содержимое пакетов.
    Verify {
        #[arg(required = true)]
        packages: Vec<PathBuf>,
    },
    /// Запустить собранную программу в пустой папке и дождаться окна и видео.
    Smoke { program: PathBuf },
    /// Подписать пакеты в папке и записать `latest.json` для обновления.
    Manifest { folder: PathBuf },
    /// Описание релиза из CHANGELOG.md.
    ReleaseNotes,
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> Result<()> {
    match Args::parse() {
        Args::Version => println!("{}", version()?),
        Args::Dist { ffmpeg } => dist::run(&ffmpeg)?,
        Args::Verify { packages } => verify::run(&packages)?,
        Args::Smoke { program } => smoke::run(&program)?,
        Args::Manifest { folder } => manifest::run(&folder)?,
        Args::ReleaseNotes => print!("{}", notes::run()?),
    }
    Ok(())
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask лежит в корне репозитория")
}

/// Номер в `Cargo.toml` и `frontend/package.json` должен совпадать.
fn version() -> Result<&'static str> {
    let text = std::fs::read_to_string(root().join("frontend/package.json"))?;
    let package: serde_json::Value = serde_json::from_str(&text).context("frontend/package.json")?;
    match package["version"].as_str() {
        Some(VERSION) => Ok(VERSION),
        other => bail!("версии разошлись: Cargo.toml — {VERSION}, frontend/package.json — {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_match() {
        super::version().unwrap();
    }
}
