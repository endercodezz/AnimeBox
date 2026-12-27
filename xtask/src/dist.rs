//! Сборка: установщик и zip для Windows, AppImage для Linux, образ диска для macOS.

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
    let mut config = json!({
        "bundle": { "externalBin": ["../../target/dist/parts/ffmpeg"], "resources": resources }
    });
    if cfg!(target_os = "macos") {
        // Их Tauri кладёт в Contents/Frameworks, подписывает и сообщает программе, где искать.
        config["bundle"]["macOS"] = json!({ "frameworks": libraries()? });
    }
    let config_file = out.join("tauri.json");
    fs::write(&config_file, config.to_string())?;

    let bundle = if cfg!(windows) {
        "nsis"
    } else if cfg!(target_os = "macos") {
        "app"
    } else {
        "appimage"
    };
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
    } else if cfg!(target_os = "macos") {
        let image = out.join(format!("AnimeBox-{version}-macOS-arm64.dmg"));
        disk_image(&image, &release.join("bundle/macos/AnimeBox.app"), &out.join("image"))?;
        // Образ диска для установки, архив — для обновления: другого плагин не понимает.
        let archive = out.join(format!("AnimeBox-{version}-macOS-arm64.app.tar.gz"));
        run_tool(
            Command::new("tar")
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(release.join("bundle/macos"))
                .arg("AnimeBox.app")
                // Иначе в архив попадут служебные файлы `._*`.
                .env("COPYFILE_DISABLE", "1"),
        )?;
        packages.extend([image, archive]);
    } else {
        let image = out.join(format!("AnimeBox-{version}-Linux-x64.AppImage"));
        fs::copy(built(&release.join("bundle/appimage"), version, "AppImage")?, &image)?;
        packages.push(image);
    }
    verify::run(&packages)
}

/// Образ диска собираем сами: Tauri не умеет класть рядом с программой инструкцию и скрипт.
fn disk_image(image: &Path, program: &Path, folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    run_tool(Command::new("ditto").arg(program).arg(folder.join("AnimeBox.app")))?;
    run_tool(Command::new("ln").args(["-s", "/Applications"]).arg(folder.join("Applications")))?;
    for entry in fs::read_dir(root().join("xtask/macos"))? {
        let entry = entry?;
        fs::copy(entry.path(), folder.join(entry.file_name()))?;
    }
    run_tool(
        Command::new("hdiutil")
            .args(["create", "-volname", "AnimeBox", "-format", "UDZO", "-srcfolder"])
            .arg(folder)
            .arg(image),
    )?;
    Ok(fs::remove_dir_all(folder)?)
}

fn run_tool(command: &mut Command) -> Result<()> {
    let status = command.status().with_context(|| format!("не запустилась {command:?}"))?;
    ensure!(status.success(), "{command:?}: {status}");
    Ok(())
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
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        ("bin/ffmpeg", "ffmpeg-aarch64-apple-darwin")
    } else {
        bail!("пакеты собираются только для Windows x64, Linux x64 и macOS на Apple Silicon");
    };
    add(ffmpeg.join(binary), bundled)?;
    if cfg!(target_os = "macos") {
        // В этих сборках текстов лицензий нет, а libmpv собрана с FFmpeg под LGPL-3.0.
        add(root().join("xtask/licenses/GPL-3.0.txt"), "LICENSE-ffmpeg.txt")?;
        add(root().join("xtask/licenses/LGPL-3.0.txt"), "LICENSE-libmpv.txt")?;
    } else {
        add(ffmpeg.join("LICENSE.txt"), "LICENSE-ffmpeg.txt")?;
        add(root().join("xtask/licenses/LGPL-2.1.txt"), "LICENSE-libmpv.txt")?;
    }
    add(root().join("LICENSE"), "LICENSE.txt")?;
    add(root().join("THIRD_PARTY.md"), "THIRD_PARTY.md")?;
    if cfg!(windows) {
        add(libmpv_dir()?.join(LIBMPV), LIBMPV)?;
    }
    Ok(files)
}

fn libmpv_dir() -> Result<PathBuf> {
    let folder = env::var_os("LIBMPV_DIR").context("не задана LIBMPV_DIR: папка со сборкой libmpv")?;
    Ok(fs::canonicalize(folder)?)
}

/// libmpv для macOS и библиотеки, без которых она не загрузится.
fn libraries() -> Result<Vec<PathBuf>> {
    let mut libraries: Vec<_> = fs::read_dir(libmpv_dir()?)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "dylib"))
        .collect();
    libraries.sort();
    ensure!(libraries.iter().any(|path| path.ends_with("libmpv.dylib")), "в LIBMPV_DIR нет libmpv.dylib");
    Ok(libraries)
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
