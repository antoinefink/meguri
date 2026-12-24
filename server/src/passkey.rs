// SPDX-License-Identifier: MIT
//! Passkey and app sign-in code policy (meguri-sync-web W13), shared by the
//! native server and the Worker. Entropy, clocks, storage and the curve
//! arithmetic (`crate::signature`) are supplied by each of them.
use crate::{Error, Result, credential, signature};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;

pub(crate) const RP_NAME: &str = "Meguri";
pub(crate) const CHALLENGE_SECONDS: i64 = 600;
pub(crate) const VERIFIED_SECONDS: i64 = 600;
pub(crate) const APP_CODE_SECONDS: i64 = 600;
pub(crate) const MAX_PASSKEYS: i64 = 20;
/// A wall clock may step back a little between issue and use.
const CLOCK_SKEW_SECONDS: i64 = 60;

/// The relying party ID of an exact `https://host[:port]` origin. Browsers
/// refuse IP addresses, so those servers offer no passkeys.
pub(crate) fn rp_id(origin: &str) -> Option<&str> {
    let authority = origin.strip_prefix("https://")?;
    if authority.starts_with('[') {
        return None;
    }
    let host = authority.split(':').next()?;
    (!host.is_empty() && host.parse::<std::net::Ipv4Addr>().is_err()).then_some(host)
}

fn hmac(key: &[u8; 32], message: &[u8]) -> [u8; 32] {
    let pad = |byte: u8| {
        let mut block = [byte; 64];
        for (b, k) in block.iter_mut().zip(key) {
            *b ^= k;
        }
        block
    };
    let inner = credential::digest(&[&pad(0x36)[..], message].concat());
    credential::digest(&[&pad(0x5c)[..], &inner[..]].concat())
}

/// What one ceremony is for. A response counts only for the same purpose.
pub(crate) enum Purpose<'a> {
    Login,
    Claim { kind: &'a str, capability: &'a [u8; 32], username: &'a str, account: &'a str },
    Register { account: &'a str, generation: i64, session: &'a [u8; 32] },
    Verify { account: &'a str, generation: i64, session: &'a [u8; 32] },
}
impl Purpose<'_> {
    fn encode(&self) -> Vec<u8> {
        let generation;
        let fields: Vec<&[u8]> = match self {
            Self::Login => vec![b"login"],
            Self::Claim { kind, capability, username, account } =>
                vec![b"claim", kind.as_bytes(), &capability[..], username.as_bytes(), account.as_bytes()],
            Self::Register { account, generation: g, session } => {
                generation = g.to_be_bytes();
                vec![b"register", account.as_bytes(), &generation, &session[..]]
            }
            Self::Verify { account, generation: g, session } => {
                generation = g.to_be_bytes();
                vec![b"verify", account.as_bytes(), &generation, &session[..]]
            }
        };
        let mut out = Vec::new();
        for field in fields {
            out.extend_from_slice(&(field.len() as u64).to_be_bytes());
            out.extend_from_slice(field);
        }
        out
    }
}

/// An authentic, live challenge. The caller records it as used when it accepts
/// the ceremony, and may forget it once `expires` has passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Challenge {
    pub nonce: [u8; 16],
    pub expires: i64,
}
fn challenge_mac(key: &[u8; 32], head: &[u8], purpose: &Purpose) -> [u8; 32] {
    hmac(key, &[head, &purpose.encode()].concat())
}
pub(crate) fn challenge(key: &[u8; 32], nonce: [u8; 16], now: i64, purpose: &Purpose) -> String {
    let mut bytes = [&nonce[..], &now.to_be_bytes()].concat();
    let mac = challenge_mac(key, &bytes, purpose);
    bytes.extend_from_slice(&mac);
    URL_SAFE_NO_PAD.encode(bytes)
}
fn open_challenge(key: &[u8; 32], value: &str, now: i64, purpose: &Purpose) -> Option<Challenge> {
    let bytes = URL_SAFE_NO_PAD.decode(value).ok()?;
    if bytes.len() != 56 {
        return None;
    }
    let (head, mac) = bytes.split_at(24);
    if !credential::same_digest(mac, &challenge_mac(key, head, purpose)) {
        return None;
    }
    let issued = i64::from_be_bytes(head[16..].try_into().ok()?);
    let expires = issued.checked_add(CHALLENGE_SECONDS)?;
    (now < expires && issued <= now.saturating_add(CLOCK_SKEW_SECONDS))
        .then(|| Challenge { nonce: head[..16].try_into().expect("16 bytes"), expires })
}

