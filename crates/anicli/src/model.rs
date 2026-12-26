use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    AnimeGo,
    AniLiberty,
    AnimeVost,
    Yummy,
    AniLib,
    DreamCast,
    SameBand,
}

impl Source {
    pub const ALL: [Self; 7] = [
        Self::AnimeGo,
        Self::Yummy,
        Self::AniLiberty,
        Self::AnimeVost,
        Self::DreamCast,
        Self::SameBand,
        Self::AniLib,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::AnimeGo => "animego",
            Self::AniLiberty => "aniliberty",
            Self::AnimeVost => "animevost",
            Self::Yummy => "yummy",
            Self::AniLib => "anilib",
            Self::DreamCast => "dreamcast",
            Self::SameBand => "sameband",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::AnimeGo => "AnimeGO",
            Self::AniLiberty => "AniLiberty",
            Self::AnimeVost => "AnimeVost",
            Self::Yummy => "Yummy Anime",
            Self::AniLib => "AniLib",
            Self::DreamCast => "Dream Cast",
            Self::SameBand => "SameBand",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.id() == id)
    }
}

/// Подборка с главной страницы сайта.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shelf {
    pub name: String,
    pub items: Vec<ShelfItem>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShelfItem {
    #[serde(flatten)]
    pub hit: Hit,
    /// Последняя вышедшая серия.
    pub episode: Option<f64>,
    pub description: Option<String>,
}

/// Строка в результатах поиска.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    /// Чего достаточно, чтобы открыть тайтл позже: путь или номер на сайте.
    pub key: String,
    pub title: String,
    pub original: Option<String>,
    pub poster: Option<String>,
    pub year: Option<u16>,
    pub kind: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Title {
    pub title: String,
    pub original: Option<String>,
    pub poster: Option<String>,
    pub year: Option<u16>,
    pub description: String,
    pub genres: Vec<String>,
    pub episodes: Vec<Episode>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Episode {
    /// Бывает дробным: 12.5 — отдельная серия.
    pub number: f64,
    pub name: Option<String>,
    /// Номер серии на сайте, если плееры нужно запросить отдельно.
    pub key: String,
    /// Плееры, известные сразу.
    pub players: Vec<Player>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub voice: String,
    pub host: String,
    pub link: Link,
    pub opening: Option<Segment>,
    pub ending: Option<Segment>,
}

/// Отрезок серии в секундах.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Link {
    Embed(String),
    Direct(Vec<Video>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoKind {
    Hls,
    Mp4,
    Dash,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Video {
    pub url: String,
    pub kind: VideoKind,
    /// Высота кадра.
    pub quality: u32,
    pub headers: Vec<(String, String)>,
}

impl Video {
    pub(crate) fn new(kind: VideoKind, quality: u32, url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            kind,
            quality,
            headers: vec![("User-Agent".into(), crate::USER_AGENT.into())],
        }
    }

    pub(crate) fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}
