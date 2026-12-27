//! Описание релиза: раздел CHANGELOG.md и таблица пакетов.

use std::fs;

use anyhow::{Context, Result};

use crate::{root, version};

pub fn run() -> Result<String> {
    let version = version()?;
    let changelog = fs::read_to_string(root().join("CHANGELOG.md"))?.replace("\r\n", "\n");
    let changes = section(&changelog, version)
        .with_context(|| format!("в CHANGELOG.md нет раздела {version}: добавьте его до тега"))?;
    Ok(format!(
        "{changes}\n\n## Скачать\n\n\
         | Система | Файл |\n|---|---|\n\
         | Windows 10/11 x64 | `AnimeBox-{version}-Windows-x64-setup.exe` |\n\
         | Windows без установки | `AnimeBox-{version}-Windows-x64.zip` |\n\
         | Linux x64 и Steam Deck | `AnimeBox-{version}-Linux-x64.AppImage` |\n\
         | macOS 13.3 и новее, Apple Silicon | `AnimeBox-{version}-macOS-arm64.dmg` |\n\n\
         Проверка файлов: `sha256sum -c SHA256SUMS.txt --ignore-missing`.\n"
    ))
}

fn section<'a>(changelog: &'a str, version: &str) -> Option<&'a str> {
    let start = changelog.find(&format!("\n## [{version}]"))? + 1;
    let body = &changelog[start..];
    let body = &body[body.find('\n')?..];
    Some(body[..body.find("\n## ").unwrap_or(body.len())].trim()).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_requested_version() {
        let text =
            "# История\n\n## [3.0.0] — дата\n\nНовое.\n\n### Окно\n\nТоже.\n\n## [2.0.0] — дата\n\nСтарое.\n";
        assert_eq!(section(text, "3.0.0"), Some("Новое.\n\n### Окно\n\nТоже."));
        assert_eq!(section(text, "2.0.0"), Some("Старое."));
        assert_eq!(section(text, "2.0"), None);
    }
}
