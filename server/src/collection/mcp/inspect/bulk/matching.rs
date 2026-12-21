// SPDX-License-Identifier: MIT
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Matching {
    pub whole_word: bool,
    pub case_sensitive: bool,
    pub accent_sensitive: bool,
    pub minimum: usize,
}
impl Matching {
    pub fn new(args: &Value) -> Self {
        let whole_word = args["whole_word"] == true;
        Self {
            whole_word,
            case_sensitive: args["case_sensitive"] == true,
            accent_sensitive: args["accent_sensitive"] != false,
            minimum: args["min_answer_length"].as_u64().unwrap_or(if whole_word { 1 } else { 3 }) as usize,
        }
    }
    pub fn text(&self, text: &str) -> String {
        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").nfc().collect();
        let text = if self.accent_sensitive { text } else {
            text.nfd().filter(|ch| !unicode_normalization::char::is_combining_mark(*ch)).collect::<String>().nfc().collect()
        };
        if self.case_sensitive { text } else { notes::simple_fold(&text).expect("Unicode simple fold tables") }
    }
    pub fn field(&self, html: &str) -> String { self.text(&plain_text(html)) }
    pub fn boundary(&self, text: &str, start: usize, end: usize) -> bool {
        !self.whole_word || word_boundary(text, start, end)
    }
    pub fn find(&self, text: &str, needle: &str, op: &str) -> Option<(usize, usize)> {
        if text.is_empty() || needle.is_empty() { return None; }
        let span = match op {
            "equals" if text == needle => (0, text.len()),
            "starts_with" if text.starts_with(needle) => (0, needle.len()),
            "ends_with" if text.ends_with(needle) => (text.len() - needle.len(), text.len()),
            "contains" => {
                let start = text.find(needle)?;
                let end = start + needle.len();
                if self.boundary(text, start, end) { return Some((start, end)); }
                // Build KMP state only after the normal first hit fails its
                // boundary. Overlapping rejected hits never re-scan a suffix.
                let bytes = needle.as_bytes();
                let mut prefix = vec![0; bytes.len()];
                let mut matched = 0;
                for i in 1..bytes.len() {
                    while matched > 0 && bytes[i] != bytes[matched] { matched = prefix[matched - 1]; }
                    if bytes[i] == bytes[matched] { matched += 1; }
                    prefix[i] = matched;
                }
                let at = start + text[start..].chars().next()?.len_utf8();
                matched = 0;
                for (offset, byte) in text.as_bytes()[at..].iter().enumerate() {
                    while matched > 0 && *byte != bytes[matched] { matched = prefix[matched - 1]; }
                    if *byte == bytes[matched] { matched += 1; }
                    if matched == bytes.len() {
                        let end = at + offset + 1;
                        let start = end - bytes.len();
                        // A full valid UTF-8 needle begins and ends on scalar
                        // boundaries, even though KMP compares bytes.
                        if self.boundary(text, start, end) { return Some((start, end)); }
                        matched = prefix[matched - 1];
                    }
                }
                return None;
            }
            _ => return None,
        };
        self.boundary(text, span.0, span.1).then_some(span)
    }
    pub fn regex(&self, pattern: &str) -> Result<regex::Regex> {
        // Regex syntax keeps its case (notably \p and \P). Case is handled by
        // the engine; accent folding is applied to literal pattern scalars too.
        let pattern: String = if self.accent_sensitive { pattern.nfc().collect() } else {
            pattern.nfd().filter(|ch| !unicode_normalization::char::is_combining_mark(*ch)).collect::<String>().nfc().collect()
        };
        regex::RegexBuilder::new(&pattern).case_insensitive(!self.case_sensitive)
            .dot_matches_new_line(true).size_limit(256 * 1024).dfa_size_limit(256 * 1024)
            .build().map_err(|_| invalid())
    }
}
fn word_boundary(text: &str, start: usize, end: usize) -> bool {
    text[..start].chars().next_back().is_none_or(|ch| !word(ch))
        && text[end..].chars().next().is_none_or(|ch| !word(ch))
}
fn word(ch: char) -> bool {
    if ch.is_ascii() { return ch.is_ascii_alphanumeric(); }
    static WORD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(||
        regex::Regex::new(r"\A[\p{L}\p{M}\p{N}]\z").expect("Unicode word categories"));
    WORD.is_match(ch.encode_utf8(&mut [0; 4]))
}

pub(super) fn evidence(check: &str, source: &str, field: Option<&str>, text: &str,
    span: Option<(usize, usize)>, _options: Matching) -> Value {
    let (start, end) = span.unwrap_or((0, text.len()));
    let before = text[..start].chars().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect::<String>();
    let matched = text[start..end].chars().take(240).collect::<String>();
    let after = text[end..].chars().take(60).collect::<String>();
    json!({"check": check, "source": source, "field": field, "matched_text": matched,
        "whole_word": span.map(|(start, end)| word_boundary(text, start, end)), "context": format!("{before}{matched}{after}"),
        "text_truncated": text[start..end].chars().count() > 240})
}
