use super::capture;
use crate::{Error, Http, Result, Video, VideoKind, http::text};

pub async fn extract(http: &Http, url: &str) -> Result<Vec<Video>> {
    parse(&text(http.get(url)).await?, url)
}

fn parse(page: &str, url: &str) -> Result<Vec<Video>> {
    let path = capture(page, r#""(/v/[^"]+?\.mp4)""#).ok_or(Error::Parse("ссылка Sibnet"))?;
    let video = Video::new(VideoKind::Mp4, 480, format!("https://video.sibnet.ru{path}"));
    Ok(vec![video.header("Referer", url)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link() {
        let videos =
            parse(r#"player.src([{src: "/v/abc/1.mp4", type: "video/mp4"}])"#, "https://video.sibnet.ru/1")
                .unwrap();
        assert_eq!(videos[0].url, "https://video.sibnet.ru/v/abc/1.mp4");
        assert!(matches!(parse("", ""), Err(Error::Parse(_))));
    }
}
