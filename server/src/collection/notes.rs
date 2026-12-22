// SPDX-License-Identifier: MIT
//! Normal-channel derived values from the neutral text specs. Full-file transfer
//! never calls this adapter: stored field bytes and derived columns stay opaque.
use regex::Regex;
use sha1::{Digest, Sha1};
use std::sync::LazyLock;

pub fn fields(stored: &str) -> impl Iterator<Item = &str> { stored.split('\u{1f}') }

/// Text to bind as TEXT for SQLite sort-field affinity; checksum as INTEGER.
/// The server normal channel removes ASCII controls except TAB/LF, without NFC.
#[derive(Debug, PartialEq, Eq)]
pub struct DerivedNoteValues {
    pub fields: String,
    pub sort_field: String,
    pub checksum: u32,
}

pub fn derive_values(stored: &str, sort_field_index: usize) -> DerivedNoteValues {
    // Split before removing controls so the field separator is preserved.
    let normalized: Vec<String> = fields(stored).map(|field| {
        field.chars().filter(|c| !c.is_ascii_control() || matches!(*c, '\t' | '\n')).collect()
    }).collect();
    derive_saved_values(&normalized.join("\u{1f}"), sort_field_index)
}

/// C7 patches preserve omitted field bytes; derive columns from that saved text
/// without applying sync-ingest normalization to the complete note again.
pub(super) fn derive_saved_values(stored: &str, sort_field_index: usize) -> DerivedNoteValues {
    let values: Vec<_> = fields(stored).collect();
    let first = comparison_text(values[0]);
    let sort_field = values.get(sort_field_index).map(|s| comparison_text(s)).unwrap_or_default();
    // RustCrypto owns the primitive. This legacy checksum is not authentication.
    let digest = Sha1::digest(first.as_bytes());
    let checksum = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    DerivedNoteValues { fields: stored.to_owned(), sort_field, checksum }
}

// These ASCII literals have only one non-ASCII Unicode simple-fold partner:
// U+017F folds to s. (There is no k in any of the grammar's literals.)
fn folded_prefix(text: &str, start: usize, literal: &str) -> Option<usize> {
    let mut end = start;
    let mut chars = text[start..].chars();
    for expected in literal.bytes() {
        let c = chars.next()?;
        if !(c.is_ascii() && (c as u8).eq_ignore_ascii_case(&expected))
            && !(expected == b's' && c == 'ſ') { return None; }
        end += c.len_utf8();
    }
    Some(end)
}

fn word(c: char) -> bool {
    if c.is_ascii() { return c.is_ascii_alphanumeric() || c == '_'; }
    // Delegate the Unicode class to the same regex tables as the old grammar.
    // The haystack is at most four bytes, so each classification is O(1).
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A\w\z").expect("Unicode word class"));
    WORD.is_match(c.encode_utf8(&mut [0; 4]))
}

fn media_name_end(text: &str, start: usize) -> Option<usize> {
    for name in ["img", "audio", "video", "object", "source"] {
        if let Some(end) = folded_prefix(text, start, name) {
            if !text[end..].chars().next().is_some_and(word) { return Some(end); }
        }
    }
    None
}

fn media_value_start(text: &str, start: usize) -> Option<usize> {
    if text[..start].chars().next_back().is_some_and(word) { return None; }
    folded_prefix(text, start, "src=").or_else(|| folded_prefix(text, start, "data="))
}

const REACH: u8 = 1;
const SOURCE: u8 = 2;
const DOUBLE_VALUE: u8 = 4;
const SINGLE_VALUE: u8 = 8;
const BARE_VALUE: u8 = 16;
const HAS_GT: u8 = 32;
const QUOTED_STEP: u8 = 64;
const STEP: u8 = 128;
const VALUE: u8 = DOUBLE_VALUE | SINGLE_VALUE | BARE_VALUE;

fn media_reachability(text: &str) -> Vec<u8> {
    // One byte per input byte (continuation bytes stay zero), plus the sentinel.
    // R = S | X R. X prefers one non-'>' character, then a nonempty quoted run.
    let mut states = vec![0; text.len() + 1];
    let (mut double, mut single, mut gt) = (text.len(), text.len(), text.len());
    for (i, c) in text.char_indices().rev() {
        let after = i + c.len_utf8();
        let mut state = 0;
        if c == '>' || gt < text.len() { state |= HAS_GT; }
        if c != '>' && gt < text.len() { state |= BARE_VALUE; }
        let closer = match c { '"' => double, '\'' => single, _ => text.len() };
        if closer < text.len() && closer > after {
            if states[closer + 1] & HAS_GT != 0 {
                state |= if c == '"' { DOUBLE_VALUE } else { SINGLE_VALUE };
            }
            if states[closer + 1] & REACH != 0 { state |= QUOTED_STEP | STEP; }
        }
        if c != '>' && states[after] & REACH != 0 { state |= STEP; }
        if media_value_start(text, i).is_some_and(|value| states[value] & VALUE != 0) {
            state |= SOURCE;
        }
        if state & (SOURCE | STEP) != 0 { state |= REACH; }
        states[i] = state;
        match c { '"' => double = i, '\'' => single = i, '>' => gt = i, _ => {} }
    }
    states
}

