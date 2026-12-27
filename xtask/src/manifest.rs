//! `latest.json`: по нему программа узнаёт о новой версии. Подписи пакетов лежат внутри.

use std::{fs, path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
use minisign_verify::{PublicKey, Signature};
use serde_json::{Value, json};

use crate::{root, version};

/// Имена слева ищет `apps/desktop/src/update.rs`.
const PACKAGES: [(&str, &str); 4] = [
    ("windows-x86_64-nsis", "Windows-x64-setup.exe"),
    ("windows-x86_64-portable", "Windows-x64.zip"),
    ("linux-x86_64-appimage", "Linux-x64.AppImage"),
    ("darwin-aarch64-app", "macOS-arm64.app.tar.gz"),
];
const RELEASES: &str = "https://github.com/endercodezz/AnimeBox/releases/download";

/// Ключ берётся из `TAURI_SIGNING_PRIVATE_KEY`.
pub fn run(folder: &Path) -> Result<()> {
    let version = version()?;
    let key = public_key()?;
    let mut platforms = serde_json::Map::new();
    for (target, kind) in PACKAGES {
        let name = format!("AnimeBox-{version}-{kind}");
        let package = fs::canonicalize(folder.join(&name)).with_context(|| format!("нет пакета {name}"))?;
        let signature = sign(&package, version)?;
        check(&key, &fs::read(&package)?, &signature).with_context(|| name.clone())?;
        let url = format!("{RELEASES}/v{version}/{name}");
        platforms.insert(target.to_owned(), json!({ "url": url, "signature": signature }));
    }
    let manifest = json!({ "version": version, "platforms": platforms });
    fs::write(folder.join("latest.json"), serde_json::to_string_pretty(&manifest)?)?;
    println!("latest.json: {version}");
    Ok(())
}

fn sign(package: &Path, version: &str) -> Result<String> {
    let cli = root().join("frontend/node_modules/@tauri-apps/cli/tauri.js");
    ensure!(cli.is_file(), "нет Tauri CLI: выполните `npm ci` в папке frontend");
    // Версия под подписью: старый пакет не выдать за новый.
    let output = Command::new("node")
        .arg(cli)
        .args(["signer", "sign", "--app-version", version])
        .arg(package)
        .output()
        .context("не запустился node")?;
    ensure!(output.status.success(), "пакет не подписан: {}", String::from_utf8_lossy(&output.stderr));
    let mut file = package.as_os_str().to_owned();
    file.push(".sig");
    let signature = fs::read_to_string(&file)?;
    fs::remove_file(file)?;
    Ok(signature.trim().to_owned())
}

fn public_key() -> Result<PublicKey> {
    let config: Value =
        serde_json::from_str(&fs::read_to_string(root().join("apps/desktop/tauri.conf.json"))?)?;
    let key = config["plugins"]["updater"]["pubkey"].as_str().context("в tauri.conf.json нет ключа")?;
    Ok(PublicKey::decode(&decoded(key)?)?)
}

/// Подписали не тем ключом — и ни одна установленная программа больше не обновится.
fn check(key: &PublicKey, package: &[u8], signature: &str) -> Result<()> {
    let signature = Signature::decode(&decoded(signature)?)?;
    key.verify(package, &signature, false).context("ключ подписи не тот, что в tauri.conf.json")
}

fn decoded(text: &str) -> Result<String> {
    Ok(String::from_utf8(BASE64_STANDARD.decode(text)?)?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn public_key_is_readable() {
        super::public_key().unwrap();
    }
}
