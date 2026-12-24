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
    pub proxy: Option<String>,
    pub autoplay: bool,
    pub volume: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            library: PathBuf::new(),
            quality: 1080,
            // Отвечает 403 всем, кроме собственного сайта. Пусть включает тот, у кого работает.
            disabled: vec![Source::AniLib.id().into()],
            parallel: 2,
            proxy: None,
            autoplay: true,
            volume: 100.0,
        }
    }
}

impl Settings {
    pub(crate) fn checked(mut self) -> Result<Self> {
        if !self.library.is_absolute() {
            return Err(Error::Settings("укажите полный путь к папке библиотеки"));
        }
        self.parallel = self.parallel.clamp(1, 6);
        self.volume = self.volume.clamp(0.0, 100.0);
        self.proxy = self.proxy.map(|proxy| proxy.trim().to_owned()).filter(|proxy| !proxy.is_empty());
        Ok(self)
    }
}
