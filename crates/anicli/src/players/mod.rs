//! Плееры: по адресу страницы плеера находят прямые ссылки на видео.

mod aksor;
mod aniboom;
mod csst;
mod cvh;
mod kodik;
mod sibnet;

use reqwest::Url;

use crate::{Error, Http, Result, Video};
pub(crate) use kodik::KodikPaths;

/// Короткое имя плеера; по нему выбирается порядок и считаются сбои.
pub(crate) fn host_label(url: &str) -> String {
    if url.contains("/cdn-iframe/") || cvh::is_yummy(url) {
        return "cvh".into();
    }
    if kodik::matches(url) {
        return "kodik".into();
    }
    let host = Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default();
    for name in ["kodik", "aniboom", "sibnet", "aksor", "csst"] {
        if host.contains(name) {
            return name.into();
        }
    }
    host.trim_start_matches("www.").to_owned()
}

pub(crate) async fn extract(http: &Http, kodik: &KodikPaths, url: &str) -> Result<Vec<Video>> {
    if !crate::is_public_url(url) {
        return Err(Error::Unsupported("с неверной ссылкой".into()));
    }
    match host_label(url).as_str() {
        "kodik" => kodik::extract(http, kodik, url).await,
        "aniboom" => aniboom::extract(http, url).await,
        "cvh" => cvh::extract(http, url).await,
        "aksor" => aksor::extract(http, url).await,
        "csst" => csst::extract(http, url).await,
        "sibnet" => sibnet::extract(http, url).await,
        other => Err(Error::Unsupported(other.to_owned())),
    }
}

/// Первая группа выражения.
pub(crate) fn capture<'a>(text: &'a str, pattern: &str) -> Option<&'a str> {
    let regex = regex::Regex::new(pattern).expect("выражение задано в коде");
    Some(regex.captures(text)?.get(1)?.as_str())
}

#[cfg(test)]
mod tests {
    use super::host_label;

    #[test]
    fn labels() {
        for (url, label) in [
            ("https://kodikplayer.com/seria/169879/f697/720p?a=1", "kodik"),
            ("https://unknown.club/serial/64218/890744b3/720p", "kodik"),
            ("https://aniboom.one/embed/x", "aniboom"),
            ("https://animego.me/cdn-iframe/1/1/2?dubbing=A", "cvh"),
            ("https://ru.yummyani.me/iframeCVH.html?anime_id=1", "cvh"),
            ("https://player.aksor.tv/video/1", "aksor"),
            ("https://video.sibnet.ru/shell.php?videoid=1", "sibnet"),
            ("https://csst.online/embed/123", "csst"),
            ("https://www.example.com/a", "example.com"),
        ] {
            assert_eq!(host_label(url), label);
        }
    }
}
