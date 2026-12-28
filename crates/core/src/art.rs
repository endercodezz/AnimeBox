//! Крупные постеры на диске. Shikimori отдаёт их медленно, а браузеру запрещает их запоминать,
//! поэтому скачиваем заранее, а показываем уже готовые.

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use tokio::task::spawn_blocking;

use crate::{Core, Error, Result, files, lock};

const TIMEOUT: Duration = Duration::from_secs(60);
/// Один постер — около 300 КБ, все вместе — до 60 МБ.
const LIMIT: usize = 200;

impl Core {
    pub fn art_folder(&self) -> PathBuf {
        self.0.paths.data.join("art")
    }

    /// Крупный постер, если он уже на диске. Иначе скачивает его в фоне к следующему разу.
    pub async fn art(&self, title: &str, original: Option<&str>, year: Option<u16>) -> Option<PathBuf> {
        let folder = self.art_folder().join(folder_name(title, year));
        let place = folder.clone();
        let ready = spawn_blocking(move || files::poster(&place)).await.ok().flatten();
        // Один ответ за запуск: чего нет на Shikimori, за час там не появится.
        if ready.is_none() && lock(&self.0.arts).insert(folder.clone()) {
            let (core, names) = (self.clone(), [Some(title), original].map(|name| name.map(str::to_owned)));
            tokio::spawn(async move {
                // По одному: постеры не должны отнимать сеть у поиска и видео.
                let _turn = core.0.art_turn.lock().await;
                if let Err(error) = core.fetch_art(names, year, folder.clone()).await {
                    tracing::debug!("крупный постер: {error}");
                    // Программу могли открыть без интернета: когда он появится, попробуем снова.
                    lock(&core.0.arts).remove(&folder);
                }
            });
        }
        ready
    }

    async fn fetch_art(&self, names: [Option<String>; 2], year: Option<u16>, folder: PathBuf) -> Result<()> {
        let client = self.client();
        for name in names.into_iter().flatten() {
            let Some(url) = client.poster(&name, year).await? else {
                continue;
            };
            let response = client.http().get(&url).timeout(TIMEOUT).send().await?;
            let data = response.error_for_status()?.bytes().await?;
            let all = self.art_folder();
            return spawn_blocking(move || {
                fs::create_dir_all(&folder)?;
                files::save_poster(&folder, &data)?;
                trim(&all, LIMIT)
            })
            .await
            .map_err(|error| Error::File(error.into()))?
            .map_err(Error::File);
        }
        Ok(())
    }
}

fn folder_name(title: &str, year: Option<u16>) -> String {
    let mut hasher = DefaultHasher::new();
    (title, year).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Оставляет `limit` самых новых постеров.
fn trim(all: &Path, limit: usize) -> std::io::Result<()> {
    let mut folders: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in fs::read_dir(all)? {
        let entry = entry?;
        folders.push((entry.metadata()?.modified()?, entry.path()));
    }
    folders.sort_by(|a, b| b.cmp(a));
    for (_, folder) in folders.into_iter().skip(limit) {
        fs::remove_dir_all(folder)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_posters_give_way_to_new_ones() {
        let all = tempfile::tempdir().unwrap();
        for name in ["старый", "средний", "новый"] {
            let folder = all.path().join(name);
            fs::create_dir(&folder).unwrap();
            files::save_poster(&folder, &[0xff, 0xd8, 0xff, 0]).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        trim(all.path(), 2).unwrap();
        assert!(files::poster(&all.path().join("старый")).is_none());
        assert!(files::poster(&all.path().join("новый")).is_some());
        assert!(files::poster(&all.path().join("средний")).is_some());
    }

    #[test]
    fn a_remake_has_its_own_poster() {
        assert_ne!(folder_name("Hunter x Hunter", Some(1999)), folder_name("Hunter x Hunter", Some(2011)));
        assert_eq!(folder_name("Блич", None), folder_name("Блич", None));
    }
}
