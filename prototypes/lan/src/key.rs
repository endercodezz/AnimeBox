//! Короткий код вместо файла с пропуском. Из него получается обычный пропуск, поэтому вход и шифрование чата прежние.

use animebox_together::{Address, Pass, clean_code};
use anyhow::{Context, anyhow};
use argon2::{Algorithm, Argon2, Params, Version};
use sha2::{Digest, Sha256};

const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Знаков в коде: около миллиарда вариантов.
pub const CODE: usize = 6;

/// Считается долго: подслушав вход, код пришлось бы подбирать годами.
pub fn pass(code: &str, salt: &str, address: &str) -> anyhow::Result<Pass> {
    let mut key = [0; 26];
    let params = Params::new(64 * 1024, 3, 1, Some(key.len())).map_err(|error| anyhow!("{error}"))?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(clean_code(code).as_bytes(), salt.as_bytes(), &mut key)
        .map_err(|error| anyhow!("{error}"))?;
    let secret: String = key.iter().map(|byte| char::from(ALPHABET[usize::from(byte % 32)])).collect();
    let address = Address::parse(address).context("адрес")?;
    Ok(Pass::parse(&format!("animebox:{}/{secret}", address.text()))?)
}

/// Часть ссылки на серию. Её знает только тот, кто знает код.
pub fn episode(pass: &Pass) -> String {
    let hash = Sha256::new().chain_update(b"animebox-episode-1").chain_update(pass.entry()).finalize();
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}
