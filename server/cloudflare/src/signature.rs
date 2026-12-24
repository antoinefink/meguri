// SPDX-License-Identifier: MIT
//! P-256 for `crate::passkey`. The native server supplies the same functions
//! from AWS-LC, which does not build for this target.
use p256::ecdsa::{DerSignature, VerifyingKey, signature::Verifier};

/// An uncompressed SEC1 point on the curve.
pub(crate) fn valid_key(point: &[u8; 65]) -> bool {
    VerifyingKey::from_sec1_bytes(point).is_ok()
}
/// A DER signature over the SHA-256 of `message`.
pub(crate) fn verify(point: &[u8; 65], message: &[u8], signature: &[u8]) -> bool {
    let (Ok(key), Ok(signature)) = (
        VerifyingKey::from_sec1_bytes(point),
        DerSignature::from_bytes(signature),
    ) else {
        return false;
    };
    key.verify(message, &signature).is_ok()
}
#[cfg(test)]
pub(crate) fn test_key() -> ([u8; 65], impl Fn(&[u8]) -> Vec<u8>) {
    use p256::ecdsa::{SigningKey, signature::Signer};
    let key = SigningKey::from_slice(&crate::files::random::<32>()).unwrap();
    let point = key.verifying_key().to_sec1_point(false);
    let point = point.as_bytes().try_into().unwrap();
    (point, move |message: &[u8]| {
        let signature: DerSignature = key.sign(message);
        signature.as_bytes().to_vec()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(value: &str) -> Vec<u8> {
        (0..value.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&value[i..i + 2], 16).unwrap())
            .collect()
    }
    /// RFC 6979 A.2.5, P-256 with SHA-256 over "sample".
    #[test]
    fn matches_a_published_signature_and_refuses_changes() {
        let point: [u8; 65] = hex(concat!(
            "04",
            "60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
            "7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299"
        ))
        .try_into()
        .unwrap();
        let signature = hex(concat!(
            "3046022100",
            "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716",
            "022100",
            "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8"
        ));
        assert!(valid_key(&point));
        assert!(verify(&point, b"sample", &signature));
        assert!(!verify(&point, b"simple", &signature));
        assert!(!verify(&point, b"sample", &signature[..71]));
        assert!(!verify(&point, b"sample", &[&signature[..], &[0]].concat()));
        assert!(!verify(&point, b"sample", b""));
        let mut off_curve = point;
        off_curve[64] ^= 1;
        assert!(!valid_key(&off_curve));
        assert!(!verify(&off_curve, b"sample", &signature));
        let mut hybrid = point;
        hybrid[0] = 0x07;
        assert!(!valid_key(&hybrid));
        assert!(!valid_key(&[0; 65]));
    }
}
