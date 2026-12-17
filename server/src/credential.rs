// SPDX-License-Identifier: MIT
//! Credential policy shared by native and Wasm; entropy is caller supplied.
use crate::{Error, Result};
use argon2::{Algorithm, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier, Version};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
pub fn digest(value: &[u8]) -> [u8; 32] {
    Sha256::digest(value).into()
}
pub fn bearer(value: &str) -> Result<[u8; 32]> {
    let bytes = URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| Error::new("capability_invalid"))?;
    if bytes.len() != 32 || URL_SAFE_NO_PAD.encode(&bytes) != value {
        return Err(Error::new("capability_invalid"));
    }
    Ok(digest(value.as_bytes()))
}
pub fn same_digest(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}
pub fn username(value: &str) -> Result<String> {
    let v = value
        .trim_matches(|c: char| c.is_ascii_whitespace())
        .to_ascii_lowercase();
    if !(3..=64).contains(&v.len())
        || !v.as_bytes()[0].is_ascii_alphanumeric()
        || !v
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
    {
        return Err(Error::field("username"));
    }
    Ok(v)
}
pub fn new_password(value: &str) -> Result<()> {
    if !(12..=1024).contains(&value.len()) || value.contains('\0') {
        Err(Error::field("password"))
    } else {
        Ok(())
    }
}
pub(crate) fn argon() -> Argon2<'static> {
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(19456, 2, 1, Some(32)).expect("fixed Argon2 parameters"),
    )
}
pub fn hash_with_salt(value: &str, salt: &[u8;16]) -> Result<String> {
    let phc: PasswordHash = argon().hash_password_with_salt(value.as_bytes(), salt)
        .map_err(|_|Error::new("internal_error"))?;
    Ok(phc.to_string())
}
/// Parse the supported stored credential shape without doing password work.
/// Retains the existing hash policy; startup must never run Argon2.
fn supported_phc(h: &PasswordHash) -> bool {
    h.algorithm.as_str() == "argon2id"
        && h.version == Some(19)
        && h.params.get_decimal("m") == Some(19456)
        && h.params.get_decimal("t") == Some(2)
        && h.params.get_decimal("p") == Some(1)
        && h.salt.as_ref().is_some_and(|s| s.len() == 16)
        && h.hash.as_ref().is_some_and(|d| d.len() == 32)
}
pub(crate) fn valid_phc_shape(phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| supported_phc(&h))
}
pub fn verify(value: &str, phc: &str) -> bool {
    PasswordHash::new(phc)
        .is_ok_and(|h| supported_phc(&h) && argon().verify_password(value.as_bytes(), &h).is_ok())
}
