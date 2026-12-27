//! Как хозяин передаёт ключ лобби тому, кого впустил, чтобы его не прочитал никто в сети.

use animebox_together::{Kind, Seal};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::{Error, Result};

/// Гость просит впустить.
#[derive(Serialize, Deserialize)]
pub(crate) struct Request {
    pub name: String,
    pub key: [u8; 32],
}

/// Ответ хозяина. Внутри `sealed` — `Invitation`.
#[derive(Serialize, Deserialize)]
pub(crate) struct Reply {
    pub key: [u8; 32],
    pub sealed: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Invitation {
    /// Пропуск. Адрес в нём гость заменяет на тот, по которому нашёл хозяина.
    pub pass: String,
    /// Начало всех ссылок на серии.
    pub token: String,
}

/// Одноразовая пара ключей.
pub(crate) struct Pair(StaticSecret);

impl Pair {
    pub fn random() -> Result<Self> {
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(|_| Error::NoRandom)?;
        Ok(Self(secret.into()))
    }

    pub fn public(&self) -> [u8; 32] {
        PublicKey::from(&self.0).to_bytes()
    }

    /// Общий у двоих: каждый считает его из своего ключа и чужого открытого.
    fn seal(&self, other: [u8; 32], guest: &[u8; 32], host: &[u8; 32]) -> Seal {
        let shared = self.0.diffie_hellman(&other.into());
        let key = Sha256::new().chain_update(b"animebox-lan-1").chain_update(shared.as_bytes());
        Seal::new(&key.chain_update(guest).chain_update(host).finalize().into())
    }
}

impl Invitation {
    pub fn close(&self, guest: [u8; 32]) -> Result<Reply> {
        let pair = Pair::random()?;
        let key = pair.public();
        let text = serde_json::to_string(self).unwrap_or_default();
        let sealed = pair.seal(guest, &guest, &key).close(Kind::Pass, &text).ok_or(Error::NoRandom)?;
        Ok(Reply { key, sealed })
    }

    pub fn open(reply: &Reply, pair: &Pair) -> Option<Self> {
        let seal = pair.seal(reply.key, &pair.public(), &reply.key);
        serde_json::from_str(&seal.open(Kind::Pass, &reply.sealed)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_guest_reads_the_invitation() {
        let guest = Pair::random().unwrap();
        let invitation = Invitation { pass: "animebox:секрет".into(), token: "ABC".into() };
        let reply = invitation.close(guest.public()).unwrap();
        assert!(!reply.sealed.contains("ABC"));
        assert_eq!(Invitation::open(&reply, &guest).unwrap().pass, invitation.pass);
        assert!(Invitation::open(&reply, &Pair::random().unwrap()).is_none());
    }
}
