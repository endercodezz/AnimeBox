//! Сверка библиотеки с диском.
//!
//! Рядом с сериями лежит `animebox.json`: по нему серии находятся после переезда на другой диск или компьютер.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Core, Event, Result, files, import, store::StoredFile};

pub(crate) const EXTENSIONS: [&str; 6] = ["mkv", "mp4", "webm", "m4v", "mov", "ts"];

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Rescanned {
    /// Найденные серии, которых не было в библиотеке.
    pub added: usize,
    /// Записи о сериях, файлы которых удалили.
    pub removed: usize,
    /// Папки с сериями, про которые неизвестно, что это за тайтл.
    pub unknown: Vec<String>,
}

/// Содержимое `animebox.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Note {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub year: Option<u16>,
    pub description: String,
    pub episodes: Vec<NoteEpisode>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct NoteEpisode {
    /// В 2.0 поля называются иначе.
    #[serde(alias = "episode")]
    pub number: f64,
    #[serde(alias = "voiceover")]
    pub voice: Option<String>,
    pub quality: Option<u32>,
    pub file: String,
}

impl Core {
    pub fn rescan(&self) -> Result<Rescanned> {
        let library = self.settings()?.library;
        let mut report = Rescanned::default();
        let mut known = HashSet::new();
        let mut titles = HashSet::new();
        for StoredFile { id, number, path } in self.0.store.files()? {
            if path.is_file() {
                known.insert(path);
                titles.insert(id);
            } else if really_gone(&path, &library) {
                self.0.store.remove_file(&id, number)?;
                report.removed += 1;
            }
        }
        for folder in title_folders(&library) {
            let found: Vec<_> =
                episodes_in(&folder).into_iter().filter(|(_, path)| !known.contains(path)).collect();
            if found.is_empty() {
                continue;
            }
            let Some(note) = read_note(&folder) else {
                report.unknown.push(folder.strip_prefix(&library).unwrap_or(&folder).display().to_string());
                continue;
            };
            for (number, path) in found {
                let size = fs::metadata(&path)?.len();
                if self.0.store.add_found(&note, number, &path, size)? {
                    report.added += 1;
                    titles.insert(note.id.clone());
                }
            }
        }
        // Серии, скачанные до появления заметок, тоже должны пережить переезд.
        for id in titles {
            self.write_note(&id);
        }
        self.emit(Event::LibraryChanged);
        Ok(report)
    }

    /// Без заметки серия всё равно готова, поэтому ошибка только в журнал.
    pub(crate) fn write_note(&self, id: &str) {
        let write = || -> Result<()> {
            for (folder, note) in self.0.store.notes(id)? {
                if folder.is_dir() {
                    let text = serde_json::to_vec_pretty(&note).map_err(io::Error::other)?;
                    fs::write(folder.join(files::NOTE), text)?;
                }
            }
            Ok(())
        };
        if let Err(error) = write() {
            tracing::warn!("{}: {error}", files::NOTE);
        }
    }
}

/// Файл удалили, а не отключили диск: папка, в которой он лежал, на месте.
/// Пустая библиотека бывает на месте отключённого диска, поэтому о пропаже не говорит.
fn really_gone(path: &Path, library: &Path) -> bool {
    path.parent().is_some_and(Path::is_dir) || (path.starts_with(library) && !subfolders(library).is_empty())
}

/// Папки тайтлов, а внутри них — `Season 1` из 2.0. Первый сезон раньше второго.
fn title_folders(library: &Path) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for title in subfolders(library) {
        let seasons = subfolders(&title).into_iter().filter(|folder| files::is_season(folder));
        folders.extend(std::iter::once(title.clone()).chain(seasons));
    }
    folders
}

fn subfolders(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut folders: Vec<_> = entries.map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    folders.sort();
    folders
}

fn episodes_in(folder: &Path) -> Vec<(f64, PathBuf)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut episodes: Vec<_> = entries
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter_map(|path| Some((episode_number(path.file_name()?.to_str()?)?, path)))
        .collect();
    episodes.sort_by(|a, b| a.1.cmp(&b.1));
    episodes
}

/// `Episode 07.mkv`, `Episode 12.5.mkv`, `Episode 03 (2).mp4`, `Episode 04.steamdeck.mkv`.
/// Недокачанные `Episode 07.part.mkv` не подходят.
fn episode_number(name: &str) -> Option<f64> {
    let (stem, extension) = name.strip_prefix("Episode ")?.rsplit_once('.')?;
    if !EXTENSIONS.iter().any(|known| known.eq_ignore_ascii_case(extension)) {
        return None;
    }
    let stem = stem.split_once(" (").map_or(stem, |(number, _)| number);
    let stem = stem.strip_suffix(".steamdeck").unwrap_or(stem);
    stem.parse().ok().filter(|number: &f64| number.is_finite() && *number >= 0.0)
}

