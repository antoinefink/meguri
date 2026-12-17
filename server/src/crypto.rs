// SPDX-License-Identifier: MIT
use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
pub use crate::credential::{digest, bearer, same_digest, username, new_password, verify};
pub(crate) use crate::credential::valid_phc_shape;
pub fn random_token() -> Result<String> {
    let mut bytes=[0;32];
    getrandom::fill(&mut bytes).map_err(|_|Error::new("internal_error"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
pub fn hash(value:&str) -> Result<String> {
    let mut salt=[0;16];
    getrandom::fill(&mut salt).map_err(|_|Error::new("internal_error"))?;
    crate::credential::hash_with_salt(value,&salt)
}
#[cfg(test)]
mod tests {
    use super::*;
    use argon2::{PasswordHash, PasswordHasher};
    use crate::credential::argon;

    // Public synthetic fixture captured by the executed 0.5.3 characterization.
    // Password and salt are test data, never an account credential.
    const LEGACY_PASSWORD: &str = "compatibility-password-2026";
    const LEGACY_SALT: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    const LEGACY_PHC: &str = "$argon2id$v=19$m=19456,t=2,p=1$AAECAwQFBgcICQoLDA0ODw$krbozlfmG/YbBoj1y9KHSlgK7HHNhVNfzFmZ8bEcWH4";

    fn assert_contract(phc: &str) -> [u8; 16] {
        let stored = PasswordHash::new(phc).expect("valid PHC");
        assert_eq!(stored.algorithm.as_str(), "argon2id");
        assert_eq!(stored.version, Some(19));
        assert_eq!(stored.params.get_decimal("m"), Some(19456));
        assert_eq!(stored.params.get_decimal("t"), Some(2));
        assert_eq!(stored.params.get_decimal("p"), Some(1));
        let decoded_salt: &[u8] = stored.salt.as_ref().expect("stored salt").as_ref();
        assert_eq!(decoded_salt.len(), 16);
        assert_eq!(stored.hash.as_ref().expect("stored output").len(), 32);
        decoded_salt.try_into().expect("16-byte salt")
    }

    #[test]
    fn argon2_legacy_phc_compatibility() {
        assert!(verify(LEGACY_PASSWORD, LEGACY_PHC));
        assert!(!verify("another-synthetic-password", LEGACY_PHC));
        assert_eq!(assert_contract(LEGACY_PHC), LEGACY_SALT);

        let current: PasswordHash = argon()
            .hash_password_with_salt(LEGACY_PASSWORD.as_bytes(), &LEGACY_SALT)
            .expect("hash synthetic legacy inputs");
        assert_eq!(current.to_string(), LEGACY_PHC);
    }

    #[test]
    fn generated_phc_preserves_contract() {
        let phc = hash(LEGACY_PASSWORD).expect("hash with OS-random salt");
        assert_contract(&phc);
        assert!(verify(LEGACY_PASSWORD, &phc));
        assert!(!verify("another-synthetic-password", &phc));
    }
}
