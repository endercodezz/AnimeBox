//! csst.online. Из России не открывается.

use regex::Regex;

use crate::{Error, Http, Result, Video, VideoKind, http::text};

pub async fn extract(http: &Http, url: &str) -> Result<Vec<Video>> {
    parse(&text(http.get(url)).await?)
}

/// `[1080p]https://…/video.mp4,[720p]https://…`: качества перечислены от лучшего к худшему или наоборот.
fn parse(page: &str) -> Result<Vec<Video>> {
    let links = Regex::new(r#"\[(\d{3,4})p\](https?://[^\s"'\[]+?\.mp4)"#).expect("выражение задано в коде");
    let mut videos: Vec<_> = links
        .captures_iter(page)
        .filter_map(|link| Some(Video::new(VideoKind::Mp4, link[1].parse().ok()?, &link[2])))
        .collect();
    if videos.is_empty() {
        return Err(Error::Parse("ссылки CSST"));
    }
    videos.sort_by_key(|video| std::cmp::Reverse(video.quality));
    videos.dedup_by_key(|video| video.quality);
    Ok(videos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        let page = r#"file:"[360p]https://www.secvideo1.online/a_360p.mp4,[1080p]https://secvideo1.online/a.mp4",
            poster:"x", other:"[360p]https://www.secvideo1.online/trailer.mp4""#;
        let videos = parse(page).unwrap();
        assert_eq!(videos.iter().map(|video| video.quality).collect::<Vec<_>>(), [1080, 360]);
        assert_eq!(videos[1].url, "https://www.secvideo1.online/a_360p.mp4");
        assert!(matches!(parse("<html></html>"), Err(Error::Parse(_))));
    }
}