fn read_note(folder: &Path) -> Option<Note> {
    let read = |path: PathBuf| serde_json::from_slice::<Note>(&fs::read(path).ok()?).ok();
    let note = read(folder.join(files::NOTE)).or_else(|| {
        // В 2.0 описание лежало в папке тайтла, а серии — в `Season 1`.
        let title = if files::is_season(folder) { folder.parent()? } else { folder };
        let mut note = read(title.join("metadata.json"))?;
        note.id = import::new_id(&note.id);
        Some(note)
    })?;
    (crate::parse_id(&note.id).is_ok() && !note.title.is_empty()).then_some(note)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Paths, store::NewFile};

    fn open(root: &Path, data: &str) -> Core {
        let paths = Paths { data: root.join(data), library: root.join("library"), ffmpeg: "ffmpeg".into() };
        Core::open(paths).unwrap()
    }

    fn put(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "видео").unwrap();
    }

    #[test]
    fn numbers() {
        for (name, number) in [
            ("Episode 07.mkv", Some(7.0)),
            ("Episode 12.5.mkv", Some(12.5)),
            ("Episode 03 (2).mp4", Some(3.0)),
            ("Episode 04.steamdeck.MKV", Some(4.0)),
            ("Episode 04.steamdeck (2).mkv", Some(4.0)),
            ("Episode 07.part.mkv", None),
            ("Episode 07.part.steamdeck.mkv", None),
            ("Episode 07.etag", None),
            ("Фильм.mkv", None),
        ] {
            assert_eq!(episode_number(name), number, "{name}");
        }
    }

    #[tokio::test]
    async fn library_survives_a_move() {
        let root = tempfile::tempdir().unwrap();
        let first = open(root.path(), "first");
        let path = root.path().join("library/Кэйон/Episode 01.mkv");
        put(&path);
        let title = anicli::Title { title: "Кэйон".into(), year: Some(2009), ..Default::default() };
        first.0.store.save_title("animego:/anime/1", &title).unwrap();
        let file = NewFile {
            id: "animego:/anime/1",
            number: 1.0,
            voice: "AniDUB",
            quality: 720,
            path: &path,
            size: 10,
        };
        first.0.store.save_file(&file).unwrap();
        // Заметки ещё нет: её пишет сверка.
        assert_eq!(first.rescan().unwrap(), Rescanned::default());

        let second = open(root.path(), "second");
        put(&root.path().join("library/Кэйон/Episode 02.mkv"));
        assert_eq!(second.rescan().unwrap().added, 2);
        let library = second.library().unwrap();
        assert_eq!((library[0].title.as_str(), library[0].year), ("Кэйон", Some(2009)));
        assert_eq!((library[0].episodes[0].voice.as_str(), library[0].episodes[0].quality), ("AniDUB", 720));
        assert_eq!(library[0].episodes[1].number, 2.0);
        assert_eq!(second.rescan().unwrap(), Rescanned::default());
    }

    #[tokio::test]
    async fn moved_library_is_found_in_the_new_place() {
        let root = tempfile::tempdir().unwrap();
        let core = open(root.path(), "data");
        let path = root.path().join("library/Кэйон/Episode 01.mkv");
        put(&path);
        let id = "animego:/anime/1";
        let title = anicli::Title { title: "Кэйон".into(), ..Default::default() };
        core.0.store.save_title(id, &title).unwrap();
        let file = NewFile { id, number: 1.0, voice: "AniDUB", quality: 720, path: &path, size: 10 };
        core.0.store.save_file(&file).unwrap();
        core.write_note(id);

        let moved = root.path().join("другой диск");
        fs::rename(root.path().join("library"), &moved).unwrap();
        core.save_settings(crate::Settings { library: moved.clone(), ..core.settings().unwrap() }).unwrap();
        assert_eq!(core.rescan().unwrap().added, 1);
        let episode = &core.library().unwrap()[0].episodes[0];
        assert!(episode.available && episode.voice == "AniDUB");
        assert_eq!(core.0.store.file(id, 1.0).unwrap(), Some(moved.join("Кэйон/Episode 01.mkv")));
    }

    #[tokio::test]
    async fn second_version_and_unknown_folders() {
        let root = tempfile::tempdir().unwrap();
        let core = open(root.path(), "data");
        let library = root.path().join("library");
        put(&library.join("Show/Season 1/Episode 01.steamdeck.mkv"));
        put(&library.join("Show/Season 2/Episode 01.mkv"));
        put(&library.join("Чужое/Episode 01.mkv"));
        put(&library.join("Фильмы/Кино.mkv"));
        let note = r#"{"id": "anilibria:id%3A9", "title": "Show", "episodes": [
            {"season": 1, "episode": 1, "voiceover": "AniLibria", "file": "Season 1/Episode 01.steamdeck.mkv", "quality": 1080}]}"#;
        fs::write(library.join("Show/metadata.json"), note).unwrap();
        let report = core.rescan().unwrap();
        assert_eq!((report.added, report.unknown), (1, vec!["Чужое".to_owned()]));
        let title = &core.library().unwrap()[0];
        assert_eq!((title.id.as_str(), title.episodes[0].voice.as_str()), ("aniliberty:9", "AniLibria"));
    }

    #[tokio::test]
    async fn only_deleted_files_are_dropped() {
        let root = tempfile::tempdir().unwrap();
        let core = open(root.path(), "data");
        core.0.store.save_title("animego:/anime/1", &anicli::Title::default()).unwrap();
        fs::create_dir_all(root.path().join("library")).unwrap();
        for (number, path) in
            [(1.0, "library/Удалили/Episode 01.mkv"), (2.0, "отключённый/Тайтл/Episode 02.mkv")]
        {
            let path = root.path().join(path);
            let file =
                NewFile { id: "animego:/anime/1", number, voice: "", quality: 0, path: &path, size: 1 };
            core.0.store.save_file(&file).unwrap();
        }
        assert_eq!(core.rescan().unwrap().removed, 0);
        fs::create_dir_all(root.path().join("library/Другой")).unwrap();
        assert_eq!(core.rescan().unwrap().removed, 1);
        assert_eq!(core.library().unwrap()[0].episodes[0].number, 2.0);
    }
}
