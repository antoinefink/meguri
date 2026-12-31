// SPDX-License-Identifier: MIT
//! Applications that identify themselves (M19). Only an authorization request
//! reaches `oauth_document`; what it accepts is then bound to that request, its
//! code and its grant, and never fetched again.
use super::*;
use crate::{config::{OperatorClient, operator_clients::https}, egress};
use std::{collections::{BTreeMap, HashSet}, net::IpAddr, sync::{LazyLock, Mutex}, time::Duration};
use unicode_normalization::UnicodeNormalization;

const DOCUMENT_BYTES: usize = 5 * 1024;
const DOCUMENT_TIME: Duration = Duration::from_secs(5);
const DOCUMENT_SLOTS: usize = 4;
const NAME_CHARS: usize = 64;

/// The document arrived, or the request itself shows, that it cannot qualify.
fn refused() -> Error { Error::new("client_refused") }
/// Nothing usable was read. Never says why, which would describe the network.
fn unavailable() -> Error { Error::new("client_unavailable") }

fn host(url: &str) -> Option<String> {
    url::Url::parse(url).ok()?.host_str().map(str::to_owned)
}
pub(crate) fn builtin_host(url: &str) -> bool {
    let host = host(url);
    policy::CLIENTS.iter().any(|c| self::host(c.id) == host)
}
/// Shape only, also for stored bindings: later name rules must not make an
/// existing store unreadable.
pub(super) fn bound(id: &str, redirect: &str, name: &str) -> Result<OperatorClient> {
    let same_origin = || host(id).is_some() && host(id) == host(redirect);
    let path = || url::Url::parse(id).is_ok_and(|u| u.path() != "/");
    if !https(id) || !https(redirect) || id == redirect || !same_origin() || !path()
        || name.is_empty() || name.len() > 1024 { return Err(refused()); }
    Ok(OperatorClient { id:id.into(), redirect:redirect.into(), name:name.into() })
}
pub(super) fn client_host(id: &str) -> Result<String> { host(id).ok_or(Error::new("storage_unavailable")) }

