use std::{net::IpAddr, time::Duration};

use reqwest::{RequestBuilder, Response, Url, redirect};
use serde::de::DeserializeOwned;

use crate::{Error, Result};

/// Один на поиск ссылок, просмотр и загрузку: часть ссылок привязана к User-Agent.
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/139.0.0.0 Safari/537.36";

#[derive(Clone)]
pub struct Http {
    client: reqwest::Client,
}

impl Http {
    pub fn new(proxy: Option<&str>) -> Result<Self> {
        let mut builder = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(20))
            .redirect(redirect::Policy::custom(|attempt| {
                if attempt.previous().len() > 5 || !is_public(attempt.url()) {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
            .no_proxy();
        if let Some(proxy) = proxy.filter(|proxy| !proxy.trim().is_empty()) {
            builder = builder.proxy(reqwest::Proxy::all(proxy.trim()).map_err(|_| Error::Proxy)?);
        }
        Ok(Self { client: builder.build().map_err(|_| Error::Proxy)? })
    }

    pub fn get(&self, url: &str) -> RequestBuilder {
        self.client.get(url)
    }

    pub(crate) fn post(&self, url: &str) -> RequestBuilder {
        self.client.post(url)
    }
}

/// Отправляет запрос. Повтор один и только если не удалось соединиться.
pub(crate) async fn send(request: RequestBuilder) -> Result<Response> {
    let request = request.timeout(Duration::from_secs(25));
    let retry = request.try_clone();
    match (request.send().await, retry) {
        (Err(error), Some(retry)) if error.is_connect() => Ok(retry.send().await?),
        (result, _) => Ok(result?),
    }
}

pub(crate) fn check(status: u16) -> Result<()> {
    match status {
        200..=299 => Ok(()),
        404 | 410 => Err(Error::NotFound),
        401 | 403 | 429 | 451 => Err(Error::Blocked(status)),
        _ => Err(Error::Http(status)),
    }
}

pub(crate) async fn text(request: RequestBuilder) -> Result<String> {
    let response = send(request).await?;
    check(response.status().as_u16())?;
    Ok(response.text().await?)
}

pub(crate) async fn json<T: DeserializeOwned>(request: RequestBuilder, what: &'static str) -> Result<T> {
    parse_json(&text(request).await?, what)
}

pub(crate) fn parse_json<T: DeserializeOwned>(body: &str, what: &'static str) -> Result<T> {
    serde_json::from_str(body).map_err(|_| Error::Parse(what))
}

/// `//host/path` → `https://host/path`.
pub(crate) fn absolute(url: &str) -> String {
    if url.starts_with("//") { format!("https:{url}") } else { url.to_owned() }
}

/// `%2F` → `/`. Неверные последовательности остаются как есть.
pub fn percent_decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = tail.get(..2).filter(|_| *first == b'%').and_then(|hex| std::str::from_utf8(hex).ok());
        let byte = code.and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(byte.unwrap_or(*first));
        rest = if byte.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

/// Ссылки приходят с чужих сайтов: в локальную сеть и к файлам они вести не должны.
pub fn is_public_url(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| is_public(&url))
}

fn is_public(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast())
        }
        Ok(IpAddr::V6(ip)) => {
            !(ip.is_loopback() || ip.is_unspecified() || ip.is_unique_local() || ip.is_unicast_link_local())
                && ip.to_ipv4_mapped().is_none()
        }
        Err(_) => host != "localhost" && !host.ends_with(".localhost") && !host.ends_with(".local"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_allowed() {
        for url in ["https://cache.libria.fun/a.m3u8", "http://8.8.8.8/a.mp4"] {
            assert!(is_public_url(url), "{url}");
        }
        for url in [
            "http://127.0.0.1/a",
            "http://localhost:80/",
            "http://192.168.0.1/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "file:///etc/passwd",
            "ftp://example.com/",
            "не ссылка",
        ] {
            assert!(!is_public_url(url), "{url}");
        }
    }

    #[test]
    fn refusal_is_not_an_empty_result() {
        assert!(matches!(check(403), Err(Error::Blocked(403))));
        assert!(matches!(check(404), Err(Error::NotFound)));
        assert!(matches!(check(502), Err(Error::Http(502))));
    }
}
