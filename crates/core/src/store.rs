//! База SQLite: тайтлы, история, скачанные серии, очередь, настройки.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use anicli::Title;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

use crate::{
    Error, Job, JobState, Result, Settings, files,
    library::{Note, NoteEpisode},
    lock,
};

const SCHEMA: &str = "
    CREATE TABLE title (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, original TEXT, poster TEXT, year INTEGER, description TEXT NOT NULL
    ) STRICT;
    CREATE TABLE history (
        title_id TEXT NOT NULL REFERENCES title(id), number REAL NOT NULL, voice TEXT NOT NULL,
        position REAL NOT NULL, duration REAL NOT NULL, updated INTEGER NOT NULL,
        PRIMARY KEY (title_id, number)
    ) STRICT;
    CREATE TABLE file (
        title_id TEXT NOT NULL REFERENCES title(id), number REAL NOT NULL, voice TEXT NOT NULL,
        quality INTEGER NOT NULL, path TEXT NOT NULL, size INTEGER NOT NULL, added INTEGER NOT NULL,
        PRIMARY KEY (title_id, number)
    ) STRICT;
    CREATE TABLE job (
        id INTEGER PRIMARY KEY AUTOINCREMENT, title_id TEXT NOT NULL REFERENCES title(id), number REAL NOT NULL,
        voice TEXT, quality INTEGER NOT NULL, state TEXT NOT NULL, error TEXT,
        UNIQUE (title_id, number)
    ) STRICT;
    CREATE TABLE setting (name TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
    PRAGMA user_version = 1;
";

/// Списки и отметки о просмотре. Отметка живёт отдельно от места остановки: серию можно пересматривать.
const LISTS: &str = "
    ALTER TABLE title ADD COLUMN episodes INTEGER;
    ALTER TABLE history ADD COLUMN watched INTEGER NOT NULL DEFAULT 0;
    UPDATE history SET watched = 1 WHERE duration > 0 AND position >= duration * 0.9;
    CREATE TABLE listed (
        title_id TEXT PRIMARY KEY REFERENCES title(id), list TEXT NOT NULL, updated INTEGER NOT NULL
    ) STRICT;
    PRAGMA user_version = 2;
";

/// Оценки от 0 до 100. Отдельно от списков: убрали из списка — оценка осталась.
const SCORES: &str = "
    CREATE TABLE score (
        title_id TEXT PRIMARY KEY REFERENCES title(id), score INTEGER NOT NULL CHECK (score BETWEEN 0 AND 100)
    ) STRICT;
    PRAGMA user_version = 3;
";

pub struct Store(Mutex<Connection>);

/// Программу обновили с прошлого раза.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Updated {
    /// Версия, о которой человек уже читал. До 3.1.1 её не записывали.
    pub from: Option<String>,
}

