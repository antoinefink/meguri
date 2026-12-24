// SPDX-License-Identifier: MIT
//! P-256 for `crate::passkey`, from the native server's existing AWS-LC. The
//! Worker supplies the same two functions from a pure Rust implementation.
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1, ParsedPublicKey};

/// An uncompressed SEC1 point on the curve.
pub(crate) fn valid_key(point: &[u8; 65]) -> bool {
    ParsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, point).is_ok()
}
/// A DER signature over the SHA-256 of `message`.
pub(crate) fn verify(point: &[u8; 65], message: &[u8], signature: &[u8]) -> bool {
    ParsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, point)
        .is_ok_and(|key| key.verify_sig(message, signature).is_ok())
}
#[cfg(test)]
pub(crate) fn test_key() -> ([u8; 65], impl Fn(&[u8]) -> Vec<u8>) {
    use aws_lc_rs::{rand::SystemRandom, signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair}};
    let pair = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
    let point = pair.public_key().as_ref().try_into().unwrap();
    (point, move |message: &[u8]| pair.sign(&SystemRandom::new(), message).unwrap().as_ref().to_vec())
}