/// What the server expects of a response: its own origin and secret.
pub(crate) struct Expected<'a> {
    pub origin: &'a str,
    pub key: &'a [u8; 32],
    pub now: i64,
    pub purpose: Purpose<'a>,
}

#[derive(Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(rename = "crossOrigin")]
    cross_origin: Option<bool>,
}
fn client_data(bytes: &[u8], kind: &str, expected: &Expected) -> Option<Challenge> {
    let data: ClientData = serde_json::from_slice(bytes).ok()?;
    if data.kind != kind || data.origin != expected.origin || data.cross_origin == Some(true) {
        return None;
    }
    open_challenge(expected.key, &data.challenge, expected.now, &expected.purpose)
}

const USER_PRESENT: u8 = 0x01;
const USER_VERIFIED: u8 = 0x04;
const BACKUP_ELIGIBLE: u8 = 0x08;
const BACKED_UP: u8 = 0x10;
const ATTESTED: u8 = 0x40;
const EXTENDED: u8 = 0x80;
struct AuthenticatorData<'a> {
    flags: u8,
    counter: u32,
    rest: &'a [u8],
}
fn authenticator_data<'a>(bytes: &'a [u8], origin: &str) -> Option<AuthenticatorData<'a>> {
    let (head, rest) = bytes.split_at_checked(37)?;
    let flags = head[32];
    let present = USER_PRESENT | USER_VERIFIED;
    if head[..32] != credential::digest(rp_id(origin)?.as_bytes())
        || flags & present != present
        || (flags & BACKED_UP != 0 && flags & BACKUP_ELIGIBLE == 0)
    {
        return None;
    }
    Some(AuthenticatorData { flags, counter: u32::from_be_bytes(head[33..].try_into().ok()?), rest })
}
/// The canonical CTAP2 encoding of an ES256 key has exactly one form:
/// {1: 2, 3: -7, -1: 1, -2: x, -3: y}. Returns the uncompressed point.
fn es256_key(cose: &[u8]) -> Option<([u8; 65], &[u8])> {
    let rest = cose.strip_prefix(&[0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20])?;
    let (x, rest) = rest.split_at_checked(32)?;
    let (y, rest) = rest.strip_prefix(&[0x22, 0x58, 0x20])?.split_at_checked(32)?;
    let mut point = [0x04; 65];
    point[1..33].copy_from_slice(x);
    point[33..].copy_from_slice(y);
    Some((point, rest))
}

/// Request members, as `PublicKeyCredential` gives them, in unpadded base64url.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    /// Only setup and invitation claims, whose account has no session yet.
    pub(crate) account_id: Option<String>,
    pub(crate) name: String,
    pub(crate) client_data: String,
    pub(crate) authenticator_data: String,
    pub(crate) transports: Vec<String>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assertion {
    pub(crate) id: String,
    pub(crate) client_data: String,
    pub(crate) authenticator_data: String,
    pub(crate) signature: String,
    pub(crate) user_handle: String,
}