fn media_step(text: &str, states: &[u8], i: usize) -> usize {
    let c = text[i..].chars().next().expect("viable media step");
    let after = i + c.len_utf8();
    if c != '>' && states[after] & REACH != 0 { return after; }
    debug_assert_ne!(states[i] & QUOTED_STEP, 0);
    // This search is only made on a successful match, which consumes the run.
    after + text[after..].find(c).expect("reachable quoted closer") + 1
}

fn media_capture(text: &str, states: &[u8], value: usize) -> (std::ops::Range<usize>, usize) {
    if states[value] & (DOUBLE_VALUE | SINGLE_VALUE) != 0 {
        let quote = text.as_bytes()[value] as char;
        let start = value + 1;
        let end = start + text[start..].find(quote).expect("reachable value quote");
        let tail = end + 1;
        let finish = tail + text[tail..].find('>').expect("reachable value terminator") + 1;
        return (start..end, finish);
    }
    // The bare alternative can capture quote characters if a quoted value fails.
    // Its lazy + must consume one character before trying either terminator.
    let after = value + text[value..].chars().next().expect("nonempty bare value").len_utf8();
    let gt = after + text[after..].find('>').expect("reachable bare terminator");
    let end = text[after..gt].find(' ').map_or(gt, |space| after + space);
    (value..end, gt + 1)
}

fn strip_media(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('<') { return std::borrow::Cow::Borrowed(text); }
    let states = media_reachability(text);
    let mut out = String::with_capacity(text.len());
    let (mut scan, mut copied) = (0, 0);
    while let Some(offset) = text[scan..].find('<') {
        let start = scan + offset;
        scan = start + 1;
        let Some(name_end) = media_name_end(text, scan) else { continue; };
        // The group before src/data is +?, so even S at name_end needs an X step.
        if states[name_end] & STEP == 0 { continue; }
        let mut at = media_step(text, &states, name_end);
        while states[at] & SOURCE == 0 { at = media_step(text, &states, at); }
        let value = media_value_start(text, at).expect("reachable media source");
        let (capture, end) = media_capture(text, &states, value);
        out.push_str(&text[copied..start]);
        out.push(' ');
        out.push_str(&text[capture]);
        out.push(' ');
        scan = end;
        copied = end;
    }
    out.push_str(&text[copied..]);
    std::borrow::Cow::Owned(out)
}

struct ClosingToken { literal: &'static str, exhausted: bool }
impl ClosingToken {
    fn new(literal: &'static str) -> Self { Self { literal, exhausted: false } }
    fn end(&mut self, text: &str, from: usize) -> Option<usize> {
        if self.exhausted { return None; }
        let initial = self.literal.as_bytes()[0] as char;
        for (offset, _) in text[from..].match_indices(initial) {
            if let Some(end) = folded_prefix(text, from + offset, self.literal) { return Some(end); }
        }
        // Callers move forwards. A failed closer search can never succeed later;
        // every successful search is consumed by the chosen match immediately.
        self.exhausted = true;
        None
    }
}

fn strip_markup(text: &str) -> String {
    let mut comment = ClosingToken::new("-->");
    let mut style = ClosingToken::new("</style>");
    let mut script = ClosingToken::new("</script>");
    let mut tag = ClosingToken::new(">");
    let mut out = String::with_capacity(text.len());
    let (mut scan, mut copied) = (0, 0);
    while let Some(offset) = text[scan..].find('<') {
        let start = scan + offset;
        scan = start + 1;
        // The comment's .*? begins after all four opener bytes, including when
        // an earlier overlapping '-->' exists inside the opener itself.
        let comment_end = if text[start..].starts_with("<!--") {
            comment.end(text, start + 4)
        } else { None };
        let end = if let Some(end) = comment_end { Some(end) } else {
            let header = tag.end(text, scan);
            if let Some(header) = header {
                if folded_prefix(text, scan, "style").is_some() {
                    style.end(text, header).or(Some(header))
                } else if folded_prefix(text, scan, "script").is_some() {
                    script.end(text, header).or(Some(header))
                } else { Some(header) }
            } else { None }
        };
        let Some(end) = end else { break; };
        out.push_str(&text[copied..start]);
        scan = end;
        copied = end;
    }
    out.push_str(&text[copied..]);
    out
}

fn stripped_text(field: &str) -> String { strip_markup(&strip_media(field)) }

pub(super) fn comparison_text(field: &str) -> String {
    let text = stripped_text(field);
    if text.contains('&') {
        if let Ok(decoded) = htmlescape::decode_html(&text) { return decoded.replace('\u{a0}', " "); }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    // Compatibility oracle only: neither unbounded regex runs in production.
    fn assert_regex_equivalence(field: &str) {
        static MEDIA: LazyLock<Regex> = LazyLock::new(|| Regex::new(
            r#"(?is)<(?:img|audio|video|object|source)\b(?:[^>]|"[^"]+"|'[^']+')+?\b(?:src|data)=(?:"(?P<double>[^"]+?)"[^>]*>|'(?P<single>[^']+?)'[^>]*>|(?P<bare>[^>]+?)(?:>| [^>]*>))"#
        ).expect("original media grammar"));
        static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(
            r"(?is)<!--.*?-->|<style[^>]*>.*?</style>|<script[^>]*>.*?</script>|<[^>]*>"
        ).expect("original stripping grammar"));
        let expected_media = MEDIA.replace_all(field, |captures: &regex::Captures<'_>| {
            let name = captures.name("double").or_else(|| captures.name("single"))
                .or_else(|| captures.name("bare")).expect("media value");
            format!(" {} ", name.as_str())
        });
        assert_eq!(strip_media(field), expected_media, "media: {field:?}");
        let expected = MARKUP.replace_all(&expected_media, "");
        assert_eq!(stripped_text(field), expected, "stripped before entity decoding: {field:?}");
    }

