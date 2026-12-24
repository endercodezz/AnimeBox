//! Сборка: установщик и zip для Windows, AppImage для Linux.

use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{root, verify, version};

const LIBMPV: &str = "libmpv-2.dll";

pub fn run(ffmpeg: &Path) -> Result<()> {
    let version = version()?;
    let out = root().join("target/dist");
    let parts = out.join("parts");
    if out.exists() {
        fs::remove_dir_all(&out)?;
    }
    fs::create_dir_all(&parts)?;
    let files = collect(ffmpeg, &parts)?;

    // Настройки сборки отдельно от tauri.conf.json: без этих файлов обычная сборка не должна падать.
    let resources: serde_json::Map<_, _> = files
        .iter()
        .filter(|name| !name.starts_with("ffmpeg"))
        .map(|name| (format!("../../target/dist/parts/{name}"), json!(name)))
        .collect();
    let config = json!({
        "bundle": { "externalBin": ["../../target/dist/parts/ffmpeg"], "resources": resources }
    });
    let config_file = out.join("tauri.json");
    fs::write(&config_file, config.to_string())?;

    let bundle = if cfg!(windows) { "nsis" } else { "appimage" };
    let cli = root().join("frontend/node_modules/@tauri-apps/cli/tauri.js");
    ensure!(cli.is_file(), "нет Tauri CLI: выполните `npm ci` в папке frontend");
    let status = Command::new("node")
        .arg(cli)
        .args(["build", "--bundles", bundle, "--config"])
        .arg(&config_file)
        .current_dir(root().join("apps/desktop"))
        // Старый strip внутри linuxdeploy ломается на библиотеках свежих дистрибутивов.
        .env("NO_STRIP", "true")
        .status()
        .context("не запустился node")?;
    ensure!(status.success(), "tauri build: {status}");

    let release = root().join("target/release");
    let mut packages = Vec::new();
    if cfg!(windows) {
        let setup = out.join(format!("AnimeBox-{version}-Windows-x64-setup.exe"));
        fs::copy(built(&release.join("bundle/nsis"), version, "exe")?, &setup)?;
        let archive = out.join(format!("AnimeBox-{version}-Windows-x64.zip"));
        portable(&archive, &release.join("animebox.exe"), &parts, &files)?;
        packages.extend([setup, archive]);
    } else {
        let image = out.join(format!("AnimeBox-{version}-Linux-x64.AppImage"));
        fs::copy(built(&release.join("bundle/appimage"), version, "AppImage")?, &image)?;
        packages.push(image);
    }
    verify::run(&packages)
}

/// Складывает в одну папку всё, что кладём рядом с программой. Возвращает имена файлов.
fn collect(ffmpeg: &Path, parts: &Path) -> Result<Vec<String>> {
    let mut files = Vec::new();
    let mut add = |from: PathBuf, name: &str| -> Result<()> {
        fs::copy(&from, parts.join(name)).with_context(|| format!("нет файла {}", from.display()))?;
        files.push(name.to_owned());
        Ok(())
    };
    // Tauri ищет вложенные программы по имени с платформой, а в пакет кладёт без неё.
    let (binary, bundled) = if cfg!(windows) {
        ("bin/ffmpeg.exe", "ffmpeg-x86_64-pc-windows-msvc.exe")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        ("bin/ffmpeg", "ffmpeg-x86_64-unknown-linux-gnu")
    } else {
        bail!("пакеты собираются только для Windows и Linux x64");
    };
    add(ffmpeg.join(binary), bundled)?;
    add(ffmpeg.join("LICENSE.txt"), "LICENSE-ffmpeg.txt")?;
    add(root().join("xtask/licenses/LGPL-2.1.txt"), "LICENSE-libmpv.txt")?;
    add(root().join("LICENSE"), "LICENSE.txt")?;
    add(root().join("THIRD_PARTY.md"), "THIRD_PARTY.md")?;
    if cfg!(windows) {
        let folder = env::var_os("LIBMPV_DIR").context("не задана LIBMPV_DIR: папка со сборкой libmpv")?;
        add(Path::new(&folder).join(LIBMPV), LIBMPV)?;
    }
    Ok(files)
}

fn built(folder: &Path, version: &str, extension: &str) -> Result<PathBuf> {
    let entries = fs::read_dir(folder).with_context(|| format!("нет папки {}", folder.display()))?;
    let part = format!("_{version}_");
    entries
        .flatten()
        .map(|entry| entry.path())
        // Рядом могут лежать пакеты прошлых версий.
        .find(|path| {
            path.extension().is_some_and(|found| found == extension) && path.to_string_lossy().contains(&part)
        })
        .with_context(|| format!("в {} нет пакета {version}", folder.display()))
}

/// Программа без установки.
fn portable(archive: &Path, program: &Path, parts: &Path, files: &[String]) -> Result<()> {
    let folder = archive.file_stem().context("имя архива")?.to_string_lossy();
    let mut zip = ZipWriter::new(fs::File::create(archive)?);
    let options = SimpleFileOptions::default().large_file(true);
    let mut add = |from: &Path, name: &str| -> Result<()> {
        zip.start_file(format!("{folder}/{name}"), options)?;
        io::copy(&mut fs::File::open(from).with_context(|| from.display().to_string())?, &mut zip)?;
        Ok(())
    };
    add(program, "AnimeBox.exe")?;
    for name in files {
        add(&parts.join(name), if name.starts_with("ffmpeg") { "ffmpeg.exe" } else { name })?;
    }
    zip.finish()?.flush()?;
    Ok(())
}
