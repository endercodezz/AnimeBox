//! Ключ входа. По сети он не передаётся: участник отвечает на случайный вопрос так, как может только знающий ключ.

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

/// Случайный вопрос сервера, новый для каждого соединения.
pub type Question = [u8; 16];

/// `host` — имя, по которому подключались. Из-за него чужой сервер не может переслать ответ настоящему.
fn mac(key: &str, question: &Question, host: &str) -> Option<Hmac<Sha256>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key.trim().as_bytes()).ok()?;
    mac.update(b"animebox-room-1");
    mac.update(question);
    mac.update(host_name(host).as_bytes());
    Some(mac)
}

pub fn prove(key: &str, question: &Question, host: &str) -> Vec<u8> {
    mac(key, question, host).map(|mac| mac.finalize().into_bytes().to_vec()).unwrap_or_default()
}

/// Сравнение занимает одинаковое время, чтобы ключ нельзя было подобрать по задержке.
pub fn check(key: &str, question: &Question, host: &str, proof: &[u8]) -> bool {
    mac(key, question, host).is_some_and(|mac| mac.verify_slice(proof).is_ok())
}

/// Без порта: веб-сервер перед нашим его обычно отбрасывает.
fn host_name(host: &str) -> String {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.ends_with(']') => name,
        _ => host,
    };
    name.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_fits_only_its_question_and_server() {
        let proof = prove("секрет", &[1; 16], "anime.example.org");
        assert!(check(" секрет\n", &[1; 16], "Anime.example.org:443", &proof));
        assert!(!check("другой", &[1; 16], "anime.example.org", &proof));
        assert!(!check("секрет", &[2; 16], "anime.example.org", &proof));
        assert!(!check("секрет", &[1; 16], "evil.example.org", &proof));
        assert!(!check("секрет", &[1; 16], "anime.example.org", &[]));
        assert_eq!((host_name("[::1]:7733"), host_name("[::1]")), ("[::1]".into(), "[::1]".into()));
    }
}
