//! Файлы библиотеки: `<библиотека>/<тайтл>/Episode 01.mkv`.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Описание тайтла рядом с сериями: см. `library`.
pub const NOTE: &str = "animebox.json";
const POSTERS: [&str; 4] = ["poster.jpg", "poster.png", "poster.webp", "poster.avif"];

/// Имя, допустимое и в Windows, и в Linux.
pub fn safe_name(name: &str) -> String {
    let name: String =
        name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    // Длина ограничена в байтах, а кириллица занимает по два.
    let mut end = name.len().min(120);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let name = name[..end].trim_matches([' ', '.']);
    let stem = name.split('.').next().unwrap_or_default().to_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    match name {
        "" => "Без названия".to_owned(),
        name if reserved => format!("_{name}"),
        name => name.to_owned(),
    }
}

/// 7 → «Episode 07», 12.5 → «Episode 12.5».
pub fn episode_name(number: f64) -> String {
    if number.fract() == 0.0 { format!("Episode {number:02}") } else { format!("Episode {number}") }
}

/// Имя серии, сжатой для Steam Deck. Так же её называла 2.0.
pub fn compressed_name(number: f64) -> String {
    format!("{}.steamdeck", episode_name(number))
}

pub fn part(folder: &Path, number: f64, extension: &str) -> PathBuf {
    folder.join(format!("{}.part.{extension}", episode_name(number)))
}

/// Свободное имя: чужой файл с таким же названием не трогаем.
pub fn free_path(folder: &Path, name: &str, extension: &str, ours: Option<&Path>) -> PathBuf {
    let first = folder.join(format!("{name}.{extension}"));
    std::iter::once(first)
        .chain((2..).map(|index| folder.join(format!("{name} ({index}).{extension}"))))
        .find(|path| ours == Some(path) || !path.exists())
        .expect("последовательность бесконечна")
}

pub fn is_season(folder: &Path) -> bool {
    folder.file_name().is_some_and(|name| name.to_string_lossy().starts_with("Season "))
}

/// В 2.0 серии лежат в `<тайтл>/Season 1`, а постер — уровнем выше.
pub fn poster(folder: &Path) -> Option<PathBuf> {
    let folders = [Some(folder), folder.parent().filter(|_| is_season(folder))];
    folders
        .into_iter()
        .flatten()
        .flat_map(|folder| POSTERS.map(|name| folder.join(name)))
        .find(|path| path.is_file())
}

/// Формат узнаём по содержимому: сайты отдают WebP под видом JPEG.
pub fn save_poster(folder: &Path, data: &[u8]) -> io::Result<()> {
    let name = match data {
        [0xff, 0xd8, 0xff, ..] => "poster.jpg",
        [0x89, b'P', b'N', b'G', ..] => "poster.png",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "poster.webp",
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', ..] => "poster.avif",
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "это не картинка")),
    };
    fs::write(folder.join(name), data)
}

pub fn delete_episode(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    if let Some(folder) = path.parent() {
        remove_folder_without_episodes(folder);
    }
    Ok(())
}

/// Убирает папку, если в ней остались только наши постер и описание.
fn remove_folder_without_episodes(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let ours = || POSTERS.into_iter().chain([NOTE]);
    if entries.flatten().all(|entry| ours().any(|name| entry.file_name() == name)) {
        for name in ours() {
            let _ = fs::remove_file(folder.join(name));
        }
        let _ = fs::remove_dir(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(safe_name("Код Гиас: Восставший/Лелуш?"), "Код Гиас Восставший Лелуш");
        assert_eq!(safe_name("..."), "Без названия");
        assert_eq!(safe_name("con"), "_con");
        assert!(safe_name(&"я".repeat(300)).len() <= 120);
        assert_eq!(episode_name(7.0), "Episode 07");
        assert_eq!(episode_name(12.5), "Episode 12.5");
        assert_eq!(episode_name(370.0), "Episode 370");
    }

    #[test]
    fn foreign_files_survive() {
        let folder = tempfile::tempdir().unwrap();
        let first = folder.path().join("Episode 01.mkv");
        fs::write(&first, "чужое").unwrap();
        assert_eq!(
            free_path(folder.path(), "Episode 01", "mkv", None),
            folder.path().join("Episode 01 (2).mkv")
        );
        assert_eq!(free_path(folder.path(), "Episode 01", "mkv", Some(&first)), first);
    }

    #[test]
    fn folder_goes_away_only_when_nothing_else_is_there() {
        let library = tempfile::tempdir().unwrap();
        let folder = library.path().join("Тайтл");
        fs::create_dir(&folder).unwrap();
        for name in ["Episode 01.mkv", "poster.jpg", NOTE, "заметки.txt"] {
            fs::write(folder.join(name), "x").unwrap();
        }
        delete_episode(&folder.join("Episode 01.mkv")).unwrap();
        assert!(folder.join("заметки.txt").exists() && folder.join("poster.jpg").exists());
        fs::remove_file(folder.join("заметки.txt")).unwrap();
        delete_episode(&folder.join("Episode 01.mkv")).unwrap();
        assert!(!folder.exists());
    }
}