/// Последняя начатая серия тайтла.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HistoryItem {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub number: f64,
    pub voice: String,
    pub position: f64,
    pub duration: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct LibraryTitle {
    pub id: String,
    pub title: String,
    /// Постер на диске, чтобы библиотека выглядела так же без интернета.
    pub poster_file: Option<PathBuf>,
    pub poster: Option<String>,
    pub year: Option<u16>,
    pub description: String,
    pub size: u64,
    pub episodes: Vec<LibraryEpisode>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LibraryEpisode {
    pub number: f64,
    pub voice: String,
    pub quality: u32,
    pub size: u64,
    pub position: f64,
    pub duration: f64,
    pub watched: bool,
    /// Файл на месте. Если диск отключён, запись остаётся.
    pub available: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Position {
    pub number: f64,
    pub position: f64,
    pub duration: f64,
    pub watched: bool,
}

pub struct NewFile<'a> {
    pub id: &'a str,
    pub number: f64,
    pub voice: &'a str,
    pub quality: u32,
    pub path: &'a Path,
    pub size: u64,
}

pub struct StoredFile {
    pub id: String,
    pub number: f64,
    pub path: PathBuf,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::prepare(Connection::open(path)?)
    }

    fn prepare(mut connection: Connection) -> Result<Self> {
        // Базы 1.x и 2.0 называются так же. Их не меняем, а переносим: см. `import`.
        let old: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'anime_titles')",
            [],
            |row| row.get(0),
        )?;
        if old {
            return Err(Error::OldDatabase);
        }
        connection.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;",
        )?;
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let transaction = connection.transaction()?;
        for (_, step) in
            [(0, SCHEMA), (1, LISTS), (2, SCORES)].into_iter().filter(|(from, _)| *from >= version)
        {
            transaction.execute_batch(step)?;
        }
        transaction.commit()?;
        Ok(Self(Mutex::new(connection)))
    }

    pub(crate) fn connection(&self) -> MutexGuard<'_, Connection> {
        lock(&self.0)
    }

    pub fn settings(&self, library: &Path) -> Result<Settings> {
        let saved: Option<String> = lock(&self.0)
            .query_row("SELECT value FROM setting WHERE name = 'settings'", [], |row| row.get(0))
            .optional()?;
        let mut settings: Settings =
            saved.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        if settings.library.as_os_str().is_empty() {
            settings.library = library.to_owned();
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        let text = serde_json::to_string(settings).map_err(|e| std::io::Error::other(e.to_string()))?;
        lock(&self.0).execute("INSERT OR REPLACE INTO setting VALUES ('settings', ?1)", [text])?;
        Ok(())
    }

    /// Свежей установке рассказывать не о чем: её версию сразу запоминаем как прочитанную.
    pub fn updated(&self, version: &str) -> Result<Option<Updated>> {
        let (from, used): (Option<String>, bool) = lock(&self.0).query_row(
            "SELECT (SELECT value FROM setting WHERE name = 'version'),
                    EXISTS (SELECT 1 FROM title) OR EXISTS (SELECT 1 FROM setting)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if !used {
            self.save_seen_version(version)?;
            return Ok(None);
        }
        Ok((from.as_deref() != Some(version)).then_some(Updated { from }))
    }

    pub fn save_seen_version(&self, version: &str) -> Result<()> {
        lock(&self.0).execute("INSERT OR REPLACE INTO setting VALUES ('version', ?1)", [version])?;
        Ok(())
    }

    pub fn save_title(&self, id: &str, title: &Title) -> Result<()> {
        lock(&self.0).execute(
            "INSERT INTO title (id, title, original, poster, year, description, episodes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (id) DO UPDATE SET title = ?2, original = ?3, poster = ?4, year = ?5, description = ?6, episodes = ?7",
            params![
                id,
                title.title,
                title.original,
                title.poster,
                title.year,
                title.description,
                title.episodes.len() as i64
            ],
        )?;
        Ok(())
    }

    pub fn title_name(&self, id: &str) -> Result<Option<(String, Option<String>)>> {
        Ok(lock(&self.0)
            .query_row("SELECT title, poster FROM title WHERE id = ?1", [id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?)
    }

    pub fn save_position(
        &self,
        id: &str,
        number: f64,
        voice: &str,
        position: f64,
        duration: f64,
    ) -> Result<()> {
        lock(&self.0).execute(
            "INSERT INTO history (title_id, number, voice, position, duration, updated, watched)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?4 >= ?5 * 0.9 WHERE EXISTS (SELECT 1 FROM title WHERE id = ?1)
             ON CONFLICT DO UPDATE SET voice = ?3, position = ?4, duration = ?5, updated = ?6,
                 watched = MAX(watched, excluded.watched)",
            params![id, number, voice, position, duration, now()],
        )?;
        Ok(())
    }

    pub fn positions(&self, id: &str) -> Result<Vec<Position>> {
        let connection = lock(&self.0);
        let mut query = connection
            .prepare("SELECT number, position, duration, watched FROM history WHERE title_id = ?1")?;
        let rows = query.query_map([id], |row| {
            Ok(Position {
                number: row.get(0)?,
                position: row.get(1)?,
                duration: row.get(2)?,
                watched: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn last_voice(&self, id: &str) -> Result<Option<String>> {
        Ok(lock(&self.0)
            .query_row(
                "SELECT voice FROM history WHERE title_id = ?1 AND voice <> '' ORDER BY updated DESC LIMIT 1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn history(&self) -> Result<Vec<HistoryItem>> {
        let connection = lock(&self.0);
        // В SQLite остальные колонки берутся из строки с наибольшим `updated`.
        let mut query = connection.prepare(
            "SELECT t.id, t.title, t.poster, h.number, h.voice, h.position, h.duration, MAX(h.updated) AS last
             FROM history h JOIN title t ON t.id = h.title_id WHERE h.position > 0
             GROUP BY t.id ORDER BY last DESC LIMIT 50",
        )?;
        let rows = query.query_map([], |row| {
            Ok(HistoryItem {
                id: row.get(0)?,
                title: row.get(1)?,
                poster: row.get(2)?,
                number: row.get(3)?,
                voice: row.get(4)?,
                position: row.get(5)?,
                duration: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Убирает из недавних. Отметки о просмотренных сериях остаются.
    pub fn forget(&self, id: &str) -> Result<()> {
        let mut connection = lock(&self.0);
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM history WHERE title_id = ?1 AND watched = 0", [id])?;
        transaction.execute("UPDATE history SET position = 0 WHERE title_id = ?1", [id])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn save_file(&self, file: &NewFile) -> Result<()> {
        lock(&self.0).execute(
            "INSERT OR REPLACE INTO file VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                file.id,
                file.number,
                file.voice,
                file.quality,
                file.path.to_string_lossy(),
                file.size as i64,
                now()
            ],
        )?;
        Ok(())
    }

    pub fn file(&self, id: &str, number: f64) -> Result<Option<PathBuf>> {
        Ok(self.file_details(id, number)?.map(|(path, ..)| path))
    }

    /// Путь, озвучка, качество.
    pub fn file_details(&self, id: &str, number: f64) -> Result<Option<(PathBuf, String, u32)>> {
        Ok(lock(&self.0)
            .query_row(
                "SELECT path, voice, quality FROM file WHERE title_id = ?1 AND number = ?2",
                params![id, number],
                |row| Ok((PathBuf::from(row.get::<_, String>(0)?), row.get(1)?, row.get(2)?)),
            )
            .optional()?)
    }

    pub fn files(&self) -> Result<Vec<StoredFile>> {
        let connection = lock(&self.0);
        let mut query = connection.prepare("SELECT title_id, number, path FROM file")?;
        let rows = query.query_map([], |row| {
            Ok(StoredFile {
                id: row.get(0)?,
                number: row.get(1)?,
                path: PathBuf::from(row.get::<_, String>(2)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Описание тайтла для каждой папки, где лежат его серии.
    pub fn notes(&self, id: &str) -> Result<HashMap<PathBuf, Note>> {
        let connection = lock(&self.0);
        let mut query = connection.prepare(
            "SELECT t.title, t.poster, t.year, t.description, f.number, f.voice, f.quality, f.path
             FROM file f JOIN title t ON t.id = f.title_id WHERE t.id = ?1 ORDER BY f.number",
        )?;
        let mut rows = query.query([id])?;
        let mut notes = HashMap::new();
        while let Some(row) = rows.next()? {
            let path = PathBuf::from(row.get::<_, String>(7)?);
            let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
                continue;
            };
            if !notes.contains_key(folder) {
                let note = Note {
                    id: id.to_owned(),
                    title: row.get(0)?,
                    poster: row.get(1)?,
                    year: row.get(2)?,
                    description: row.get(3)?,
                    episodes: Vec::new(),
                };
                notes.insert(folder.to_owned(), note);
            }
            if let Some(note) = notes.get_mut(folder) {
                note.episodes.push(NoteEpisode {
                    number: row.get(4)?,
                    voice: row.get(5)?,
                    quality: row.get(6)?,
                    file: name.to_string_lossy().into_owned(),
                });
            }
        }
        Ok(notes)
    }

    /// Серия, найденная на диске. Возвращает `false`, если такая уже есть в библиотеке.
    pub fn add_found(&self, note: &Note, number: f64, path: &Path, size: u64) -> Result<bool> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // В 2.0 вместо имени файла записан путь от папки тайтла.
        let known = note.episodes.iter().find(|episode| {
            episode.number == number && episode.file.rsplit(['/', '\\']).next() == Some(&*name)
        });
        // Библиотеку перенесли: запись есть, но ведёт на прежнее место.
        if self.file(&note.id, number)?.is_some_and(|saved| !saved.is_file()) {
            self.remove_file(&note.id, number)?;
        }
        let connection = lock(&self.0);
        connection.execute(
            "INSERT INTO title (id, title, poster, year, description) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO NOTHING",
            params![note.id, note.title, note.poster, note.year, note.description],
        )?;
        let added = connection.execute(
            "INSERT INTO file VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT DO NOTHING",
            params![
                note.id,
                number,
                known.and_then(|episode| episode.voice.as_deref()).unwrap_or_default(),
                known.and_then(|episode| episode.quality).unwrap_or_default(),
                path.to_string_lossy(),
                size as i64,
                now()
            ],
        )?;
        Ok(added > 0)
    }

    /// Папка, в которой уже лежат серии тайтла.
    pub fn title_folder(&self, id: &str) -> Result<Option<PathBuf>> {
        let path: Option<String> = lock(&self.0)
            .query_row("SELECT path FROM file WHERE title_id = ?1 LIMIT 1", [id], |row| row.get(0))
            .optional()?;
        Ok(path.and_then(|path| Path::new(&path).parent().map(Path::to_owned)))
    }

    pub fn remove_file(&self, id: &str, number: f64) -> Result<()> {
        lock(&self.0).execute("DELETE FROM file WHERE title_id = ?1 AND number = ?2", params![id, number])?;
        Ok(())
    }

    /// Номера серий, которые можно смотреть без интернета.
    pub fn downloaded(&self, id: &str) -> Result<Vec<f64>> {
        let connection = lock(&self.0);
        let mut query = connection.prepare("SELECT number, path FROM file WHERE title_id = ?1")?;
        let rows = query.query_map([id], |row| Ok((row.get::<_, f64>(0)?, row.get::<_, String>(1)?)))?;
        let rows: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        drop(query);
        drop(connection);
        Ok(rows.into_iter().filter(|(_, path)| Path::new(path).is_file()).map(|(number, _)| number).collect())
    }

    pub fn library(&self) -> Result<Vec<LibraryTitle>> {
        let connection = lock(&self.0);
        let mut query = connection.prepare(
            "SELECT t.id, t.title, t.poster, t.year, t.description, f.number, f.voice, f.quality, f.size, f.path,
                    COALESCE(h.position, 0.0), COALESCE(h.duration, 0.0), COALESCE(h.watched, 0)
             FROM file f JOIN title t ON t.id = f.title_id
             LEFT JOIN history h ON h.title_id = f.title_id AND h.number = f.number
             ORDER BY (SELECT MAX(added) FROM file WHERE title_id = t.id) DESC, t.id, f.number",
        )?;
        let mut rows = query.query([])?;
        let mut titles: Vec<LibraryTitle> = Vec::new();
        let mut paths = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            paths.push(PathBuf::from(row.get::<_, String>(9)?));
            let episode = LibraryEpisode {
                number: row.get(5)?,
                voice: row.get(6)?,
                quality: row.get(7)?,
                size: row.get::<_, i64>(8)? as u64,
                position: row.get(10)?,
                duration: row.get(11)?,
                watched: row.get(12)?,
                available: false,
            };
            if titles.last().is_none_or(|title| title.id != id) {
                titles.push(LibraryTitle {
                    id,
                    title: row.get(1)?,
                    poster: row.get(2)?,
                    year: row.get(3)?,
                    description: row.get(4)?,
                    poster_file: None,
                    size: 0,
                    episodes: Vec::new(),
                });
            }
            if let Some(title) = titles.last_mut() {
                title.size += episode.size;
                title.episodes.push(episode);
            }
        }
        // Диск может спать или быть сетевым: базу на это время не занимаем.
        drop(rows);
        drop(query);
        drop(connection);
        let mut paths = paths.into_iter();
        for title in &mut titles {
            for (index, (episode, path)) in title.episodes.iter_mut().zip(&mut paths).enumerate() {
                episode.available = path.is_file();
                if index == 0 {
                    title.poster_file = path.parent().and_then(files::poster);
                }
            }
        }
        Ok(titles)
    }

    /// Возвращает `None`, если серия уже стоит в очереди.
    pub fn add_job(&self, id: &str, number: f64, voice: Option<&str>, quality: u32) -> Result<Option<i64>> {
        let connection = lock(&self.0);
        connection.execute(
            "DELETE FROM job WHERE title_id = ?1 AND number = ?2 AND state IN ('failed', 'done')",
            params![id, number],
        )?;
        let added = connection.execute(
            "INSERT OR IGNORE INTO job (title_id, number, voice, quality, state) VALUES (?1, ?2, ?3, ?4, 'queued')",
            params![id, number, voice, quality],
        )?;
        Ok((added > 0).then(|| connection.last_insert_rowid()))
    }

    pub fn jobs(&self) -> Result<Vec<Job>> {
        let connection = lock(&self.0);
        let mut query = connection.prepare(&format!("{JOB} ORDER BY j.id"))?;
        let rows = query.query_map([], read_job)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn job(&self, id: i64) -> Result<Option<Job>> {
        Ok(lock(&self.0).query_row(&format!("{JOB} WHERE j.id = ?1"), [id], read_job).optional()?)
    }

    pub fn set_job(&self, id: i64, state: JobState, error: Option<&str>) -> Result<()> {
        lock(&self.0).execute(
            "UPDATE job SET state = ?2, error = ?3 WHERE id = ?1",
            params![id, state.name(), error],
        )?;
        Ok(())
    }

    /// Забирает задачу из очереди. `false`, если её успели остановить или убрать.
    pub fn claim_job(&self, id: i64) -> Result<bool> {
        let claimed = lock(&self.0).execute(
            "UPDATE job SET state = 'running', error = NULL WHERE id = ?1 AND state = 'queued'",
            [id],
        )?;
        Ok(claimed > 0)
    }

    pub fn remove_job(&self, id: i64) -> Result<()> {
        lock(&self.0).execute("DELETE FROM job WHERE id = ?1", [id])?;
        Ok(())
    }

    /// После перезапуска прерванные задачи снова ждут очереди.
    pub fn requeue_interrupted(&self) -> Result<()> {
        lock(&self.0).execute("UPDATE job SET state = 'queued' WHERE state = 'running'", [])?;
        Ok(())
    }

    /// Папки других тайтлов: чужие серии перезаписывать нельзя.
    pub fn other_folders(&self, id: &str) -> Result<HashMap<PathBuf, String>> {
        let connection = lock(&self.0);
        let mut query = connection.prepare("SELECT path, title_id FROM file WHERE title_id <> ?1")?;
        let rows = query.query_map([id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
        let rows: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(path, owner)| Some((Path::new(&path).parent()?.to_owned(), owner)))
            .collect())
    }
}

const JOB: &str = "SELECT j.id, j.title_id, t.title, t.poster, j.number, j.voice, j.quality, j.state, j.error
                   FROM job j JOIN title t ON t.id = j.title_id";

fn read_job(row: &Row) -> rusqlite::Result<Job> {
    Ok(Job {
        id: row.get(0)?,
        title_id: row.get(1)?,
        title: row.get(2)?,
        poster: row.get(3)?,
        number: row.get(4)?,
        voice: row.get(5)?,
        quality: row.get(6)?,
        state: JobState::from_name(&row.get::<_, String>(7)?),
        error: row.get(8)?,
        progress: None,
        bytes: 0,
        speed: 0,
        compressing: false,
    })
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as i64)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn title(name: &str) -> Title {
        Title {
            title: name.into(),
            original: None,
            poster: None,
            year: Some(2009),
            description: String::new(),
            genres: Vec::new(),
            episodes: Vec::new(),
        }
    }

    pub fn store() -> Store {
        let store = Store::prepare(Connection::open_in_memory().unwrap()).unwrap();
        store.save_title("a:1", &title("Первый")).unwrap();
        store.save_title("a:2", &title("Второй")).unwrap();
        store
    }

    #[test]
    fn news_only_after_an_update() {
        let fresh = Store::prepare(Connection::open_in_memory().unwrap()).unwrap();
        assert_eq!(fresh.updated("3.1.1").unwrap(), None);
        assert_eq!(fresh.updated("3.1.1").unwrap(), None);
        let from = Some("3.1.1".to_owned());
        assert_eq!(fresh.updated("3.2.0").unwrap(), Some(Updated { from }));
        // Пока окно не закрыли, новости остаются непрочитанными.
        assert!(fresh.updated("3.2.0").unwrap().is_some());
        fresh.save_seen_version("3.2.0").unwrap();
        assert_eq!(fresh.updated("3.2.0").unwrap(), None);
        // В 3.1.0 версию не записывали, но человек уже пользовался программой.
        let old = store();
        assert_eq!(old.updated("3.1.1").unwrap(), Some(Updated { from: None }));
    }

    #[test]
    fn history_keeps_the_last_episode_of_each_title() {
        let store = store();
        store.save_position("a:1", 1.0, "AniDUB", 10.0, 100.0).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
        store.save_position("a:1", 12.5, "AniLibria", 20.0, 100.0).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
        store.save_position("a:2", 1.0, "AniDUB", 30.0, 100.0).unwrap();
        store.save_position("нет такого", 1.0, "", 1.0, 2.0).unwrap();

        let history = store.history().unwrap();
        assert_eq!(
            history.iter().map(|h| (h.id.as_str(), h.number)).collect::<Vec<_>>(),
            [("a:2", 1.0), ("a:1", 12.5)]
        );
        assert_eq!(store.last_voice("a:1").unwrap().as_deref(), Some("AniLibria"));
        store.forget("a:1").unwrap();
        assert_eq!(store.history().unwrap().len(), 1);
    }

    #[test]
    fn paused_job_is_not_claimed() {
        let store = store();
        let job = store.add_job("a:1", 1.0, None, 720).unwrap().unwrap();
        store.set_job(job, JobState::Paused, None).unwrap();
        assert!(!store.claim_job(job).unwrap());
        assert_eq!(store.job(job).unwrap().unwrap().state, JobState::Paused);
        store.set_job(job, JobState::Queued, None).unwrap();
        assert!(store.claim_job(job).unwrap() && !store.claim_job(job).unwrap());
    }

    #[test]
    fn first_schema_is_upgraded() {
        let connection = Connection::open_in_memory().unwrap();
        connection.execute_batch(SCHEMA).unwrap();
        connection
            .execute_batch(
                "INSERT INTO title VALUES ('a:1', 'Первый', NULL, NULL, NULL, '');
                 INSERT INTO history VALUES ('a:1', 1, 'A', 95, 100, 1), ('a:1', 2, 'A', 50, 100, 2);",
            )
            .unwrap();
        let store = Store::prepare(connection).unwrap();
        let watched: Vec<_> = store.positions("a:1").unwrap().iter().map(|p| p.watched).collect();
        assert_eq!(watched, [true, false]);
        assert_eq!(store.connection().query_row("PRAGMA user_version", [], |row| row.get(0)), Ok(3));
    }

    #[test]
    fn lists_of_3_1_survive_the_upgrade() {
        let connection = Connection::open_in_memory().unwrap();
        connection.execute_batch(SCHEMA).unwrap();
        connection.execute_batch(LISTS).unwrap();
        connection
            .execute_batch(
                "INSERT INTO title VALUES ('a:1', 'Первый', NULL, NULL, NULL, '', 12);
                 INSERT INTO listed VALUES ('a:1', 'paused', 1);",
            )
            .unwrap();
        let store = Store::prepare(connection).unwrap();
        assert_eq!(store.list_of("a:1").unwrap(), Some(crate::List::Paused));
        assert_eq!(store.score_of("a:1").unwrap(), None);
    }

    #[test]
    fn missing_file_stays_in_the_library() {
        let store = store();
        let path = Path::new("нет/такого/Episode 01.mkv");
        store
            .save_file(&NewFile { id: "a:1", number: 1.0, voice: "A", quality: 720, path, size: 5 })
            .unwrap();
        let library = store.library().unwrap();
        assert_eq!((library.len(), library[0].size), (1, 5));
        assert!(!library[0].episodes[0].available);
        assert!(store.downloaded("a:1").unwrap().is_empty());
    }

    #[test]
    fn episode_is_queued_once_and_can_be_retried() {
        let store = store();
        let job = store.add_job("a:1", 1.0, None, 720).unwrap().unwrap();
        assert_eq!(store.add_job("a:1", 1.0, None, 720).unwrap(), None);
        store.set_job(job, JobState::Running, None).unwrap();
        store.requeue_interrupted().unwrap();
        assert_eq!(store.job(job).unwrap().unwrap().state, JobState::Queued);
        store.set_job(job, JobState::Failed, Some("сбой")).unwrap();
        assert!(store.add_job("a:1", 1.0, None, 720).unwrap().is_some());
        assert_eq!(store.jobs().unwrap().len(), 1);
    }
}
