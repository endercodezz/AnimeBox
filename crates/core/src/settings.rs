use std::path::PathBuf;

use anicli::Source;
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub library: PathBuf,
    /// Желаемая высота кадра: берём ближайшую не выше.
    pub quality: u32,
    /// Источники, в которых не ищем.
    pub disabled: Vec<String>,
    pub parallel: usize,
    /// Сжимать скачанное для Steam Deck: HEVC и кадр не выше `compress_height`.
    pub compress: bool,
    pub compress_height: u32,
    /// CRF: меньше число — лучше картинка и больше файл.
    pub compress_crf: u32,
    pub proxy: Option<String>,
    pub autoplay: bool,
    /// В новом аниме сначала включать субтитры, а не озвучку.
    pub subtitles_first: bool,
    pub volume: f64,
    /// Показывать в Discord, что сейчас играет.
    pub discord: bool,
    /// То же, но без названия и постера.
    pub discord_hide: bool,
    /// Пропуск на сервер совместного просмотра. Своего сервера у программы нет.
    pub room_pass: String,
    /// Имя, которое видят друзья.
    pub room_name: String,
    /// Скачивать новые версии и ставить их при выходе.
    pub auto_update: bool,
    /// Пускать к программе ИИ-агента по MCP.
    pub mcp: bool,
    /// Ключ, с которым приходит агент.
    pub mcp_key: String,
    /// Постоянный: адрес записан в настройках агента.
    pub mcp_port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            library: PathBuf::new(),
            quality: 1080,
            // Отвечает 403 всем, кроме собственного сайта. Пусть включает тот, у кого работает.
            disabled: vec![Source::AniLib.id().into()],
            parallel: 2,
            compress: false,
            compress_height: 720,
            compress_crf: 23,
            proxy: None,
            autoplay: true,
            subtitles_first: false,
            volume: 100.0,
            discord: false,
            discord_hide: false,
            room_pass: String::new(),
            room_name: String::new(),
            auto_update: true,
            mcp: false,
            mcp_key: String::new(),
            mcp_port: 7737,
        }
    }
}

impl Settings {
    pub(crate) fn checked(mut self) -> Result<Self> {
        if !self.library.is_absolute() {
            return Err(Error::Settings("укажите полный путь к папке библиотеки"));
        }
        self.parallel = self.parallel.clamp(1, 6);
        self.compress_height = self.compress_height.clamp(240, 2160);
        self.compress_crf = self.compress_crf.clamp(16, 35);
        self.volume = self.volume.clamp(0.0, 100.0);
        self.proxy = self.proxy.map(|proxy| proxy.trim().to_owned()).filter(|proxy| !proxy.is_empty());
        Ok(self)
    }
}
