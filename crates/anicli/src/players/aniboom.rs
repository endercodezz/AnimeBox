use scraper::{Html, Selector};
use serde_json::Value;

use crate::{Error, Http, Result, Video, VideoKind, http::text};

pub async fn extract(http: &Http, url: &str) -> Result<Vec<Video>> {
    parse(&text(http.get(url).header("Referer", "https://animego.me/")).await?)
}

fn parse(page: &str) -> Result<Vec<Video>> {
    let selector = Selector::parse("#video[data-parameters]").expect("селектор задан в коде");
    let html = Html::parse_document(page);
    let parameters = html
        .select(&selector)
        .next()
        .and_then(|element| element.attr("data-parameters"))
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .ok_or(Error::Parse("параметры Aniboom"))?;
    // HLS ставим первым: его умеем докачивать, и mpv играет его без особенностей.
    let mut videos: Vec<Video> = Vec::new();
    for key in ["hls", "dash"] {
        let Some(url) = nested_src(&parameters[key]) else {
            continue;
        };
        // В поле dash иногда лежит та же ссылка на m3u8.
        let kind = if url.contains(".mpd") { VideoKind::Dash } else { VideoKind::Hls };
        if videos.iter().any(|video| video.url == url) {
            continue;
        }
        videos.push(
            Video::new(kind, 1080, url)
                // Сервер проверяет заголовки и с другим языком отдаёт медленнее.
                .header("Referer", "https://aniboom.one/")
                .header("Origin", "https://aniboom.one")
                .header("Accept-Language", "ru-RU"),
        );
    }
    Ok(videos)
}

/// Значение — строка, внутри которой снова JSON.
fn nested_src(value: &Value) -> Option<String> {
    let inner: Value = match value {
        Value::String(text) => serde_json::from_str(text).ok()?,
        other => other.clone(),
    };
    inner["src"].as_str().filter(|src| !src.is_empty()).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(hls: &str, dash: &str) -> String {
        format!(
            r#"<div id="video" data-parameters="{{&quot;hls&quot;:{hls},&quot;dash&quot;:{dash}}}"></div>"#
        )
    }

    fn source(url: &str) -> String {
        format!(r#"&quot;{{\&quot;src\&quot;:\&quot;{url}\&quot;}}&quot;"#)
    }

    #[test]
    fn both_formats() {
        let videos = parse(&page(&source("https://a.b/m.m3u8"), &source("https://a.b/m.mpd"))).unwrap();
        assert_eq!(videos.iter().map(|v| v.kind).collect::<Vec<_>>(), [VideoKind::Hls, VideoKind::Dash]);
        assert!(videos[0].headers.contains(&("Referer".into(), "https://aniboom.one/".into())));
    }

    #[test]
    fn one_format_or_the_same_link_twice() {
        assert_eq!(parse(&page("null", &source("https://a.b/m.mpd"))).unwrap().len(), 1);
        assert_eq!(
            parse(&page(&source("https://a.b/m.m3u8"), &source("https://a.b/m.m3u8"))).unwrap().len(),
            1
        );
        assert!(matches!(parse("<html></html>"), Err(Error::Parse(_))));
    }
}
