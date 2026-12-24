//! Перенос данных из AnimeBox 1.x и 2.0: история, скачанные серии, настройки.
//!
//! Старая папка только читается. Серии остаются там, где лежат: в базу попадают пути к ним.
//! Перенос можно повторять, более свежие записи 3.0 он не заменяет.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, Transaction, params};
use serde::Serialize;
use serde_json::Value;

use crate::{Core, Error, Event, Result, Settings};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Imported {
    /// Скачанные серии, файлы которых нашлись.
    pub episodes: usize,
    /// Записи истории просмотра.
    pub history: usize,
    /// Серии, файлов которых нет на месте.
    pub missing: usize,
    /// Папка, где лежат серии старой версии.
    pub library: PathBuf,
}

impl Core {
    /// `folder` — папка старого AnimeBox или её `data`.
    pub fn import_old(&self, folder: &Path) -> Result<Imported> {
        let old = OldFolder::find(folder)?;
        let copy = self.0.paths.data.join("import.tmp");
        // Старую базу не открываем: SQLite меняет файлы рядом с ней даже при чтении.
        let _ = fs::remove_dir_all(&copy);
        fs::create_dir_all(&copy)?;
        let result = copy_database(&old.database, &copy)
            .and_then(|database| Ok(Connection::open(database)?))
            .and_then(|database| self.import_from(&database, &old));
        let _ = fs::remove_dir_all(&copy);
        if result.is_ok() {
            self.emit(Event::LibraryChanged);
        }
        result
    }

    fn import_from(&self, database: &Connection, old: &OldFolder) -> Result<Imported> {
        if columns(database, "library_episodes")?.is_empty() || columns(database, "anime_titles")?.is_empty()
        {
            return Err(Error::Import("это база не от AnimeBox 1.x или 2.0"));
        }
        let titles = read_titles(database)?;
        let mut positions = read_history(database)?;
        let mut report = Imported { library: old.library.clone(), ..Imported::default() };
        let mut files = Vec::new();
        for episode in read_episodes(database)? {
            if let Some(position) = episode.position.clone() {
                positions.push(position);
            }
            match old.file(&episode.path) {
                Some(path) => files.push((episode, path)),
                None => report.missing += 1,
            }
        }

        let mut connection = self.0.store.connection();
        let transaction = connection.transaction()?;
        for title in titles.values() {
            save_title(&transaction, title)?;
        }
        for position in &positions {
            save_title(&transaction, &Title::named(&position.id, &position.title))?;
            report.history += transaction.execute(
                "INSERT INTO history (title_id, number, voice, position, duration, updated, watched)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?5 > 0 AND ?4 >= ?5 * 0.9) ON CONFLICT DO UPDATE
                 SET voice = excluded.voice, position = excluded.position, duration = excluded.duration, updated = excluded.updated,
                     watched = MAX(watched, excluded.watched)
                 WHERE excluded.updated > history.updated",
                params![position.id, position.number, position.voice, position.position, position.duration, position.updated],
            )?;
        }
        for (episode, path) in &files {
            save_title(&transaction, &Title::named(&episode.id, &episode.title))?;
            let size = fs::metadata(path)?.len();
            // Серия, скачанная уже в 3.0, важнее.
            report.episodes += transaction.execute(
                "INSERT INTO file VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT DO NOTHING",
                params![
                    episode.id,
                    episode.number,
                    episode.voice,
                    episode.quality,
                    path.to_string_lossy(),
                    size as i64,
                    episode.added
                ],
            )?;
        }
        transaction.commit()?;
        drop(connection);
        self.import_settings(database, old)?;
        Ok(report)
    }

