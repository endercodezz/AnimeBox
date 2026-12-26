use serde::Deserialize;
use std::collections::HashMap;

use crate::{Error, Http, Result, Video, VideoKind, http::json};

#[derive(Deserialize)]
struct Answer {
    qualities: HashMap<String, Option<String>>,
}

pub async fn extract(http: &Http, url: &str) -> Result<Vec<Video>> {
    let id =
        url.split('?').next().and_then(|url| url.rsplit('/').next()).ok_or(Error::Parse("адрес Aksor"))?;
    let request = http
        .get(&format!("https://player.aksor.tv/api/video/{id}"))
        .header("Referer", "https://old.yummyani.me/");
    Ok(videos(json::<Answer>(request, "видео Aksor").await?))
}

fn videos(answer: Answer) -> Vec<Video> {
    let mut videos: Vec<_> = answer
        .qualities
        .into_iter()
        .filter_map(|(name, url)| {
            let quality = match name.as_str() {
                "q4k" => 2160,
                "q2k" => 1440,
                name => name.strip_prefix('q')?.parse().ok()?,
            };
            let url = url?;
            let kind = match url.split('?').next()?.rsplit('.').next()? {
                "mpd" => VideoKind::Dash,
                "m3u8" => VideoKind::Hls,
                _ => VideoKind::Mp4,
            };
            Some(Video::new(kind, quality, url).header("Referer", "https://player.aksor.tv/"))
        })
        .collect();
    videos.sort_by_key(|video| std::cmp::Reverse(video.quality));
    videos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualities() {
        let body = r#"{"qualities":{"q360":null,"q1080":"https://a/1080.mpd","q2k":"https://a/2k.mp4"}}"#;
        let list = videos(serde_json::from_str(body).unwrap());
        assert_eq!((list[0].quality, list[0].kind), (1440, VideoKind::Mp4));
        assert_eq!((list[1].quality, list[1].kind), (1080, VideoKind::Dash));
    }
}