    #[test]
    fn scanners_preserve_priority_laziness_boundaries_and_quote_fallback() {
        for field in [
            "<!-->b-->tail", "<!--->tail", "<!--a><!--b>tail", "<style><script>x</STYLE>tail",
            "<ſtyle>hidden</ſtyle>tail", "<ſcript>hidden</ſcript>tail", "<style>a</styles>b",
            "<imgsrc=x>", "<img/src=x>", "<imgé src=x>", "<img\u{301} src=x>",
            "<img\u{200c} src=x>", "<img src=xsrc=y>", "<img ésrc=x>", "<img é-src=x>",
            "<ſource ſrc=x>", "<SOURCE DATA=x>", "<img alt=src=x src=y>",
            r#"<img alt="src=x.png" src="y.png">"#,
            r#"<img "> <img src=a> ""#,
            r#"<img ">" src="x>y">tail"#,
            r#"<img src="">tail"#, "<img src=''>tail", "<img src=>tail",
            r#"<img src="x>tail"#, "<img src='x>tail", "<img src= a b>",
            "<img src=私 more=x>", "<img src=a\nb c>", "<img src=a src=b><img src=c>",
            r#"<img src="x>y"tail>rest"#, r#"<img src="x>y"tail"#,
            r#"<img "" > <img src=a> "tail"#,
            "<img src=a&amp;b> &bogus;", "<!--<img src=x>-->",
        ] { assert_regex_equivalence(field); }
    }

    #[test]
    fn seeded_token_differential_checks_two_hundred_thousand_fields() {
        const TOKENS: &[&str] = &[
            "<", ">", "\"", "'", " ", "=", "/", "-", "!", "a", "&", "\n",
            "<img", "<IMG ", "<audio", "<video", "<object", "<source", "<ſource",
            "src=", " src=", "ſrc=", "data=", "xsrc=", "<!--", "-->",
            "<style", "</style>", "<ſtyle>", "</STYLE>", "<script", "</script>", "é",
        ];
        fn next(seed: &mut u64) -> u64 {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            *seed
        }
        let mut seed = 0x6d65_6775_7269_2026;
        for _ in 0..200_000 {
            let count = (next(&mut seed) % 25) as usize;
            let mut field = String::new();
            for _ in 0..count {
                field.push_str(TOKENS[(next(&mut seed) % TOKENS.len() as u64) as usize]);
            }
            assert_regex_equivalence(&field);
        }
    }

