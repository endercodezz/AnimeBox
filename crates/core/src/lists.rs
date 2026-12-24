//! Списки аниме и отметки о просмотренных сериях. Со скачанными файлами не связаны.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    Core, Result, parse_id,
    store::{Store, now},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum List {
    Watching,
    Planned,
    Completed,
    Paused,
    Dropped,
}

impl List {
    const ALL: [Self; 5] = [Self::Watching, Self::Planned, Self::Completed, Self::Paused, Self::Dropped];

    fn name(self) -> &'static str {
        match self {
            Self::Watching => "watching",
            Self::Planned => "planned",
            Self::Completed => "completed",
            Self::Paused => "paused",
            Self::Dropped => "dropped",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|list| list.name() == name)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ListedTitle {
    pub id: String,
    pub title: String,
    pub poster: Option<String>,
    pub year: Option<u16>,
    pub list: List,
    pub watched: u32,
    /// Сколько серий было на сайте, когда тайтл открывали в последний раз.
    pub total: Option<u32>,
}

impl Core {
    /// Тайтлы из всех списков, недавно добавленные — первыми.
    pub fn lists(&self) -> Result<Vec<ListedTitle>> {
        self.0.store.lists()
    }

    /// Кладёт тайтл в список, переносит в другой или убирает (`None`).
    pub fn set_list(&self, id: &str, list: Option<List>) -> Result<()> {
        parse_id(id)?;
        self.0.store.set_list(id, list)
    }

    /// Отмечает серии просмотренными или снимает отметку вместе с местом остановки.
    pub fn mark_watched(&self, id: &str, numbers: &[f64], watched: bool) -> Result<()> {
        self.0.store.mark_watched(id, numbers, watched)
    }
}

impl Store {
    pub fn list_of(&self, id: &str) -> Result<Option<List>> {
        let name: Option<String> = self
            .connection()
            .query_row("SELECT list FROM listed WHERE title_id = ?1", [id], |row| row.get(0))
            .optional()?;
        Ok(name.and_then(|name| List::from_name(&name)))
    }

    fn lists(&self) -> Result<Vec<ListedTitle>> {
        let connection = self.connection();
        let mut query = connection.prepare(
            "SELECT t.id, t.title, t.poster, t.year, l.list, t.episodes,
                    (SELECT COUNT(*) FROM history h WHERE h.title_id = t.id AND h.watched = 1)
             FROM listed l JOIN title t ON t.id = l.title_id ORDER BY l.updated DESC, t.title",
        )?;
        let rows = query.query_map([], |row| {
            Ok(ListedTitle {
                id: row.get(0)?,
                title: row.get(1)?,
                poster: row.get(2)?,
                year: row.get(3)?,
                list: List::from_name(&row.get::<_, String>(4)?).unwrap_or(List::Watching),
                total: row.get(5)?,
                watched: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn set_list(&self, id: &str, list: Option<List>) -> Result<()> {
        let connection = self.connection();
        match list {
            Some(list) => connection.execute(
                "INSERT INTO listed (title_id, list, updated) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO UPDATE SET list = excluded.list, updated = excluded.updated",
                params![id, list.name(), now()],
            )?,
            None => connection.execute("DELETE FROM listed WHERE title_id = ?1", [id])?,
        };
        Ok(())
    }

    fn mark_watched(&self, id: &str, numbers: &[f64], watched: bool) -> Result<()> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        for number in numbers {
            if watched {
                transaction.execute(
                    "INSERT INTO history (title_id, number, voice, position, duration, updated, watched)
                     VALUES (?1, ?2, '', 0, 0, ?3, 1) ON CONFLICT DO UPDATE SET position = 0, watched = 1",
                    params![id, number, now()],
                )?;
            } else {
                transaction.execute(
                    "DELETE FROM history WHERE title_id = ?1 AND number = ?2",
                    params![id, number],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::store;

    #[test]
    fn title_moves_between_lists() {
        let store = store();
        assert_eq!(store.list_of("a:1").unwrap(), None);
        store.set_list("a:1", Some(List::Planned)).unwrap();
        store.set_list("a:1", Some(List::Watching)).unwrap();
        assert_eq!(store.list_of("a:1").unwrap(), Some(List::Watching));
        assert_eq!(store.lists().unwrap().len(), 1);
        store.set_list("a:1", None).unwrap();
        assert!(store.lists().unwrap().is_empty());
    }

    #[test]
    fn marks_by_hand_and_by_watching() {
        let store = store();
        store.set_list("a:1", Some(List::Watching)).unwrap();
        store.mark_watched("a:1", &[1.0, 2.0], true).unwrap();
        // Отметка руками — ещё не просмотр: в «Недавно» её нет, озвучку она не меняет.
        assert!(store.history().unwrap().is_empty());
        assert_eq!(store.last_voice("a:1").unwrap(), None);

        store.save_position("a:1", 3.0, "AniDUB", 1390.0, 1400.0).unwrap();
        assert_eq!(store.lists().unwrap()[0].watched, 3);
        // Пересматриваем: отметка остаётся.
        store.save_position("a:1", 3.0, "AniDUB", 60.0, 1400.0).unwrap();
        assert_eq!(store.lists().unwrap()[0].watched, 3);
        // «Убрать из недавних» отметки не стирает.
        store.forget("a:1").unwrap();
        assert!(store.history().unwrap().is_empty());
        assert_eq!(store.lists().unwrap()[0].watched, 3);

        store.mark_watched("a:1", &[3.0], false).unwrap();
        assert_eq!(store.lists().unwrap()[0].watched, 2);
    }

    #[test]
    fn names_are_stable() {
        for list in List::ALL {
            assert_eq!(List::from_name(list.name()), Some(list));
            assert_eq!(serde_json::to_value(list).unwrap(), list.name());
        }
    }
}
