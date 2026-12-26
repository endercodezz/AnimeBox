use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use regex::Regex;
use reqwest::Url;
use serde::Deserialize;

use super::capture;
use crate::{
    Error, Http, Result, Video, VideoKind,
    http::{absolute, check, parse_json, send, text},
};

/// Адрес API зашит в скрипт плеера и иногда меняется, поэтому помним его для каждого зеркала.
#[derive(Clone, Default)]
pub struct KodikPaths(Arc<Mutex<HashMap<String, String>>>);

impl KodikPaths {
    fn get(&self, host: &str) -> Option<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).get(host).cloned()
    }

    fn set(&self, host: &str, path: &str) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(host.into(), path.into());
    }
}

/// Зеркал много, поэтому узнаём Kodik по виду пути, а не по домену.
pub fn matches(url: &str) -> bool {
    static SHAPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^https://(www\.)?[\w-]{3,32}\.\w{2,6}/(seria|serial|season|video|film)/\d+/\w+/\d{3,4}p")
            .expect("выражение задано в коде")
    });
    SHAPE.is_match(url)
}

pub async fn extract(http: &Http, paths: &KodikPaths, url: &str) -> Result<Vec<Video>> {
    let host = Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .ok_or(Error::Parse("адрес Kodik"))?;
    let response = send(http.get(url)).await?;
    let status = response.status().as_u16();
    let page = response.text().await?;
    if page.contains("Видео не найдено") {
        return Err(Error::NotFound);
    }
    check(status)?;
    let (script, payload) = parse_page(&page)?;
    let script = format!("https://{host}{script}");

    let mut fresh = false;
    let mut path = match paths.get(&host) {
        Some(path) => path,
        None => {
            fresh = true;
            parse_api_path(&text(http.get(&script)).await?)?
        }
    };
    loop {
        let request = http
            .post(&format!("https://{host}{path}"))
            .header("Origin", format!("https://{host}"))
            .header("Referer", url)
            .header("Accept", "application/json, text/javascript, */*; q=0.01")
            .form(&payload);
        let response = send(request).await?;
        let status = response.status().as_u16();
        let body = response.text().await?;
        if status == 200 {
            paths.set(&host, &path);
            return parse_links(&body);
        }
        if status == 500 && body.contains("Ошибка манифеста") {
            return Err(Error::Site("Kodik ещё не подготовил эту серию".into()));
        }
        if fresh {
            return Err(check(status).err().unwrap_or(Error::Http(status)));
        }
        // Запомненный адрес устарел: один раз берём новый.
        fresh = true;
        path = parse_api_path(&text(http.get(&script)).await?)?;
    }
}

fn parse_page(page: &str) -> Result<(String, Vec<(&'static str, String)>)> {
    let script = capture(page, r#"<script[^>]+src=["'](/assets/js/[^"']+)["']"#)
        .ok_or(Error::Parse("скрипт Kodik"))?;
    let mut payload = vec![
        ("bad_user", "false".to_owned()),
        ("cdn_is_working", "true".to_owned()),
        ("info", "{}".to_owned()),
    ];
    for (name, pattern) in [
        ("d", r#"var\s+domain\s*=\s*["'](.*?)["'];"#),
        ("d_sign", r#"var\s+d_sign\s*=\s*["'](.*?)["'];"#),
        ("pd", r#"var\s+pd\s*=\s*["'](.*?)["'];"#),
        ("pd_sign", r#"var\s+pd_sign\s*=\s*["'](.*?)["'];"#),
        ("ref", r#"var\s+ref\s*=\s*["'](.*?)["'];"#),
        ("ref_sign", r#"var\s+ref_sign\s*=\s*["'](.*?)["'];"#),
        ("type", r#"vInfo\.type\s*=\s*["'](.*?)["'];"#),
        ("hash", r#"vInfo\.hash\s*=\s*["'](.*?)["'];"#),
        ("id", r#"vInfo\.id\s*=\s*["'](.*?)["'];"#),
    ] {
        payload.push((name, capture(page, pattern).ok_or(Error::Parse(name))?.to_owned()));
    }
    Ok((script.to_owned(), payload))
}

fn parse_api_path(script: &str) -> Result<String> {
    capture(script, r#"\$\.ajax[^)]+atob\(["'](\w+=*)["']\)"#)
        .and_then(decode_base64)
        .filter(|path| path.starts_with('/'))
        .ok_or(Error::Parse("адрес API Kodik"))
}

#[derive(Deserialize)]
struct Answer {
    links: HashMap<String, Vec<Source>>,
}

#[derive(Deserialize)]
struct Source {
    src: String,
}

fn parse_links(body: &str) -> Result<Vec<Video>> {
    let answer: Answer = parse_json(body, "ссылки Kodik")?;
    let mut videos = Vec::new();
    for (quality, sources) in answer.links {
        let (Ok(quality), Some(source)) = (quality.parse(), sources.first()) else {
            continue;
        };
        let mut url = decode_link(&source.src).ok_or(Error::Parse("ссылка Kodik"))?;
        if quality == 720 {
            // Под ключом 720 сайт отдаёт ссылку на файл 480.
            url = url.replace("/480.mp4:", "/720.mp4:");
        }
        videos.push(Video::new(VideoKind::Hls, quality, url));
    }
    videos.sort_by_key(|video| std::cmp::Reverse(video.quality));
    Ok(videos)
}

fn decode_link(encoded: &str) -> Option<String> {
    if encoded.ends_with(".m3u8") {
        return Some(absolute(encoded));
    }
    let rotated: String = encoded
        .chars()
        .map(|c| match c {
            'A'..='Z' => ((c as u8 - b'A' + 18) % 26 + b'A') as char,
            'a'..='z' => ((c as u8 - b'a' + 18) % 26 + b'a') as char,
            other => other,
        })
        .collect();
    decode_base64(&rotated).map(|url| absolute(&url))
}

fn decode_base64(text: &str) -> Option<String> {
    String::from_utf8(STANDARD_NO_PAD.decode(text.trim_end_matches('=')).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_path_from_script() {
        let script = r#"foo();$.ajax({type:"POST",url:atob("L2Z0b3I="),cache:!1})"#;
        assert_eq!(parse_api_path(script).unwrap(), "/ftor");
        assert!(matches!(parse_api_path("пусто"), Err(Error::Parse(_))));
    }

    #[test]
    fn links_plain_and_encoded() {
        // «//cloud.example/480.mp4:hls:manifest.m3u8» в base64 со сдвигом букв на 8.
        let plain =
            base64::engine::general_purpose::STANDARD.encode("//cloud.example/480.mp4:hls:manifest.m3u8");
        let encoded: String = plain
            .chars()
            .map(|c| match c {
                'A'..='Z' => ((c as u8 - b'A' + 8) % 26 + b'A') as char,
                'a'..='z' => ((c as u8 - b'a' + 8) % 26 + b'a') as char,
                other => other,
            })
            .collect();
        let body =
            format!(r#"{{"links":{{"480":[{{"src":"//a.b/480.m3u8"}}],"720":[{{"src":"{encoded}"}}]}}}}"#);
        let videos = parse_links(&body).unwrap();
        assert_eq!(videos[0].url, "https://cloud.example/720.mp4:hls:manifest.m3u8");
        assert_eq!((videos[1].quality, videos[1].url.as_str()), (480, "https://a.b/480.m3u8"));
    }

    #[test]
    fn page_without_signature_is_an_error() {
        assert!(matches!(parse_page(r#"<script src="/assets/js/a.js">"#), Err(Error::Parse("d"))));
    }
}
