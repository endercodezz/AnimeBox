//! Проверка пакета перед публикацией: всё нужное внутри, ничего лишнего.

use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};

use crate::VERSION;

/// Меньше пакет с ffmpeg и libmpv быть не может.
const SMALLEST: u64 = 30_000_000;
const LICENSES: [&str; 4] = ["LICENSE.txt", "LICENSE-ffmpeg.txt", "LICENSE-libmpv.txt", "THIRD_PARTY.md"];

pub fn run(packages: &[impl AsRef<Path>]) -> Result<()> {
    for package in packages {
        let package = package.as_ref();
        check(package).with_context(|| package.display().to_string())?;
        println!("{}: в порядке", package.display());
    }
    Ok(())
}

fn check(package: &Path) -> Result<()> {
    let name = package.file_name().unwrap_or_default().to_string_lossy();
    let kind = name.strip_prefix(&format!("AnimeBox-{VERSION}-")).context("в имени другая версия")?;
    ensure!(fs::metadata(package)?.len() > SMALLEST, "пакет слишком маленький");
    let problems = match kind {
        // Их проверяем запуском: см. release.yml.
        "Windows-x64-setup.exe" | "macOS-arm64.dmg" => Vec::new(),
        "Windows-x64.zip" => {
            let archive = zip::ZipArchive::new(fs::File::open(package)?)?;
            let folder = format!("AnimeBox-{VERSION}-Windows-x64/");
            let names = archive.file_names().collect::<Result<Vec<_>, _>>()?;
            let inside: Vec<_> = names.iter().filter_map(|name| name.strip_prefix(&folder)).collect();
            ensure!(inside.len() == names.len(), "файлы лежат вне общей папки");
            problems(&inside, &["AnimeBox.exe", "ffmpeg.exe", "libmpv-2.dll"])
        }
        "Linux-x64.AppImage" => {
            let names = unpacked(package)?;
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            problems(&names, &["animebox", "ffmpeg", "libmpv.so.2"])
        }
        "macOS-arm64.app.tar.gz" => {
            let output =
                Command::new("tar").arg("-tzf").arg(package).output().context("не запустился tar")?;
            ensure!(output.status.success(), "tar: {}", String::from_utf8_lossy(&output.stderr));
            let names = String::from_utf8(output.stdout)?;
            let names: Vec<_> = names.lines().collect();
            ensure!(
                names.iter().all(|name| name.starts_with("AnimeBox.app/")),
                "файлы лежат вне AnimeBox.app"
            );
            problems(&names, &["animebox", "ffmpeg", "libmpv.dylib"])
        }
        _ => anyhow::bail!("неизвестный пакет"),
    };
    ensure!(problems.is_empty(), "{}", problems.join("; "));
    Ok(())
}

fn problems(files: &[&str], programs: &[&str]) -> Vec<String> {
    let has = |wanted: &str| files.iter().any(|file| file.rsplit('/').next() == Some(wanted));
    let missing =
        programs.iter().chain(&LICENSES).filter(|name| !has(name)).map(|name| format!("нет {name}"));
    let personal = files.iter().filter(|file| {
        let file = file.to_lowercase();
        file.ends_with(".env")
            || [".db", ".db-wal", ".log", ".mkv", ".mp4"].iter().any(|end| file.ends_with(end))
    });
    missing.chain(personal.map(|file| format!("лишний файл {file}"))).collect()
}

/// AppImage распаковывает сам себя, поэтому проверить его можно только в Linux.
fn unpacked(package: &Path) -> Result<Vec<String>> {
    let package = fs::canonicalize(package)?;
    let folder = package.with_extension("unpacked");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder)?;
    let _ = Command::new("chmod").arg("+x").arg(&package).status();
    let status = Command::new(&package)
        .arg("--appimage-extract")
        .current_dir(&folder)
        .stdout(Stdio::null())
        .status()
        .context("AppImage не распаковался")?;
    ensure!(status.success(), "AppImage не распаковался: {status}");
    let mut files = Vec::new();
    list(&folder, &mut files)?;
    fs::remove_dir_all(&folder)?;
    Ok(files)
}

fn list(folder: &Path, files: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            list(&entry.path(), files)?;
        } else {
            files.push(entry.path().to_string_lossy().into_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_personal_files() {
        let mut files = vec!["usr/bin/animebox", "usr/bin/ffmpeg"];
        files.extend(LICENSES);
        assert!(problems(&files, &["animebox", "ffmpeg"]).is_empty());
        files.push("data/animebox.db");
        assert_eq!(problems(&files, &["libmpv.so.2"]), ["нет libmpv.so.2", "лишний файл data/animebox.db"]);
    }
}