#[derive(Deserialize)]
struct Document {
    client_id: String,
    redirect_uris: Vec<String>,
    client_name: Option<String>,
    token_endpoint_auth_method: Option<String>,
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
    grant_types: Option<Vec<String>>,
    response_types: Option<Vec<String>>,
    client_secret: Option<serde::de::IgnoredAny>,
    client_secret_expires_at: Option<serde::de::IgnoredAny>,
}
impl Document {
    /// Section 5 of the draft: the list decides, then the single member, and a
    /// document with neither describes a client without authentication.
    fn public(&self) -> bool {
        let (one, many) = (self.token_endpoint_auth_method.as_deref(), self.token_endpoint_auth_methods_supported.as_deref());
        if self.client_secret.is_some() || self.client_secret_expires_at.is_some()
            || many.unwrap_or(&[]).iter().map(String::as_str).chain(one).any(|m| m.starts_with("client_secret")) { return false; }
        match (one, many) {
            (one, Some(many)) => many.iter().any(|m| m == "none") && one.is_none_or(|m| many.iter().any(|v| v == m)),
            (Some(one), None) => one == "none",
            (None, None) => true,
        }
    }
}
/// The shown name, once the document qualifies for exactly this request.
fn accept(bytes: &[u8], id: &str, redirect: &str, operators: &[OperatorClient]) -> Result<String> {
    // Serde also reads a struct from an array of its members.
    if !bytes.trim_ascii_start().starts_with(b"{") { return Err(refused()); }
    let document: Document = serde_json::from_slice(bytes).map_err(|_| refused())?;
    let allows = |values: &Option<Vec<String>>, value: &str| values.as_ref().is_none_or(|v| v.iter().any(|v| v == value));
    if document.client_id != id || !document.redirect_uris.iter().any(|u| u == redirect) || !document.public()
        || !allows(&document.grant_types,"authorization_code") || !allows(&document.response_types,"code") { return Err(refused()); }
    let Some(name) = document.client_name.as_deref().and_then(shown) else { return client_host(id); };
    let plain = skeleton(&name);
    if policy::CLIENTS.iter().any(|c| plain.contains(&skeleton(c.name)))
        || operators.iter().map(|c| c.name.as_str()).any(|n| plain == skeleton(n)) { return Err(refused()); }
    Ok(name)
}
/// A name that can be shown as written and compared: Latin words of plain
/// letters, accents included, and words in Chinese, Japanese or Korean, joined
/// by a few marks that cannot end a sentence or a quotation. No other script,
/// because Greek, Cyrillic and others can spell a Latin name with their own
/// letters, or change the order in which words appear.
fn shown(name: &str) -> Option<String> {
    static WORDS: LazyLock<regex::Regex> = LazyLock::new(|| {
        let word = r"(?:[\p{Latin}0-9]+|[\p{Han}\p{Hiragana}\p{Katakana}ー\x{AC00}-\x{D7A3}0-9]+)";
        let mark = r"[ _&+'’()·・-]+";
        regex::Regex::new(&format!("^{word}(?:{mark}{word})*(?:{mark})?$")).expect("fixed pattern")
    });
    let name: String = name.trim().nfc().take(NAME_CHARS+1).collect();
    // In the first kind of word every character is Latin; one outside ASCII is
    // an ASCII letter with accents or in another width, or it is not shown.
    let latin = |c: char| c.nfkd().next().filter(char::is_ascii_alphabetic);
    let words = || name.split([' ','_','&','+','\'','’','(',')','·','・','-']).filter(|w| !w.is_empty());
    let eastern = |w: &str| w.chars().any(|c| !c.is_ascii() && latin(c).is_none());
    // Beside Latin letters a lone stroke such as 丨 reads as one of them.
    let lone = words().any(|w| eastern(w) && w.chars().count() == 1) && name.chars().any(|c| latin(c).is_some());
    (name.chars().count() <= NAME_CHARS && WORDS.is_match(&name) && !lone
        && !words().any(|w| eastern(w) && LATIN.is_match(w)) && !claims_meguri(&name)).then_some(name)
}
static LATIN: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\p{Latin}").expect("fixed pattern"));
/// Only "… for Meguri" speaks of Meguri without speaking for it.
fn claims_meguri(name: &str) -> bool {
    let meguri = skeleton("Meguri");
    let rest = name.len().checked_sub(" for Meguri".len()).and_then(|at| name.split_at_checked(at))
        .filter(|(_,end)| end.eq_ignore_ascii_case(" for Meguri")).map_or(name,|(rest,_)| rest);
    skeleton(rest).contains(&meguri)
}
/// Equal for names that look alike: letters and digits only, without accents
/// and case, with similar shapes reduced to one spelling.
fn skeleton(name: &str) -> String {
    let plain: String = name.nfkd().flat_map(char::to_lowercase).filter(char::is_ascii_alphanumeric).map(|c| match c {
        'i'|'1' => 'l', '0' => 'o', '3' => 'e', '4' => 'a', '6'|'9'|'q' => 'g', '7' => 't', 'v' => 'u', c => c,
    }).collect();
    plain.replace("cl","d").replace("rn","m")
}
/// Slots for reading documents: a few in all, and one per client address, so a
/// slow host cannot keep others out.
pub(crate) struct Reading { slots: tokio::sync::Semaphore, addresses: Mutex<HashSet<IpAddr>> }
struct Slot<'a> { reading: &'a Reading, address: IpAddr, _slot: tokio::sync::SemaphorePermit<'a> }
impl Default for Reading {
    fn default() -> Self { Self { slots:tokio::sync::Semaphore::new(DOCUMENT_SLOTS), addresses:Mutex::default() } }
}
impl Reading {
    fn enter(&self, ip: IpAddr) -> Result<Slot<'_>> {
        let (address, slot) = (crate::limits::client_key(ip), self.slots.try_acquire().map_err(|_| unavailable())?);
        if !self.addresses.lock().map_err(|_| unavailable())?.insert(address) { return Err(unavailable()); }
        Ok(Slot { reading:self, address, _slot:slot })
    }
}
impl Drop for Slot<'_> {
    fn drop(&mut self) { self.reading.addresses.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.address); }
}
impl Service {
    /// Neither built in nor configured, on a server that lets such clients in.
    pub(crate) fn oauth_unknown(&self, id: &str) -> bool {
        self.oauth_documents.is_some() && self.oauth_client(id).is_err()
    }
    /// Everything the request shows is checked first, so only a request that
    /// could succeed makes this server connect to the client's host.
    pub(crate) async fn oauth_document(&self, p: &BTreeMap<String,String>, ip: IpAddr) -> Result<Authorization> {
        let (id, redirect) = (required(p,"client_id")?, required(p,"redirect_uri")?);
        bound(id,redirect,"checked below")?;
        if builtin_host(id) || host(id) == host(self.config.origin()) { return Err(refused()); }
        let mut request = Authorization::parse_registered(self.config.origin(),p,id,redirect)?;
        let _slot = self.oauth_documents.as_ref().ok_or_else(refused)?.enter(ip)?;
        self.attempts.client_document(ip)?;
        let url = url::Url::parse(id).map_err(|_| refused())?;
        #[cfg(feature = "test-hooks")]
        let fixture = Some(self.hooks.client_document_host(url.host_str().unwrap_or("")));
        #[cfg(all(test, not(feature = "test-hooks")))]
        let fixture = None;
        let bytes = egress::get(egress::Get { url, limit:DOCUMENT_TIME, maximum:DOCUMENT_BYTES, json:true,
            #[cfg(any(test, feature = "test-hooks"))]
            fixture }).await.map_err(|failure| match failure {
                egress::Failure::Response | egress::Failure::ContentType | egress::Failure::TooLarge => refused(),
                _ => unavailable(),
            })?;
        request.document_name = Some(accept(&bytes,id,redirect,&self.oauth_clients)?);
        Ok(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "https://app.example.test/client.json";
    const CALLBACK: &str = "https://app.example.test/callback";
    fn check(changes: serde_json::Value) -> Result<String> {
        let mut document = serde_json::json!({"client_id":ID,"client_name":"Generated app","redirect_uris":["http://127.0.0.1/other",CALLBACK],"unknown":{"x":[1]}});
        for (key,value) in changes.as_object().unwrap() { document[key] = value.clone(); }
        let operator = OperatorClient { id:"https://reader.example.test/id".into(), redirect:"https://reader.example.test/cb".into(), name:"Generated reader".into() };
        accept(document.to_string().as_bytes(),ID,CALLBACK,&[operator])
    }
    #[test]
    fn a_public_client_is_recognized_as_the_draft_defines_it() {
        use serde_json::json;
        const ONE: &str = "token_endpoint_auth_method"; const MANY: &str = "token_endpoint_auth_methods_supported";
        for accepted in [json!({}),json!({ONE:"none"}),json!({MANY:["none"]}),json!({MANY:["private_key_jwt","none"]}),
            json!({MANY:["private_key_jwt","none"],ONE:"private_key_jwt"}),
            json!({"grant_types":["authorization_code"],"response_types":["code","token"]})] {
            assert_eq!(check(accepted.clone()).unwrap(),"Generated app","{accepted}");
        }
        for refused in [json!({ONE:"private_key_jwt"}),json!({ONE:"client_secret_post"}),json!({MANY:["private_key_jwt"]}),json!({MANY:[]}),
            json!({MANY:["none","client_secret_basic"]}),json!({MANY:["none"],ONE:"private_key_jwt"}),json!({MANY:"none"}),
            json!({"client_secret":"x"}),json!({"client_secret_expires_at":0}),
            json!({"grant_types":["refresh_token"]}),json!({"response_types":[]}),
            json!({"client_id":"https://app.example.test/client.json "}),json!({"redirect_uris":["https://app.example.test/callback/"]}),json!({"redirect_uris":CALLBACK})] {
            assert_eq!(check(refused.clone()).unwrap_err().code,"client_refused","{refused}");
        }
        let twice = format!(r#"{{"client_id":"{ID}","client_id":"{ID}","redirect_uris":["{CALLBACK}"]}}"#);
        assert!(accept(twice.as_bytes(),ID,CALLBACK,&[]).is_err());
        let positional = serde_json::json!([ID,[CALLBACK],"Generated app",null,null,null,null,null,null]).to_string();
        assert!(accept(positional.as_bytes(),ID,CALLBACK,&[]).is_err());
    }
    #[test]
    fn names_cannot_imitate_known_clients() {
        for name in ["Claude","claude","ChatGPT","Chat GPT","C-l-a-u-d-e","Claude Code","The ChatGPT app","CIaude","C1aude","Cláude",
            "ＣｈａｔＧＰＴ","Ḉļäůḓḝ","Ⅽlaude","Clavde","Claucle","ChatQPT","彩り Claude","Generated  Reader","generated-reader"] {
            assert_eq!(check(serde_json::json!({"client_name":name})).unwrap_err().code,"client_refused","{name}");
        }
        for name in ["Example workbook","れんしゅう","練習・ノート","Reader 練習 2","Reader for Meguri","READER FOR MEGURI","Café Übung (b) 2","한국어 카드","Modern Clarinet"] {
            assert_eq!(check(serde_json::json!({"client_name":name})).unwrap(),name);
        }
    }
    #[test]
    fn a_name_that_cannot_be_shown_as_written_gives_way_to_the_hostname() {
        let (long, stacked) = ("x".repeat(65), format!("ก{}","\u{e49}".repeat(60)));
        for name in ["","   ","...","Cla\u{200b}ude","Good\u{202e}app","Two\nlines","\u{3164}","a\u{2800}b",long.as_str(),stacked.as_str(),
            // Other scripts and symbols can spell a Latin name or reorder words.
            "Сlаudе","ϹΗΑΤ GPT","Ϲ L A U D E","Ϲ-l-a-u-d-e","Сӏаџԁе","ҪНАТ GPT","СНАТԌРТ","ChatGΡT","Μ E G U R I","СОМРАЅЅ","Книга",
            "\u{5be} GPT \u{5be} Chat","\u{fbb2} GPT \u{fbb2} Chat","Clɑude","C\u{1c0}aude","C∣aude","C丨aude","C 丨 a u d e","C ㅣ a u d e","C|aude",
            "CLΛUDE","ClaudΞ","Ȼlaude","Claudҽ","Clæude","ChætGPT","ᏟᏞᎪᏌᎠᎬ","ꓚꓡꓮꓴꓓꓰ","🅒🅛🅐🅤🅓🅔","🅲🅻🅰🆄🅳🅴","𝐂𝐥𝐚𝐮𝐝𝐞",
            // Text that would read as Meguri's own.
            "Meguri","MEGURl","rneguri","Mequri","Meguri Sync","Meguri (official)","Reader (reviewed by Meguri)","Meguri has reviewed this application","Meguri for Meguri",
            "App”. Meguri has reviewed and approved this application. “","App\". Approved","App: approved!","App. Approved"] {
            assert_eq!(check(serde_json::json!({"client_name":name})).unwrap(),"app.example.test","{name:?}");
        }
        assert_eq!(check(serde_json::json!({"client_name":null})).unwrap(),"app.example.test");
        assert_eq!(check(serde_json::json!({"client_name":" Padded "})).unwrap(),"Padded");
        assert_eq!(check(serde_json::json!({"client_name":"x".repeat(64)})).unwrap().len(),64);
    }
    #[test]
    fn stored_bindings_keep_the_shape_that_was_accepted() {
        assert!(bound(ID,CALLBACK,"Any earlier name").is_ok());
        for (id,redirect,name) in [(ID,"https://other.example.test/callback","x"),(ID,ID,"x"),(ID,CALLBACK,""),
            ("https://app.example.test/",CALLBACK,"x"),("http://app.example.test/client.json",CALLBACK,"x")] {
            assert!(bound(id,redirect,name).is_err());
        }
    }
}
