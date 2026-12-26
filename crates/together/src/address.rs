//! Адрес сервера в том виде, в каком его пишут люди: домен, IP или ссылка.

use std::net::IpAddr;

use crate::{PATH, PORT};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// Без шифрования порт указан всегда.
    pub host: String,
    pub secure: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BadAddress;

impl std::fmt::Display for BadAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("адрес сервера не похож ни на домен, ни на IP")
    }
}

impl std::error::Error for BadAddress {}

impl Address {
    /// У домена без порта ждём шифрование. У IP и у домена с портом — нет: сертификат для них обычно не делают.
    /// Своё решение можно указать явно: `https://…` или `http://…`.
    pub fn parse(text: &str) -> Result<Self, BadAddress> {
        let text = text.trim();
        let (scheme, rest) =
            text.split_once("://").map_or((None, text), |(scheme, rest)| (Some(scheme), rest));
        let host = rest.split_once('/').map_or(rest, |(host, _)| host);
        let (name, port) = split_port(host).ok_or(BadAddress)?;
        let bare = name.trim_start_matches('[').trim_end_matches(']');
        let is_ip = bare.parse::<IpAddr>().is_ok();
        let is_domain = !name.is_empty()
            && name.split('.').all(|part| !part.is_empty() && !part.starts_with('-') && !part.ends_with('-'))
            && name.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-')
            // «Привет» — не адрес, а `localhost` — адрес.
            && (name.contains('.') || port.is_some() || name == "localhost");
        if !is_ip && !is_domain {
            return Err(BadAddress);
        }
        let secure = match scheme.map(str::to_ascii_lowercase).as_deref() {
            Some("https" | "wss") => true,
            Some("http" | "ws") => false,
            Some(_) => return Err(BadAddress),
            None => !is_ip && name != "localhost" && port.is_none_or(|port| port == 443),
        };
        let mut host = host.to_lowercase();
        if !secure && port.is_none() {
            host = format!("{host}:{}", if scheme.is_some() { 80 } else { PORT });
        }
        Ok(Self { host, secure })
    }

    pub fn url(&self) -> String {
        format!("{}://{}{PATH}", if self.secure { "wss" } else { "ws" }, self.host)
    }

    /// То, что попадёт в пропуск. Схема нужна, только если без неё его программа решит иначе.
    pub fn text(&self) -> String {
        let usual = Self::parse(&self.host).is_ok_and(|usual| usual.secure == self.secure);
        let scheme = match (usual, self.secure) {
            (true, _) => "",
            (false, true) => "https://",
            (false, false) => "http://",
        };
        format!("{scheme}{}", self.host)
    }
}

/// `None`, если порт указан неправильно.
fn split_port(host: &str) -> Option<(&str, Option<u16>)> {
    // У IPv6 двоеточия есть и в самом адресе, поэтому с портом он пишется в скобках.
    if host.ends_with(']') || (host.matches(':').count() > 1 && !host.starts_with('[')) {
        return host.starts_with('[').then_some((host, None));
    }
    match host.rsplit_once(':') {
        Some((name, port)) => Some((name, Some(port.parse().ok().filter(|port| *port > 0)?))),
        None => Some((host, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> String {
        Address::parse(text).unwrap().url()
    }

    #[test]
    fn people_write_addresses_differently() {
        assert_eq!(url("anime.example.org"), "wss://anime.example.org/room");
        assert_eq!(url(" https://Anime.Example.org/ "), "wss://anime.example.org/room");
        assert_eq!(url("http://anime.example.org"), "ws://anime.example.org:80/room");
        assert_eq!(url("anime.example.org:8000"), "ws://anime.example.org:8000/room");
        assert_eq!(url("203.0.113.5"), "ws://203.0.113.5:7733/room");
        assert_eq!(url("203.0.113.5:80"), "ws://203.0.113.5:80/room");
        assert_eq!(url("localhost"), "ws://localhost:7733/room");
        assert_eq!(url("[2001:db8::1]:9000"), "ws://[2001:db8::1]:9000/room");
        for wrong in
            ["", "привет", "ftp://a.org", "a.org:99999", "a b.org", "user@a.org", "2001:db8::1", "-a.org"]
        {
            assert!(Address::parse(wrong).is_err(), "{wrong}");
        }
    }
}