/// A credential read from a registration, before its challenge is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NewPasskey {
    pub name: String,
    pub credential: Vec<u8>,
    pub key: [u8; 65],
    pub counter: u32,
    pub eligible: bool,
    pub transports: String,
}
fn invalid() -> Error {
    Error::new("passkey_invalid")
}
pub(crate) fn passkey_name(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 64 || value.chars().any(char::is_control) {
        return Err(Error::field("name"));
    }
    Ok(value.to_owned())
}
fn transports(values: &[String]) -> Result<String> {
    if values.len() > 8 {
        return Err(Error::new("invalid_request"));
    }
    let known: Vec<_> = ["ble", "hybrid", "internal", "nfc", "smart-card", "usb"]
        .into_iter().filter(|known| values.iter().any(|value| value == known)).collect();
    Ok(known.join(","))
}
/// Unpadded base64url of a stored credential's transports, for browser hints.
pub(crate) fn transport_list(stored: &str) -> Vec<&str> {
    stored.split(',').filter(|value| !value.is_empty()).collect()
}
impl Registration {
    /// The credential itself. `verify` must accept the ceremony before it is
    /// stored; a resumed claim only compares it with its reservation.
    pub(crate) fn credential(&self, origin: &str) -> Result<NewPasskey> {
        let name = passkey_name(&self.name)?;
        let transports = transports(&self.transports)?;
        let bytes = URL_SAFE_NO_PAD.decode(&self.authenticator_data).map_err(|_| invalid())?;
        let parse = || {
            let data = authenticator_data(&bytes, origin)?;
            if data.flags & ATTESTED == 0 {
                return None;
            }
            // The authenticator model (16 bytes) is not evaluated.
            let (length, rest) = data.rest.get(16..)?.split_at_checked(2)?;
            let length = usize::from(u16::from_be_bytes(length.try_into().ok()?));
            if !(16..=1023).contains(&length) {
                return None;
            }
            let (credential, rest) = rest.split_at_checked(length)?;
            let (key, rest) = es256_key(rest)?;
            if rest.is_empty() == (data.flags & EXTENDED != 0) || !signature::valid_key(&key) {
                return None;
            }
            Some((credential.to_vec(), key, data.counter, data.flags & BACKUP_ELIGIBLE != 0))
        };
        let (credential, key, counter, eligible) = parse().ok_or_else(invalid)?;
        Ok(NewPasskey { name, credential, key, counter, eligible, transports })
    }
    pub(crate) fn verify(&self, expected: &Expected) -> Result<Challenge> {
        let bytes = URL_SAFE_NO_PAD.decode(&self.client_data).map_err(|_| invalid())?;
        client_data(&bytes, "webauthn.create", expected).ok_or_else(invalid)
    }
}
/// The password stand-in of a claim made with a passkey. Only a repeat of the
/// same registration for the same capability derives it again, which lets W5's
/// reservation proof work unchanged. No password check ever accepts it.
pub(crate) fn claim_secret(token: &str, passkey: &NewPasskey) -> String {
    let key = credential::digest(token.as_bytes());
    let message = [b"meguri passkey claim".as_slice(), &passkey.key, &passkey.credential].concat();
    URL_SAFE_NO_PAD.encode(hmac(&key, &message))
}

pub(crate) struct StoredPasskey {
    pub account: String,
    pub key: [u8; 65],
    pub counter: u32,
    pub eligible: bool,
}
fn denied() -> Error {
    Error::new("authentication_failed")
}
impl Assertion {
    pub(crate) fn credential(&self) -> Result<Vec<u8>> {
        URL_SAFE_NO_PAD.decode(&self.id).ok()
            .filter(|id| (16..=1023).contains(&id.len())).ok_or_else(denied)
    }
    /// Returns the used challenge and the counter to store.
    pub(crate) fn verify(&self, expected: &Expected, stored: &StoredPasskey) -> Result<(Challenge, u32)> {
        let check = || {
            let client = URL_SAFE_NO_PAD.decode(&self.client_data).ok()?;
            let challenge = client_data(&client, "webauthn.get", expected)?;
            let authenticator = URL_SAFE_NO_PAD.decode(&self.authenticator_data).ok()?;
            let data = authenticator_data(&authenticator, expected.origin)?;
            let signature = URL_SAFE_NO_PAD.decode(&self.signature).ok()?;
            let signed = [&authenticator[..], &credential::digest(&client)].concat();
            let counted = data.counter == 0 && stored.counter == 0 || data.counter > stored.counter;
            (self.user_handle == stored.account
                && (data.flags & BACKUP_ELIGIBLE != 0) == stored.eligible
                && counted
                && signature::verify(&stored.key, &signed, &signature))
                .then_some((challenge, data.counter))
        };
        check().ok_or_else(denied)
    }
}

