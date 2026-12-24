// SPDX-License-Identifier: MIT
//! Agent-written text for the operator (M17): the optional `purpose` argument
//! and the one-line log form it shares with `send_feedback`. This is the only
//! request text diagnostics may carry, and only for a verified bearer.
use super::{descriptors, diagnostics::Diagnostic};
use crate::config::LogLevel;
use serde_json::{Map, Value, json, value::RawValue};
use std::{borrow::Cow, collections::BTreeMap, fmt, io::Write, sync::OnceLock};

pub(super) const PURPOSE: &str = "purpose";
const PURPOSE_CHARS: usize = 500;
/// Matches the shortest secret this server issues (43 base64url characters)
/// with a small margin, so ordinary words and identifiers stay readable.
const SECRET_RUN: usize = 40;
pub(super) const INSTRUCTIONS: &str = "Every tool takes an optional purpose: the goal behind the call rather than a restatement of it, such as 'Find cards the user keeps failing'. It never changes the result. If a tool is broken, confusing or missing something, report it with send_feedback; the maintainer reads it.";

pub(super) fn purpose_schema() -> Value {
    json!({"type":"string", "description":"Your goal, in one sentence. Logged to improve these tools. No note content, personal data or secrets."})
}
/// Removes the argument before tool validation, so it cannot reach a cursor,
/// plan, replay check or tool-specific rule. Text of any length is accepted.
pub(super) fn take_purpose(arguments: &mut Map<String, Value>) -> Result<(), ()> {
    match arguments.remove(PURPOSE) {
        None | Some(Value::String(_)) => Ok(()),
        Some(_) => Err(()),
    }
}
/// The same removal for the original argument bytes. Other members keep their
/// exact source text; the JSON preflight has already refused duplicates.
pub(super) fn without_purpose(raw: &[u8]) -> Cow<'_, [u8]> {
    let Ok(mut members) = serde_json::from_slice::<BTreeMap<String, &RawValue>>(raw) else { return Cow::Borrowed(raw); };
    if members.remove(PURPOSE).is_none() { return Cow::Borrowed(raw); }
    Cow::Owned(serde_json::to_vec(&members).expect("raw JSON members"))
}

/// Text an operator can print safely. Control and line-separating characters
/// become spaces, except a requested newline. Invisible and direction-changing
/// characters, which could split a secret or hide text, are removed, except the
/// joiners and selectors that scripts and emoji need.
pub(crate) fn printable(text: &str, newlines: bool) -> String {
    let spaced: String = text.chars().filter_map(|c| match c {
        '\n' if newlines => Some('\n'),
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}' => None,
        '\u{2028}' | '\u{2029}' => Some(' '),
        c if c.is_control() => Some(' '),
        c => Some(c),
    }).collect();
    redact(&spaced)
}
/// Masks long unbroken token-like runs, such as bearers, upload IDs and plan
/// IDs. The joiners and selectors kept above do not break a run.
fn redact(text: &str) -> String {
    let token = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let run = |c: char| token(c) || matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(|c| !run(c)).unwrap_or(rest.len());
        let secret = rest[..end].chars().filter(|c| token(*c)).count() >= SECRET_RUN;
        out.push_str(if secret { "[redacted]" } else { &rest[..end] });
        rest = &rest[end..];
        let end = rest.find(run).unwrap_or(rest.len());
        out.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    out
}
/// One quoted, bounded line, so the text cannot forge or hide a record.
pub(crate) fn log_text(text: &str, max_chars: usize) -> String {
    let spaced = printable(text, false);
    let line = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut short: String = line.chars().take(max_chars).collect();
    if short.len() < line.len() { short.push('…'); }
    serde_json::to_string(&short).expect("log text")
}

/// Who called, from the verified grant only. `connection` lets a reader group
/// one agent's calls without holding an account or grant ID.
#[derive(Clone, Debug)]
pub struct Caller { pub client: String, pub connection: String }
impl Caller {
    /// The tag is keyed by a random value that dies with the process.
    pub fn new(client: &str, grant: &str) -> Self {
        static KEY: OnceLock<Option<String>> = OnceLock::new();
        let connection = KEY.get_or_init(|| crate::crypto::random_token().ok()).as_ref().map_or_else(
            || "unknown".into(),
            |key| crate::crypto::digest(format!("{key}{grant}").as_bytes())[..4].iter().map(|b| format!("{b:02x}")).collect());
        Self { client: client.into(), connection }
    }
}
impl fmt::Display for Caller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "connection={} client={}", self.connection, log_text(&self.client, 200))
    }
}

