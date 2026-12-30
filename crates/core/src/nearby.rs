//! Что нужно совместному просмотру в одной сети: у хозяина — только скачанное, у гостя — ничего, кроме присланного.

use std::{path::PathBuf, sync::Arc};

use anicli::{Link, Player, Video, VideoKind};

use crate::{Core, EpisodeItem, Error, LibraryTitle, Playable, Result, parse_id, streams::Stream};

/// Серия, которую хозяин лобби отдаёт в нашу библиотеку.
#[derive(Clone)]
pub struct Loan {
    pub number: f64,
    pub url: String,
    pub voice: String,
    pub quality: u32,
    pub extension: String,
    /// Хозяин уже сжал её для Steam Deck.
    pub compressed: bool,
    pub poster: Option<Arc<Vec<u8>>>,
    /// Ходит только в ту сеть, где лобби, мимо прокси.
    pub http: reqwest::Client,
}

impl Loan {
    pub(crate) fn stream(&self) -> Stream {
        let video =
            Video { url: self.url.clone(), kind: VideoKind::Mp4, quality: self.quality, headers: Vec::new() };
        let player = Player {
            voice: self.voice.clone(),
            host: String::new(),
            link: Link::Direct(Vec::new()),
            opening: None,
            ending: None,
        };
        Stream { video, player, qualities: vec![self.quality] }
    }
}

impl Core {
    /// Скачанное аниме. Серии только те, чьи файлы сейчас на месте.
    pub fn saved_title(&self, id: &str) -> Result<Option<LibraryTitle>> {
        let mut found = self.library()?.into_iter().find(|title| title.id == id);
        if let Some(title) = &mut found {
            title.episodes.retain(|episode| episode.available);
        }
        Ok(found.filter(|title| !title.episodes.is_empty()))
    }

    pub fn saved_file(&self, id: &str, number: f64) -> Result<Option<PathBuf>> {
        Ok(self.0.store.file(id, number)?.filter(|path| path.is_file()))
    }

    /// Серия с диска. Сайты не трогаем: без интернета ответа пришлось бы долго ждать.
    pub fn play_saved(&self, id: &str, number: f64) -> Result<Playable> {
        let file = self.0.store.file_details(id, number)?.filter(|(path, ..)| path.is_file());
        let (path, voice, quality) = file.ok_or(Error::NotSaved)?;
        Ok(Playable::ready(
            path.to_string_lossy().into_owned(),
            true,
            voice,
            quality,
            self.place(id, number)?,
        ))
    }

    /// Запоминает аниме, о котором рассказал хозяин лобби: без этого место в серии не сохранится.
    /// Известное не меняем: с сайта пришло больше.
    pub fn remember(
        &self,
        id: &str,
        title: &str,
        poster: Option<&str>,
        year: Option<u16>,
        about: &str,
    ) -> Result<()> {
        parse_id(id)?;
        // Чужой адрес интерфейс открыл бы как картинку: пропускаем только обычные ссылки.
        let poster = poster.filter(|poster| poster.starts_with("https://"));
        self.0.store.remember_title(id, title, poster, year, about)
    }

    /// Серии `numbers` с нашими отметками и местом, где остановились.
    pub fn progress(&self, id: &str, numbers: impl IntoIterator<Item = f64>) -> Result<Vec<EpisodeItem>> {
        let saved = self.0.store.positions(id)?;
        let ready = self.0.store.downloaded(id)?;
        let item = |number| {
            let mine = saved.iter().find(|saved| saved.number == number);
            EpisodeItem {
                number,
                name: None,
                position: mine.map_or(0.0, |saved| saved.position),
                duration: mine.map_or(0.0, |saved| saved.duration),
                watched: mine.is_some_and(|saved| saved.watched),
                downloaded: ready.contains(&number),
            }
        };
        Ok(numbers.into_iter().map(item).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Paths, store::NewFile};

    #[tokio::test]
    async fn host_shares_only_what_is_on_disk() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths {
            data: root.path().join("data"),
            library: root.path().join("library"),
            ffmpeg: "ffmpeg".into(),
        };
        let core = Core::open(paths).unwrap();
        let id = "animego:/anime/keyon-1";
        core.remember(id, "Кэйон!", Some("javascript:1"), Some(2009), "").unwrap();
        core.remember(id, "Другое", Some("https://a.org/1.jpg"), None, "").unwrap();
        assert_eq!(core.title_name(id).unwrap(), Some(("Кэйон!".into(), None)));
        assert!(core.remember("что-то", "", None, None, "").is_err());

        std::fs::create_dir_all(root.path().join("library")).unwrap();
        for number in [1.0, 2.0] {
            let path = root.path().join(format!("library/Episode {number}.mkv"));
            std::fs::write(&path, "видео").unwrap();
            let file = NewFile { id, number, voice: "AniDUB", quality: 720, path: &path, size: 1 };
            core.0.store.save_file(&file).unwrap();
        }
        std::fs::remove_file(root.path().join("library/Episode 2.mkv")).unwrap();
        core.save_position(id, 1.0, "AniDUB", 300.0, 1400.0).unwrap();

        assert_eq!(core.saved_title(id).unwrap().unwrap().episodes.len(), 1);
        assert!(core.saved_file(id, 1.0).unwrap().is_some() && core.saved_file(id, 2.0).unwrap().is_none());
        let found = core.play_saved(id, 1.0).unwrap();
        assert!(found.local && found.position == 300.0 && found.voice == "AniDUB");
        assert!(matches!(core.play_saved(id, 2.0), Err(Error::NotSaved)));
        let progress = core.progress(id, [1.0, 2.0]).unwrap();
        assert_eq!((progress[0].position, progress[1].position), (300.0, 0.0));
    }
}