/// Crockford's base32 alphabet: no I, L, O or U.
const SYMBOLS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Four groups of five symbols, five bits each.
pub(crate) fn app_code(random: &[u8; 20]) -> String {
    let symbols: Vec<u8> = random.iter().map(|byte| SYMBOLS[usize::from(byte & 31)]).collect();
    symbols.chunks(5).map(|group| std::str::from_utf8(group).expect("ASCII"))
        .collect::<Vec<_>>().join("-")
}
/// The digest of a typed code, or nothing when it cannot be one.
pub(crate) fn app_code_digest(typed: &str) -> Option<[u8; 32]> {
    let mut code = String::with_capacity(20);
    for c in typed.chars().filter(|c| !matches!(c, ' ' | '-')) {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if code.len() == 20 || !c.is_ascii() || !SYMBOLS.contains(&(c as u8)) {
            return None;
        }
        code.push(c);
    }
    (code.len() == 20).then(|| credential::digest(format!("meguri app code {code}").as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://sync.example.test:8443";
    const KEY: [u8; 32] = [7; 32];
    const NOW: i64 = 1_800_000_000;
    const ACCOUNT: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn b64(bytes: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }
    fn expected(purpose: Purpose<'_>, now: i64) -> Expected<'_> {
        Expected { origin: ORIGIN, key: &KEY, now, purpose }
    }
    fn client(kind: &str, challenge: &str, origin: &str, extra: &str) -> String {
        b64(format!(r#"{{"type":"{kind}","challenge":"{challenge}","origin":"{origin}"{extra}}}"#).as_bytes())
    }
    fn head(host: &str, flags: u8, counter: u32) -> Vec<u8> {
        [&credential::digest(host.as_bytes())[..], &[flags], &counter.to_be_bytes()].concat()
    }
    fn cose(point: &[u8; 65]) -> Vec<u8> {
        [&[0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 0x20][..], &point[1..33], &[0x22, 0x58, 0x20], &point[33..]].concat()
    }
    fn attested(flags: u8, id: &[u8], cose: &[u8]) -> Vec<u8> {
        [&head("sync.example.test", flags, 0)[..], &[0; 16], &(id.len() as u16).to_be_bytes(), id, cose].concat()
    }
    fn registration(authenticator: &[u8], client_data: String) -> Registration {
        Registration { account_id: None, name: " Laptop ".into(), client_data,
            authenticator_data: b64(authenticator),
            transports: vec!["internal".into(), "future".into(), "hybrid".into(), "internal".into()] }
    }

    #[test]
    fn rp_id_is_the_origin_host_and_never_an_address() {
        assert_eq!(rp_id(ORIGIN), Some("sync.example.test"));
        assert_eq!(rp_id("https://localhost"), Some("localhost"));
        for origin in ["https://127.0.0.1", "https://192.0.2.4:8443", "https://[2001:db8::1]", "http://example.test", "https://"] {
            assert_eq!(rp_id(origin), None, "{origin}");
        }
    }
    #[test]
    fn hmac_matches_rfc_4231() {
        let mut key = [0; 32];
        key[..4].copy_from_slice(b"Jefe");
        let hex: String = hmac(&key, b"what do ya want for nothing?").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    }
    #[test]
    fn challenges_are_bound_to_their_purpose_secret_and_time() {
        let session = [1; 32];
        let purpose = || Purpose::Verify { account: ACCOUNT, generation: 3, session: &session };
        let value = challenge(&KEY, [9; 16], NOW, &purpose());
        let opened = open_challenge(&KEY, &value, NOW, &purpose()).unwrap();
        assert_eq!(opened, Challenge { nonce: [9; 16], expires: NOW + 600 });
        assert!(open_challenge(&KEY, &value, NOW + 599, &purpose()).is_some());
        assert!(open_challenge(&KEY, &value, NOW - 60, &purpose()).is_some());
        assert!(open_challenge(&KEY, &value, NOW + 600, &purpose()).is_none());
        assert!(open_challenge(&KEY, &value, NOW - 61, &purpose()).is_none());
        assert!(open_challenge(&[8; 32], &value, NOW, &purpose()).is_none());
        let other = [2; 32];
        for wrong in [
            Purpose::Login,
            Purpose::Register { account: ACCOUNT, generation: 3, session: &session },
            Purpose::Verify { account: ACCOUNT, generation: 4, session: &session },
            Purpose::Verify { account: ACCOUNT, generation: 3, session: &other },
            Purpose::Verify { account: "B", generation: 3, session: &session },
        ] {
            assert!(open_challenge(&KEY, &value, NOW, &wrong).is_none());
        }
        for i in 0..56 {
            let mut bytes = URL_SAFE_NO_PAD.decode(&value).unwrap();
            bytes[i] ^= 1;
            assert!(open_challenge(&KEY, &b64(&bytes), NOW, &purpose()).is_none());
        }
        assert!(open_challenge(&KEY, "", NOW, &purpose()).is_none());
        // Adjacent fields cannot trade bytes.
        let claim = |kind, username| Purpose::Claim { kind, capability: &session, username, account: ACCOUNT }.encode();
        assert_ne!(claim("setup", "abc"), claim("setu", "pabc"));
    }
    #[test]
    fn registrations_accept_only_verified_es256_credentials_of_this_site() {
        let (point, _) = signature::test_key();
        let (id, cose) = ([5; 32], cose(&point));
        let good = attested(0x5d, &id, &cose);
        let passkey = registration(&good, String::new()).credential(ORIGIN).unwrap();
        assert_eq!(passkey, NewPasskey { name: "Laptop".into(), credential: id.to_vec(), key: point,
            counter: 0, eligible: true, transports: "hybrid,internal".into() });
        assert_eq!(transport_list(&passkey.transports), ["hybrid", "internal"]);
        assert!(transport_list("").is_empty());
        let extended = [&attested(0xdd, &id, &cose)[..], &[0xa0]].concat();
        assert!(registration(&extended, String::new()).credential(ORIGIN).is_ok());
        let mut off_curve = cose.clone();
        *off_curve.last_mut().unwrap() ^= 1;
        let mut rs256 = cose.clone();
        rs256[4] = 0x27;
        for (name, bytes) in [
            ("not present", attested(0x5c, &id, &cose)),
            ("not verified", attested(0x59, &id, &cose)),
            ("backed up but not eligible", attested(0x55, &id, &cose)),
            ("no credential", attested(0x1d, &id, &cose)),
            ("short credential", attested(0x5d, &id[..15], &cose)),
            ("trailing bytes", [&good[..], &[0]].concat()),
            ("missing extensions", attested(0xdd, &id, &cose)),
            ("truncated", good[..good.len() - 1].to_vec()),
            ("header only", good[..37].to_vec()),
            ("empty", vec![]),
            ("off curve", attested(0x5d, &id, &off_curve)),
            ("other algorithm", attested(0x5d, &id, &rs256)),
            ("other site", [&head("example.test", 0x5d, 0)[..], &good[37..]].concat()),
        ] {
            assert_eq!(registration(&bytes, String::new()).credential(ORIGIN).unwrap_err().code, "passkey_invalid", "{name}");
        }
        let session = [1; 32];
        let purpose = || Purpose::Register { account: ACCOUNT, generation: 1, session: &session };
        let value = challenge(&KEY, [9; 16], NOW, &purpose());
        let verify = |client_data| registration(&good, client_data).verify(&expected(purpose(), NOW)).map(|c| c.nonce);
        assert_eq!(verify(client("webauthn.create", &value, ORIGIN, r#","crossOrigin":false,"other":[1]"#)).unwrap(), [9; 16]);
        for (name, data) in [
            ("sign-in type", client("webauthn.get", &value, ORIGIN, "")),
            ("other origin", client("webauthn.create", &value, "https://sync.example.test", "")),
            ("embedded", client("webauthn.create", &value, ORIGIN, r#","crossOrigin":true"#)),
            ("other challenge", client("webauthn.create", "AAAA", ORIGIN, "")),
            ("repeated member", client("webauthn.create", &value, ORIGIN, r#","type":"webauthn.create""#)),
            ("not JSON", b64(b"{")),
            ("not base64", "=".into()),
        ] {
            assert_eq!(verify(data).unwrap_err().code, "passkey_invalid", "{name}");
        }
    }
    #[test]
    fn assertions_need_every_check_and_fail_alike() {
        let (point, sign) = signature::test_key();
        let (other, _) = signature::test_key();
        let value = challenge(&KEY, [9; 16], NOW, &Purpose::Login);
        let assertion = |flags: u8, counter: u32, client_data: String, host: &str| {
            let authenticator = head(host, flags, counter);
            let signed = [&authenticator[..], &credential::digest(&URL_SAFE_NO_PAD.decode(&client_data).unwrap())].concat();
            Assertion { id: b64(&[5; 32]), signature: b64(&sign(&signed)), client_data,
                authenticator_data: b64(&authenticator), user_handle: ACCOUNT.into() }
        };
        let get = || client("webauthn.get", &value, ORIGIN, "");
        let host = "sync.example.test";
        let stored = |key, counter, eligible| StoredPasskey { account: ACCOUNT.into(), key, counter, eligible };
        let run = |a: &Assertion, s: &StoredPasskey| a.verify(&expected(Purpose::Login, NOW), s).map(|v| v.1).map_err(|e| e.code);
        let synced = assertion(0x1d, 0, get(), host);
        assert_eq!(run(&synced, &stored(point, 0, true)), Ok(0));
        let counting = assertion(0x05, 6, get(), host);
        assert_eq!(run(&counting, &stored(point, 5, false)), Ok(6));
        let mut foreign = synced.clone();
        foreign.user_handle = b64(&[1; 32]);
        let mut altered = synced.clone();
        altered.signature = b64(&[0x30, 0]);
        for (name, a, s) in [
            ("repeated counter", &counting, stored(point, 6, false)),
            ("counter back to zero", &assertion(0x05, 0, get(), host), stored(point, 6, false)),
            ("eligibility changed", &synced, stored(point, 0, false)),
            ("other key", &synced, stored(other, 0, true)),
            ("other account", &foreign, stored(point, 0, true)),
            ("bad signature", &altered, stored(point, 0, true)),
            ("not verified", &assertion(0x19, 0, get(), host), stored(point, 0, true)),
            ("not present", &assertion(0x1c, 0, get(), host), stored(point, 0, true)),
            ("other site", &assertion(0x1d, 0, get(), "example.test"), stored(point, 0, true)),
            ("registration type", &assertion(0x1d, 0, client("webauthn.create", &value, ORIGIN, ""), host), stored(point, 0, true)),
            ("other origin", &assertion(0x1d, 0, client("webauthn.get", &value, "https://evil.test", ""), host), stored(point, 0, true)),
        ] {
            assert_eq!(run(a, &s), Err("authentication_failed"), "{name}");
        }
        assert_eq!(synced.verify(&expected(Purpose::Login, NOW + 600), &stored(point, 0, true)).unwrap_err().code, "authentication_failed");
        assert!(synced.credential().is_ok());
        for id in ["", "AAAA", "="] {
            assert_eq!(Assertion { id: id.into(), ..synced.clone() }.credential().unwrap_err().code, "authentication_failed");
        }
    }
    #[test]
    fn a_claim_secret_repeats_only_for_the_same_registration_and_capability() {
        let (point, _) = signature::test_key();
        let passkey = registration(&attested(0x5d, &[5; 32], &cose(&point)), String::new()).credential(ORIGIN).unwrap();
        let secret = claim_secret("token", &passkey);
        assert_eq!(secret, claim_secret("token", &NewPasskey { name: "Other".into(), ..passkey.clone() }));
        assert_ne!(secret, claim_secret("other", &passkey));
        assert_ne!(secret, claim_secret("token", &NewPasskey { credential: vec![6; 32], ..passkey }));
    }
    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(passkey_name(" Büro 鍵 ").unwrap(), "Büro 鍵");
        assert!(passkey_name(&"鍵".repeat(64)).is_ok());
        for name in ["", "  ", "a\nb", "a\u{7f}", &"a".repeat(65)] {
            assert_eq!(passkey_name(name).unwrap_err().field, Some("name"));
        }
    }
    #[test]
    fn app_codes_are_read_as_people_type_them() {
        let code = app_code(&std::array::from_fn(|i| i as u8 + 224));
        assert_eq!(code, "01234-56789-ABCDE-FGHJK");
        let digest = app_code_digest(&code).unwrap();
        for typed in ["0123456789abcdefghjk", " o i234 56789-ABCDE FGHJK ", "OL23456789ABCDEFGHJK"] {
            assert_eq!(app_code_digest(typed), Some(digest), "{typed}");
        }
        for typed in ["", "0123456789ABCDEFGHJ", "0123456789ABCDEFGHJKM", "0123456789ABCDEFGHJU", "0123456789ABCDEFGHJ鍵"] {
            assert_eq!(app_code_digest(typed), None, "{typed}");
        }
        assert_ne!(app_code_digest("1123456789ABCDEFGHJK"), Some(digest));
    }
}