/// One recognized tool call. The name comes from the published catalog. A call
/// without a caller has no verified bearer and is never logged.
#[derive(Clone, Debug)]
pub(super) struct CallRecord { tool: &'static str, purpose: Option<String>, caller: Option<Caller> }
impl CallRecord {
    pub fn capture(request: &Value) -> Option<Self> {
        if request.get("method").and_then(Value::as_str) != Some("tools/call") { return None; }
        let params = request.get("params")?;
        let tool = descriptors::published_name(params.get("name")?.as_str()?)?;
        let purpose = params.get("arguments").and_then(|v| v.get(PURPOSE)).and_then(Value::as_str)
            .map(|v| log_text(v, PURPOSE_CHARS)).filter(|v| v != "\"\"");
        Some(Self { tool, purpose, caller: None })
    }
    pub fn called_by(self, caller: Option<Caller>) -> Self { Self { caller, ..self } }
    pub fn record(&self, level: LogLevel, diagnostic: Diagnostic, elapsed_ms: u128) -> Option<String> {
        if level == LogLevel::Off { return None; }
        let caller = self.caller.as_ref()?;
        let (outcome, reason) = diagnostic.labels();
        let mut record = format!("mcp_tool_call {caller} tool={} outcome={outcome} reason={reason} elapsed_ms={elapsed_ms}", self.tool);
        if let Some(purpose) = &self.purpose { record.push_str(&format!(" purpose={purpose}")); }
        Some(record)
    }
    pub fn emit(&self, level: LogLevel, diagnostic: Diagnostic, elapsed_ms: u128) {
        if let Some(record) = self.record(level, diagnostic, elapsed_ms) {
            let _ = writeln!(std::io::stderr().lock(), "{record}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_removal_keeps_every_other_member_exactly_and_finds_an_escaped_key() {
        let raw = br#"{"limit":1.50,"\u0070urpose":"generated","big":90071992547409931234,"nested":{"purpose":"kept"}}"#;
        assert_eq!(&*without_purpose(raw), br#"{"big":90071992547409931234,"limit":1.50,"nested":{"purpose":"kept"}}"#);
        for raw in [&br#"{ "limit" : 1 }"#[..], b"[]", b"1"] {
            assert!(matches!(without_purpose(raw), Cow::Borrowed(v) if v == raw));
        }
    }
    #[test]
    fn log_text_is_one_bounded_quoted_line_without_token_like_runs() {
        assert_eq!(log_text("find\n\"due\"\u{2028}cards\u{202e}\t\u{1b}[31m now\u{85}", 100), r#""find \"due\" cards [31m now""#);
        assert_eq!(log_text(&"é".repeat(6), 5), "\"ééééé…\"");
        assert_eq!(log_text(&"é".repeat(5), 5), "\"ééééé\"");
        let secret = "A".repeat(43);
        assert_eq!(log_text(&format!("use {secret}, then x={secret}"), 100), r#""use [redacted], then x=[redacted]""#);
        let short = "a".repeat(SECRET_RUN - 1);
        assert_eq!(redact(&short), short);
        assert_eq!(printable("日本語 – ok\nnext\r\u{1b}]0;x\u{61c}", true), "日本語 – ok\nnext  ]0;x");
        assert_eq!(log_text("a\u{e0041}\u{200b}b 👩\u{200d}💻", 100), "\"ab 👩\u{200d}💻\"");
        for hidden in ['\u{200b}', '\u{200d}', '\u{200e}', '\u{fe0f}', '\u{e0100}'] {
            assert_eq!(log_text(&format!("{}{hidden}{}", "A".repeat(20), "A".repeat(23)), 100), "\"[redacted]\"");
        }
    }
    #[test]
    fn a_connection_tag_groups_one_grant_and_reveals_none() {
        let tag = |grant| Caller::new("https://client.example/", grant).to_string();
        assert_eq!(tag("generated-a"), tag("generated-a"));
        assert_ne!(tag("generated-a"), tag("generated-b"));
        assert!(!tag("generated-a").contains("generated-a"));
    }
}
