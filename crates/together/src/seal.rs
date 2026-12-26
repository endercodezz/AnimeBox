//! Сквозное шифрование. Имена, чат и то, что смотрят, видят только участники: сервер пересылает их, не читая.
//!
//! Ключ получается из пропуска, и у сервера его нет.

use base64::{Engine, prelude::BASE64_STANDARD_NO_PAD};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};

/// Без похожих друг на друга знаков. Ровно 32, поэтому остаток от деления не портит случайность.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const NONCE: usize = 24;

/// `None`, если система не дала случайных чисел.
pub fn random_code(length: usize) -> Option<String> {
    let mut bytes = vec![0; length];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| char::from(ALPHABET[usize::from(*byte) % ALPHABET.len()])).collect())
}

/// Что зашифровано: чат нельзя выдать за имя или за серию.
#[derive(Clone, Copy)]
pub enum Kind {
    /// Пропуск в файле.
    Pass,
    /// Название лобби.
    Title,
    Name,
    Media,
    Chat,
}

impl Kind {
    fn mark(self) -> &'static [u8] {
        match self {
            Self::Pass => b"pass",
            Self::Title => b"title",
            Self::Name => b"name",
            Self::Media => b"media",
            Self::Chat => b"chat",
        }
    }
}

pub struct Seal(XChaCha20Poly1305);

impl Seal {
    pub fn new(key: &[u8; 32]) -> Self {
        Self(XChaCha20Poly1305::new(&(*key).into()))
    }

    pub fn close(&self, kind: Kind, text: &str) -> Option<String> {
        let mut nonce = [0; NONCE];
        getrandom::fill(&mut nonce).ok()?;
        let payload = Payload { msg: text.as_bytes(), aad: kind.mark() };
        let mut sealed = nonce.to_vec();
        sealed.extend(self.0.encrypt(&XNonce::from(nonce), payload).ok()?);
        Some(BASE64_STANDARD_NO_PAD.encode(sealed))
    }

    /// `None`, если текст подделан или зашифрован другим ключом.
    pub fn open(&self, kind: Kind, sealed: &str) -> Option<String> {
        let sealed = BASE64_STANDARD_NO_PAD.decode(sealed).ok()?;
        let (nonce, text) = sealed.split_first_chunk::<NONCE>()?;
        let payload = Payload { msg: text, aad: kind.mark() };
        String::from_utf8(self.0.decrypt(&XNonce::from(*nonce), payload).ok()?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_invited_can_read() {
        let seal = Seal::new(&[1; 32]);
        let sealed = seal.close(Kind::Chat, "привет, братан").unwrap();
        let friend = Seal::new(&[1; 32]);
        assert_eq!(friend.open(Kind::Chat, &sealed).as_deref(), Some("привет, братан"));
        assert!(friend.open(Kind::Name, &sealed).is_none(), "чат не выдать за имя");
        assert!(Seal::new(&[2; 32]).open(Kind::Chat, &sealed).is_none());
        assert_ne!(sealed, seal.close(Kind::Chat, "привет, братан").unwrap(), "повторы не видны");
        let mut forged = sealed.into_bytes();
        forged[40] = if forged[40] == b'A' { b'B' } else { b'A' };
        assert!(friend.open(Kind::Chat, &String::from_utf8(forged).unwrap()).is_none());
        assert!(friend.open(Kind::Chat, "").is_none());
    }
}