    /// Меняет только то, что в 3.0 ещё не настраивали.
    fn import_settings(&self, database: &Connection, old: &OldFolder) -> Result<()> {
        let mut settings = self.settings()?;
        let default = Settings { library: self.0.paths.library.clone(), ..Settings::default() };
        let mut values = old.env.clone();
        if !columns(database, "app_settings")?.is_empty() {
            let mut query = database.prepare("SELECT key, value FROM app_settings")?;
            let rows = query.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
            for row in rows {
                let (key, value) = row?;
                let value = match serde_json::from_str(&value) {
                    Ok(Value::String(text)) => text,
                    Ok(Value::Null) => String::new(),
                    _ => value,
                };
                values.insert(key, value);
            }
        }
        let number = |key: &str| values.get(key).and_then(|value| value.trim().parse::<u32>().ok());
        if settings.library == default.library && old.library.is_dir() {
            settings.library.clone_from(&old.library);
        }
        if let Some(quality) = number("default_quality").filter(|_| settings.quality == default.quality) {
            settings.quality = quality;
        }
        if let Some(parallel) =
            number("max_concurrent_downloads").filter(|_| settings.parallel == default.parallel)
        {
            settings.parallel = parallel as usize;
        }
        if values.get("steam_deck_optimize").is_some_and(|value| value == "true") {
            settings.compress = true;
        }
        if let Some(height) =
            number("steam_deck_height").filter(|_| settings.compress_height == default.compress_height)
        {
            settings.compress_height = height;
        }
        if let Some(crf) = number("steam_deck_crf").filter(|_| settings.compress_crf == default.compress_crf)
        {
            settings.compress_crf = crf;
        }
        if settings.proxy.is_none() {
            settings.proxy = values.get("http_proxy").cloned();
        }
        if values.get("autoplay_next").is_some_and(|value| value == "false") {
            settings.autoplay = false;
        }
        if let Err(error) = self.save_settings(settings) {
            // История и серии уже на месте: из-за неверного прокси их терять незачем.
            tracing::warn!("настройки старой версии не подошли: {error}");
        }
        Ok(())
    }
}

/// Где у старой версии что лежит.
struct OldFolder {
    root: PathBuf,
    library: PathBuf,
    database: PathBuf,
    /// Имена строчными буквами: так они совпадают с именами в базе.
    env: HashMap<String, String>,
}

impl OldFolder {
    fn find(folder: &Path) -> Result<Self> {
        let picked_data = folder.join("animebox.db").is_file() && !folder.join("data").is_dir();
        let root = if picked_data { folder.parent().unwrap_or(folder) } else { folder };
        let env = fs::read_to_string(root.join(".env")).map(|text| parse_env(&text)).unwrap_or_default();
        let path = |key: &str, default: &str| rooted(root, env.get(key).map_or(default, String::as_str));
        let from_url = env.get("database_url").and_then(|url| url.split_once(":///")).map(|(_, path)| path);
        let database = [
            from_url.map(|path| rooted(root, path)),
            Some(path("data_path", "data").join("animebox.db")),
            picked_data.then(|| folder.join("animebox.db")),
        ];
        let database = database.into_iter().flatten().find(|path| path.is_file());
        Ok(Self {
            library: path("library_path", "library"),
            database: database.ok_or(Error::Import(
                "в этой папке нет данных AnimeBox: выберите ту, где лежат data и library",
            ))?,
            root: root.to_owned(),
            env,
        })
    }

    /// Путь из базы: от библиотеки, в 1.x — от папки программы, иногда полный.
    fn file(&self, stored: &str) -> Option<PathBuf> {
        [&self.library, &self.root].into_iter().map(|base| rooted(base, stored)).find(|path| path.is_file())
    }
}

fn rooted(root: &Path, path: &str) -> PathBuf {
    let path = path.trim().replace('\\', "/");
    // `join` сам оставляет полный путь как есть. Точки и пустые части убираем.
    root.join(path).components().filter(|part| *part != std::path::Component::CurDir).collect()
}