    #[test]
    fn scanners_handle_megabyte_hostile_fields_without_rescanning_suffixes() {
        const MIB: usize = 1024 * 1024;
        // No clock assertion: the quadratic implementation makes these ordinary
        // correctness checks take minutes. Each input is exactly one MiB.
        for (unit, replacement) in [
            ("<!--a>", ""), ("<style>", ""), ("<script>", ""),
            ("<", "<"), (r#"<img "> <img src=a> ""#, r#"  a  ""#),
        ] {
            let repeats = MIB / unit.len();
            let padding = MIB % unit.len();
            let field = unit.repeat(repeats) + &"a".repeat(padding);
            let expected = replacement.repeat(repeats) + &"a".repeat(padding);
            assert_eq!(field.len(), MIB);
            assert_eq!(stripped_text(&field), expected, "hostile unit: {unit:?}");
        }
        let field = "é".repeat(MIB / 2);
        assert!(matches!(strip_media(&field), std::borrow::Cow::Borrowed(_)));
        assert_eq!(stripped_text(&field), field);
    }

    #[test]
    fn fixed_sort_and_legacy_checksum_vectors() {
        for (field, text, checksum) in [
            ("", "", 3661210606),
            ("私", "私", 1270766077),
            ("<b>私</b>", "私", 1270766077),
            ("&#31169;", "私", 1270766077),
            (" 私", " 私", 872227349),
            ("私 ", "私 ", 2729607979),
            (r#"<img src="a b.jpg">text"#, " a b.jpg text", 4222853378),
            ("a\u{1}b", "ab", 3659751758),
            ("Tom & Jerry", "Tom & Jerry", 495331847),
            ("Tom &amp; Jerry", "Tom & Jerry", 495331847),
            ("é", "é", 3205873265),
            ("e\u{301}", "e\u{301}", 2118106353),
        ] {
            let result = derive_values(field, 0);
            assert_eq!((result.sort_field.as_str(), result.checksum), (text, checksum), "{field:?}");
        }
    }

    #[test]
    fn server_policy_preserves_field_boundaries_and_skips_nfc() {
        let result = derive_values("a\0\u{7f}b\u{1f}\t5\r\n\u{1f}e\u{301}", 1);
        assert_eq!(result.fields, "ab\u{1f}\t5\n\u{1f}e\u{301}");
        assert_eq!(result.sort_field, "\t5\n");
        assert_eq!(result.checksum, 3659751758);
        assert_eq!(derive_values("a\u{1f}b", 4).sort_field, "");
        // Entity-produced controls arrive after field normalization.
        assert_eq!(derive_values("&#0;z", 0).sort_field, "\0z");
    }

    #[test]
    fn neutral_markup_and_entity_vectors_are_not_html_parser_repairs() {
        for (field, expected) in [
            ("a < b > c", "a  c"), ("a<b<c>d", "ad"), ("<<em>>", ">"),
            ("x<style>no end", "xno end"), ("<!-- open > tail", " tail"),
            ("<!-->b-->tail", "tail"), ("<styles>x</style>y", "y"),
            ("<ſtyle>hidden</STYLE>私", "私"), ("<SCRIPT>\nx</script>z", "z"),
            ("a<no end", "a<no end"),
            ("ok &amp; then &unknown; later", "ok &amp; then &unknown; later"),
            ("&amp;nbsp;", "&nbsp;"), ("&apos; &amp;", "&apos; &amp;"),
            ("&#X41; &amp;", "&#X41; &amp;"), ("&#55296; &amp;", "&#55296; &amp;"),
            ("&#x41;&#49;", "A1"), ("&AMP;", "&AMP;"),
            ("raw\u{a0}nbsp", "raw\u{a0}nbsp"),
            ("raw\u{a0}nbsp &amp; x", "raw nbsp & x"),
            ("raw\u{a0}nbsp &bogus; x", "raw\u{a0}nbsp &bogus; x"),
        ] { assert_eq!(derive_values(field, 0).sort_field, expected, "{field:?}"); }
    }

    #[test]
    fn neutral_media_names_keep_raw_spacing_and_unicode_matching() {
        for (field, expected) in [
            (r#"<img src="a<b>.jpg">"#, " a.jpg "),
            (r#"<img src="a&amp;b.png"> &bogus;"#, " a&amp;b.png  &bogus;"),
            (r#"<img alt="q>r" src="s.png">"#, " s.png "),
            (r#"<img alt="src=x.png" src="y.png">"#, " x.png\" "),
            ("<img src=unq.png title=t>", " unq.png "),
            ("<img src=unq.png/>", " unq.png/ "),
            ("<audio src= [br].png alt='z'>", "  [br].png "),
            ("<img src=a.png\nalt=x>", " a.png\nalt=x "),
            ("<img src='a'b'>", " a "), ("<img src=\"\">", " \"\" "),
            ("<img data-src='x'>", " x "), ("<ſource src='x'>", " x "),
            ("<imgé src='x'>", ""), ("<img xsrc='x'>", ""),
            ("<img src ='x'>", ""), ("<img srcset='x'>", ""),
            ("<img src='x'", "<img src='x'"),
            ("[sound:私.mp3]", "[sound:私.mp3]"),
        ] { assert_eq!(derive_values(field, 0).sort_field, expected, "{field:?}"); }
    }
}
