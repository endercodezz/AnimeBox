//! Пропуск на сервер. Владелец сервера раздаёт его друзьям файлом `.animebox` или той же строкой в сообщении.
//!
//! В пропуске адрес и секрет. Из секрета получаются два ключа: для входа и для шифрования. Сервер хранит только первый,
//! а второй из него не вывести, поэтому ни имён, ни чата сервер прочитать не может.
//!
//! Сам файл зашифрован паролем: без пароля в нём не видно даже адреса.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine, prelude::BASE64_STANDARD_NO_PAD};
use sha2::{Digest, Sha256};

use crate::{Address, Kind, Seal, clean_code, random_code};

/// Расширение файла с пропуском.
pub const EXTENSION: &str = "animebox";
/// 130 случайных бит: не подобрать, даже подслушав ответ на вопрос сервера.
const SECRET: usize = 26;
const PREFIX: &str = "animebox:";
/// Файл начинается с версии и случайных байтов. Подписи нет: снаружи это просто набор знаков.
const HEAD: usize = 18;
const VERSION: u8 = 1;
/// Свой пароль короче этого слишком легко подобрать.
pub const MIN_PASSWORD: usize = 10;

pub struct Pass {
    pub address: Address,
    secret: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BadPass {
    File,
    Password,
}

impl std::fmt::Display for BadPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::File => {
                "это не пропуск AnimeBox или он неполный: попросите у владельца сервера файл .animebox"
            }
            Self::Password => "пароль не подошёл или файл повреждён",
        })
    }
}

impl std::error::Error for BadPass {}

impl Pass {
    /// Новый пропуск. `None`, если система не дала случайных чисел.
    pub fn random(address: Address) -> Option<Self> {
        Some(Self { address, secret: random_code(SECRET)? })
    }

    /// Из открытой строки. Такая хранится только в настройках программы.
    pub fn parse(text: &str) -> Result<Self, BadPass> {
        let text = text.trim_start_matches('\u{feff}').trim();
        let (address, secret) =
            text.strip_prefix(PREFIX).and_then(|rest| rest.rsplit_once('/')).ok_or(BadPass::File)?;
        let address = Address::parse(address).map_err(|_| BadPass::File)?;
        let secret = clean_code(secret);
        if secret.len() == SECRET { Ok(Self { address, secret }) } else { Err(BadPass::File) }
    }

    pub fn text(&self) -> String {
        format!("{PREFIX}{}/{}", self.address.text(), self.secret)
    }

    /// Содержимое файла. `None`, если система не дала случайных чисел или памяти. Считается долго.
    pub fn lock(&self, password: &str) -> Option<String> {
        let mut head = [0; HEAD];
        getrandom::fill(&mut head).ok()?;
        head[0] = VERSION;
        // Длина начала делится на три, поэтому вместе получается одна сплошная строка base64.
        let sealed = password_seal(password, &head)?.close(Kind::Pass, &self.text())?;
        Some(BASE64_STANDARD_NO_PAD.encode(head) + &sealed)
    }

    /// Обратное к `lock`. Считается долго: в async-потоке вызывать нельзя.
    pub fn unlock(file: &str, password: &str) -> Result<Self, BadPass> {
        let file = file.trim_start_matches('\u{feff}').trim();
        let (head, sealed) = file.split_at_checked(HEAD / 3 * 4).ok_or(BadPass::File)?;
        let head = BASE64_STANDARD_NO_PAD.decode(head).map_err(|_| BadPass::File)?;
        if head.first() != Some(&VERSION) {
            return Err(BadPass::File);
        }
        let text = password_seal(password, &head).and_then(|seal| seal.open(Kind::Pass, sealed));
        Self::parse(&text.ok_or(BadPass::Password)?)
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

/// Пароль, который удобно продиктовать: строчные буквы и цифры, 60 случайных бит.
pub fn new_password() -> Option<String> {
    let code = random_code(12)?.to_ascii_lowercase();
    Some(format!("{}-{}-{}", &code[..4], &code[4..8], &code[8..]))
}

/// Медленно и с большим расходом памяти, чтобы пароль к украденному файлу было дорого подбирать.
fn password_seal(password: &str, salt: &[u8]) -> Option<Seal> {
    let mut key = [0; 32];
    let params = Params::new(64 * 1024, 3, 1, Some(key.len())).ok()?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    argon.hash_password_into(password.trim().as_bytes(), salt, &mut key).ok()?;
    Some(Seal::new(&key))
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
    fn file_opens_only_with_its_password() {
        let pass = Pass::random(Address::parse("anime.example.org").unwrap()).unwrap();
        let password = new_password().unwrap();
        let file = pass.lock(&password).unwrap();
        for hidden in ["anime.example.org", &pass.secret, &pass.entry()] {
            assert!(!file.contains(hidden));
        }
        let opened = Pass::unlock(&format!("\u{feff}{file}\r\n"), &format!(" {password} ")).unwrap();
        assert_eq!(opened.text(), pass.text());
        assert_eq!(Pass::unlock(&file, "другой-пароль").err(), Some(BadPass::Password));
        assert_eq!(Pass::unlock(&file[..file.len() - 4], &password).err(), Some(BadPass::Password));
        assert_eq!(Pass::unlock(&pass.text(), &password).err(), Some(BadPass::File), "открытая строка");
        assert_ne!(file, pass.lock(&password).unwrap());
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