fn parse_env(text: &str) -> HashMap<String, String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| {
            let value = value.trim();
            let value = match value.chars().next() {
                Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or_default(),
                _ => value.split(" #").next().unwrap_or_default().trim(),
            };
            (key.trim().trim_start_matches("export ").to_lowercase(), value.to_owned())
        })
        .filter(|(_, value)| !value.is_empty())
        .collect()
}

/// Вместе с журналом: в нём могут лежать последние записи.
fn copy_database(from: &Path, folder: &Path) -> Result<PathBuf> {
    let to = folder.join("old.db");
    fs::copy(from, &to)?;
    let journal = PathBuf::from(format!("{}-wal", from.display()));
    if journal.is_file() {
        fs::copy(journal, folder.join("old.db-wal"))?;
    }
    Ok(to)
}

struct Title {
    id: String,
    title: String,
    poster: Option<String>,
    year: Option<i64>,
    description: String,
}

impl Title {
    fn named(id: &str, title: &str) -> Self {
        Self { id: id.into(), title: title.into(), poster: None, year: None, description: String::new() }
    }
}

#[derive(Clone)]
struct Position {
    id: String,
    title: String,
    number: f64,
    voice: String,
    position: f64,
    duration: f64,
    updated: i64,
}

struct Episode {
    id: String,
    title: String,
    number: f64,
    voice: String,
    quality: u32,
    path: String,
    added: i64,
    position: Option<Position>,
}

fn save_title(transaction: &Transaction, title: &Title) -> Result<()> {
    transaction.execute(
        "INSERT INTO title (id, title, poster, year, description) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO NOTHING",
        params![title.id, title.title, title.poster, title.year, title.description],
    )?;
    Ok(())
}

fn read_titles(database: &Connection) -> Result<HashMap<String, Title>> {
    let mut query = database.prepare(
        "SELECT external_id, title, poster, year, description FROM anime_titles ORDER BY updated_at",
    )?;
    let rows = query.query_map([], |row| {
        Ok(Title {
            id: new_id(&row.get::<_, String>(0)?),
            title: row.get(1)?,
            poster: row.get::<_, Option<String>>(2)?.filter(|url| url.starts_with("http")),
            year: row.get(3)?,
            description: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        })
    })?;
    // В 1.x один тайтл бывает записан дважды: остаётся более свежая запись.
    Ok(rows.map(|row| row.map(|title| (title.id.clone(), title))).collect::<rusqlite::Result<_>>()?)
}

