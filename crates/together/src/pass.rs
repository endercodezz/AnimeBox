//! Пропуск на сервер. Владелец сервера раздаёт его друзьям файлом `.animebox` или той же строкой в сообщении.
//!
//! В пропуске адрес и секрет. Из секрета получаются два ключа: для входа и для шифрования. Сервер хранит только первый,
//! а второй из него не вывести, поэтому ни имён, ни чата сервер прочитать не может.

use base64::{Engine, prelude::BASE64_STANDARD_NO_PAD};
use sha2::{Digest, Sha256};

use crate::{Address, Seal, clean_code, random_code};

/// Расширение файла с пропуском.
pub const EXTENSION: &str = "animebox";
/// 130 случайных бит: не подобрать, даже подслушав ответ на вопрос сервера.
const SECRET: usize = 26;
const PREFIX: &str = "animebox:";

pub struct Pass {
    pub address: Address,
    secret: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BadPass;

impl std::fmt::Display for BadPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("это не пропуск AnimeBox или он неполный: попросите у владельца сервера файл .animebox")
    }
}

impl std::error::Error for BadPass {}

impl Pass {
    /// Новый пропуск. `None`, если система не дала случайных чисел.
    pub fn random(address: Address) -> Option<Self> {
        Some(Self { address, secret: random_code(SECRET)? })
    }

    pub fn parse(text: &str) -> Result<Self, BadPass> {
        let text = text.trim_start_matches('\u{feff}').trim();
        let (address, secret) =
            text.strip_prefix(PREFIX).and_then(|rest| rest.rsplit_once('/')).ok_or(BadPass)?;
        let address = Address::parse(address).map_err(|_| BadPass)?;
        let secret = clean_code(secret);
        if secret.len() == SECRET { Ok(Self { address, secret }) } else { Err(BadPass) }
    }

    /// Содержимое файла.
    pub fn text(&self) -> String {
        format!("{PREFIX}{}/{}", self.address.text(), self.secret)
    }

    /// Ключ входа: его же хранит сервер.
    pub fn entry(&self) -> String {
        BASE64_STANDARD_NO_PAD.encode(self.derive(b"animebox-entry-1"))
    }

    pub fn seal(&self) -> Seal {
        Seal::new(&self.derive(b"animebox-seal-1"))
    }

    /// Секрет случайный, поэтому медленное хеширование, как для паролей, не нужно.
    fn derive(&self, purpose: &[u8]) -> [u8; 32] {
        Sha256::new().chain_update(purpose).chain_update(&self.secret).finalize().into()
    }
}

/// Похоже ли это на ключ входа из файла сервера.
pub fn is_entry(key: &str) -> bool {
    BASE64_STANDARD_NO_PAD.decode(key).is_ok_and(|key| key.len() == 32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    #[test]
    fn file_leads_to_the_same_server() {
        for address in ["anime.example.org", "http://a.org:7733", "https://203.0.113.5", "[2001:db8::1]:9000"]
        {
            let pass = Pass::random(Address::parse(address).unwrap()).unwrap();
            let friend = Pass::parse(&format!("\u{feff}{}\r\n", pass.text())).unwrap();
            assert_eq!((friend.address.url(), friend.entry()), (pass.address.url(), pass.entry()));
            let sealed = pass.seal().close(Kind::Chat, "привет").unwrap();
            assert_eq!(friend.seal().open(Kind::Chat, &sealed).as_deref(), Some("привет"));
        }
    }

    #[test]
    fn broken_file_is_refused() {
        let good = Pass::random(Address::parse("a.org").unwrap()).unwrap();
        let cut = &good.text()[..30];
        for wrong in ["", "a.org", "animebox:a.org/", "animebox:/ABCDEFGHJKLMNPQRSTUVWXYZ23", cut] {
            assert!(Pass::parse(wrong).is_err(), "{wrong}");
        }
        assert!(is_entry(&good.entry()) && !is_entry("") && !is_entry(&good.text()));
    }
}