fn read_history(database: &Connection) -> Result<Vec<Position>> {
    let names = columns(database, "watch_history")?;
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let voice = column(&names, "voiceover", "''");
    let mut query = database.prepare(&format!(
        "SELECT anime_external_id, anime_title, CAST(episode AS REAL), COALESCE({voice}, ''),
                CAST(progress_seconds AS REAL), CAST(COALESCE(duration_seconds, 0) AS REAL), {}
         FROM watch_history WHERE progress_seconds > 0 ORDER BY season DESC",
        milliseconds("updated_at"),
    ))?;
    let rows = query.query_map([], |row| {
        Ok(Position {
            id: new_id(&row.get::<_, String>(0)?),
            title: row.get(1)?,
            number: row.get(2)?,
            voice: row.get(3)?,
            position: row.get(4)?,
            duration: row.get(5)?,
            updated: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn read_episodes(database: &Connection) -> Result<Vec<Episode>> {
    let quality = column(&columns(database, "library_episodes")?, "quality", "0");
    // Сначала первый сезон и свежие записи: на номер серии в 3.0 приходится один файл.
    let mut query = database.prepare(&format!(
        "SELECT e.anime_external_id, COALESCE(t.title, e.title, 'Без названия'), CAST(e.episode AS REAL),
                COALESCE(e.voiceover, ''), CAST(COALESCE({quality}, 0) AS INTEGER), e.file_path, {},
                CAST(e.progress_seconds AS REAL), CAST(COALESCE(e.duration_seconds, 0) AS REAL), e.completed
         FROM library_episodes e LEFT JOIN anime_titles t ON t.external_id = e.anime_external_id
         ORDER BY e.season, e.downloaded_at DESC",
        milliseconds("e.downloaded_at"),
    ))?;
    let rows = query.query_map([], |row| {
        let (id, title) = (new_id(&row.get::<_, String>(0)?), row.get::<_, String>(1)?);
        let (number, voice, added) = (row.get(2)?, row.get::<_, String>(3)?, row.get(6)?);
        let (mut position, duration): (f64, f64) = (row.get(7)?, row.get(8)?);
        if row.get::<_, bool>(9)? && duration > 0.0 {
            position = duration;
        }
        let position = (position > 0.0).then(|| Position {
            id: id.clone(),
            title: title.clone(),
            number,
            voice: voice.clone(),
            position,
            duration,
            updated: added,
        });
        Ok(Episode { id, title, number, voice, quality: row.get(4)?, path: row.get(5)?, added, position })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn columns(database: &Connection, table: &str) -> Result<Vec<String>> {
    let mut query = database.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let rows = query.query_map([table], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Части колонок в 1.x ещё не было.
fn column<'a>(names: &[String], name: &'a str, missing: &'a str) -> &'a str {
    if names.iter().any(|known| known == name) { name } else { missing }
}

/// Даты в старых базах — текст UTC, иногда с микросекундами.
fn milliseconds(column: &str) -> String {
    format!("COALESCE(CAST(strftime('%s', {column}) AS INTEGER), 0) * 1000")
}

/// `anilibria:id%3A9` → `aniliberty:9`. Как ключи строила 2.0: https://github.com/endercodezz/AnimeBox/tree/v2.0.0/backend/providers
pub(crate) fn new_id(old: &str) -> String {
    let Some((source, key)) = old.split_once(':') else {
        return old.to_owned();
    };
    let key = anicli::percent_decode(key);
    let key = key.strip_prefix("id:").unwrap_or(&key);
    // `https://site/path` → `/path`
    let path =
        key.split_once("://").and_then(|(_, rest)| rest.find('/').map(|at| &rest[at..])).unwrap_or(key);
    match source {
        "anilibria" => format!("aniliberty:{key}"),
        "yummy_anime" => format!("yummy:{}", path.rsplit('/').next().unwrap_or(path)),
        "anilibme" => format!("anilib:{key}"),
        "animego" | "dreamcast" | "sameband" => format!("{source}:{path}"),
        _ => format!("{source}:{key}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Paths;

    /// Схема 1.x (`user_version` 0). В 2.0 к ней добавились две колонки.
    const OLD_SCHEMA: &str = "
        CREATE TABLE anime_titles (id INTEGER PRIMARY KEY, external_id VARCHAR(512) NOT NULL, source VARCHAR(64) NOT NULL,
            title VARCHAR(512) NOT NULL, poster VARCHAR(1024), description TEXT, year INTEGER, folder_path VARCHAR(1024),
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL);
        CREATE TABLE library_episodes (id INTEGER PRIMARY KEY, anime_external_id VARCHAR(512) NOT NULL, season INTEGER NOT NULL,
            episode INTEGER NOT NULL, title VARCHAR(512), voiceover VARCHAR(256), file_path VARCHAR(1024) NOT NULL,
            file_size INTEGER, downloaded_at DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL, progress_seconds FLOAT NOT NULL,
            duration_seconds FLOAT, completed BOOLEAN NOT NULL);
        CREATE TABLE watch_history (id INTEGER PRIMARY KEY, anime_external_id VARCHAR(512) NOT NULL, anime_title VARCHAR(512) NOT NULL,
            poster VARCHAR(1024), season INTEGER NOT NULL, episode INTEGER NOT NULL, progress_seconds FLOAT NOT NULL,
            duration_seconds FLOAT, local_episode_id INTEGER, updated_at DATETIME DEFAULT CURRENT_TIMESTAMP NOT NULL);
        CREATE TABLE app_settings (\"key\" VARCHAR(128) NOT NULL PRIMARY KEY, value TEXT NOT NULL);";

    struct Old {
        folder: tempfile::TempDir,
        core: Core,
    }

    impl Old {
        fn root(&self) -> PathBuf {
            self.folder.path().join("old")
        }
    }

    fn old(sql: &str, files: &[&str]) -> Old {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("old");
        fs::create_dir_all(root.join("data")).unwrap();
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "видео").unwrap();
        }
        let database = Connection::open(root.join("data/animebox.db")).unwrap();
        database.execute_batch(OLD_SCHEMA).unwrap();
        database.execute_batch(sql).unwrap();
        let paths = Paths {
            data: folder.path().join("new"),
            library: folder.path().join("videos"),
            ffmpeg: "ffmpeg".into(),
        };
        Old { core: Core::open(paths).unwrap(), folder }
    }

    #[tokio::test]
    async fn first_version_with_duplicates() {
        let old = old(
            r"INSERT INTO anime_titles (external_id, source, title, updated_at) VALUES
                ('animego:%2Fanime%2Fshow-1', 'animego', 'Show', '2026-01-01'),
                ('animego:/anime/show-1', 'animego', 'Show (newer)', '2026-02-01');
              INSERT INTO library_episodes (anime_external_id, season, episode, file_path, progress_seconds, completed, downloaded_at) VALUES
                ('animego:%2Fanime%2Fshow-1', 1, 1, 'library\Show\Season 1\Episode 01.mp4', 100, 0, '2026-01-01'),
                ('animego:/anime/show-1', 1, 1, 'library\Show\Season 1\Episode 01.mkv', 300, 0, '2026-03-01');
              INSERT INTO watch_history (anime_external_id, anime_title, season, episode, progress_seconds, duration_seconds, updated_at) VALUES
                ('animego:%2Fanime%2Fshow-1', 'Show', 1, 1, 50, 1400, '2026-01-01'),
                ('animego:/anime/show-1', 'Show', 1, 1, 400, 1400, '2026-04-01 10:00:00.123456');
              INSERT INTO app_settings VALUES ('default_quality', '720');",
            &["library/Show/Season 1/Episode 01.mp4", "library/Show/poster.jpg"],
        );
        let report = old.core.import_old(&old.root()).unwrap();
        assert_eq!((report.episodes, report.missing), (1, 1));

        let library = old.core.library().unwrap();
        assert_eq!(library.len(), 1);
        assert_eq!(
            (library[0].id.as_str(), library[0].title.as_str()),
            ("animego:/anime/show-1", "Show (newer)")
        );
        assert!(library[0].episodes[0].available);
        assert_eq!(library[0].episodes[0].position, 400.0);
        assert_eq!(
            library[0].poster_file,
            Some(old.root().join("library/Show/poster.jpg").components().collect())
        );
        let settings = old.core.settings().unwrap();
        assert_eq!((settings.quality, settings.library), (720, old.root().join("library")));
        assert!(!old.folder.path().join("new/import.tmp").exists());
    }

    #[tokio::test]
    async fn second_version_with_env_and_repeat() {
        let old = old(
            "ALTER TABLE library_episodes ADD COLUMN quality INTEGER;
             ALTER TABLE watch_history ADD COLUMN voiceover VARCHAR(256);
             PRAGMA user_version = 1;
             INSERT INTO anime_titles (external_id, source, title, poster, year) VALUES
                ('anilibria:id%3A9', 'anilibria', 'Второй', 'https://example.com/a.jpg', 2020);
             INSERT INTO library_episodes (anime_external_id, season, episode, voiceover, file_path, progress_seconds, duration_seconds, completed, quality) VALUES
                ('anilibria:id%3A9', 1, 3, 'AniLibria', 'Второй/Season 1/Episode 03.mkv', 1300, 1400, 1, 1080);
             INSERT INTO watch_history (anime_external_id, anime_title, season, episode, voiceover, progress_seconds, updated_at) VALUES
                ('yummy_anime:https%3A%2F%2Fsite.yummyani.me%2Fcatalog%2Fitem%2Fvrata', 'Врата', 1, 2, 'AniDUB', 60, '2026-05-01 00:00:00');
             INSERT INTO app_settings VALUES ('http_proxy', '\"http://127.0.0.1:3128\"'), ('autoplay_next', 'false');",
            &["Видео/Второй/Season 1/Episode 03.mkv"],
        );
        fs::write(
            old.root().join(".env"),
            "# папка\nLIBRARY_PATH=\"./Видео\"\nMAX_CONCURRENT_DOWNLOADS=4 # серии\nSTEAM_DECK_OPTIMIZE=true\nSTEAM_DECK_CRF=28\nPORT=8787\n",
        )
        .unwrap();
        let report = old.core.import_old(&old.root().join("data")).unwrap();
        assert_eq!((report.episodes, report.history, report.missing), (1, 2, 0));

        let library = old.core.library().unwrap();
        let episode = &library[0].episodes[0];
        assert_eq!((library[0].id.as_str(), library[0].year), ("aniliberty:9", Some(2020)));
        assert_eq!((episode.quality, episode.position, episode.available), (1080, 1400.0, true));
        let history = old.core.history().unwrap();
        assert!(history.iter().any(|item| item.id == "yummy:vrata" && item.voice == "AniDUB"));
        let settings = old.core.settings().unwrap();
        assert_eq!((settings.parallel, settings.autoplay), (4, false));
        assert_eq!((settings.compress, settings.compress_crf, settings.compress_height), (true, 28, 720));
        assert_eq!(settings.proxy.as_deref(), Some("http://127.0.0.1:3128"));

        // Просмотр в 3.0 свежее: повторный перенос его не откатывает.
        old.core.save_position("yummy:vrata", 2.0, "AniDUB", 500.0, 1400.0).unwrap();
        let repeat = old.core.import_old(&old.root()).unwrap();
        assert_eq!((repeat.episodes, repeat.history), (0, 0));
        assert!(old.core.history().unwrap().iter().any(|item| item.position == 500.0));
    }

    #[tokio::test]
    async fn old_folder_is_not_changed() {
        let old = old("", &[]);
        let list = || {
            let mut names: Vec<_> = fs::read_dir(old.root().join("data"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            names.sort();
            (names, fs::read(old.root().join("data/animebox.db")).unwrap())
        };
        let before = list();
        old.core.import_old(&old.root()).unwrap();
        assert_eq!(list(), before);
    }

    #[tokio::test]
    async fn other_folders_are_refused() {
        let old = old("", &[]);
        assert!(matches!(old.core.import_old(old.folder.path()), Err(Error::Import(_))));
        // База самой 3.0 — тоже не старая.
        assert!(matches!(old.core.import_old(&old.folder.path().join("new")), Err(Error::Import(_))));
    }

    #[test]
    fn ids() {
        for (old, new) in [
            ("animego:%2Fanime%2Fkeyon-2512", "animego:/anime/keyon-2512"),
            ("animego:https://animego.org/anime/keyon-2512", "animego:/anime/keyon-2512"),
            ("animevost:id%3A7", "animevost:7"),
            ("anilibme:316--lain-anime", "anilib:316--lain-anime"),
            ("sameband:https%3A%2F%2Fsameband.studio%2Fanime%2F20-a.html", "sameband:/anime/20-a.html"),
            ("local:%D0%9A%D1%8D%D0%B9%D0%BE%D0%BD", "local:Кэйон"),
            ("animego:100%", "animego:100%"),
        ] {
            assert_eq!(new_id(old), new);
        }
    }
}
