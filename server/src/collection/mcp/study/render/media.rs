// SPDX-License-Identifier: MIT
//! Discover local resources without opening files or interpreting scripts.
use meguri_template::av_tags::AvTag;
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::LazyLock};

static ELEMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<(?:img|audio|video|source|object|image|link)\b(?:[^>"']|"[^"]*"|'[^']*')*>"#,
    )
    .expect("resource elements")
});
static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?is)\s(src|poster|data|href|xlink:href|srcset)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#
).expect("resource attributes")
});
static STYLE_ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bstyle\s*=\s*(?:"([^"]*)"|'([^']*)')"#).expect("inline styles")
});
static STYLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<style\b[^>]*>(.*?)</style\s*>"#).expect("style elements"));

pub(super) fn audio(tags: &[AvTag]) -> Vec<Value> {
    tags.iter()
        .enumerate()
        .map(|(index, tag)| {
            // AV names are already entity-decoded, and are not URLs. TTS holds
            // its index but plays nothing. Existence is resolved by transport.
            let name = match tag {
                AvTag::Sound { name } if !remote(name) => {
                    name.rsplit('/').next().filter(|n| component(n))
                }
                _ => None,
            };
            json!({"index": index, "media_name": name})
        })
        .collect()
}

pub(super) fn references(
    question: &str,
    answer: &str,
    css: &str,
    review_extra: &str,
) -> Vec<String> {
    let mut names = BTreeSet::new();
    for html in [question, answer, review_extra] {
        for element in ELEMENT.find_iter(html) {
            for attr in ATTRIBUTE.captures_iter(element.as_str()) {
                let raw = attr
                    .iter()
                    .skip(2)
                    .flatten()
                    .next()
                    .expect("one attribute alternative")
                    .as_str();
                let decoded = meguri_text::entities::decode_text(raw);
                if attr[1].eq_ignore_ascii_case("srcset") {
                    // A data URL cannot name collection media. Candidate URLs
                    // containing commas must be escaped as %2C in srcset.
                    if decoded
                        .trim_start()
                        .to_ascii_lowercase()
                        .starts_with("data:")
                    {
                        continue;
                    }
                    for candidate in decoded.split(',') {
                        if let Some(url) = candidate.split_whitespace().next() {
                            insert(&mut names, url);
                        }
                    }
                } else {
                    insert(&mut names, &decoded);
                }
            }
        }
        for attr in STYLE_ATTRIBUTE.captures_iter(html) {
            let raw = attr
                .iter()
                .skip(1)
                .flatten()
                .next()
                .expect("style value")
                .as_str();
            css_urls(&meguri_text::entities::decode_text(raw), |url| {
                insert(&mut names, &url)
            });
        }
        for style in STYLE.captures_iter(html) {
            css_urls(&style[1], |url| insert(&mut names, &url));
        }
    }
    css_urls(css, |url| insert(&mut names, &url));
    names.into_iter().collect()
}

fn remote(raw: &str) -> bool {
    let raw = raw.trim();
    raw.starts_with("//") || raw.contains(':')
}
fn component(name: &str) -> bool {
    !name.is_empty()
        && !matches!(name, "." | "..")
        && !name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '\0') || c.is_control())
}
fn insert(names: &mut BTreeSet<String>, url: &str) {
    if let Some(name) = local_url(url) {
        names.insert(name);
    }
}
fn local_url(raw: &str) -> Option<String> {
    let mut path = raw.trim();
    if remote(path) || path.starts_with('#') {
        return None;
    }
    path = path.split(['?', '#']).next()?;
    if let Some(rest) = path.strip_prefix("./") {
        path = rest;
    }
    if let Some(rest) = path.strip_prefix('/') {
        path = rest;
    }
    // Decode once, without the lossy UTF-8 conversion of display encoding.
    let mut bytes = Vec::with_capacity(path.len());
    let mut at = 0;
    while at < path.len() {
        let tail = &path.as_bytes()[at..];
        if let [b'%', a, b, ..] = tail {
            let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
            if let Some((a, b)) = digit(*a).zip(digit(*b)) {
                bytes.push((a << 4) | b);
                at += 3;
                continue;
            }
        }
        bytes.push(tail[0]);
        at += 1;
    }
    let name = String::from_utf8(bytes).ok()?;
    component(&name).then_some(name)
}

// CSS token walk: strings/comments cannot start URLs, quoted URL escapes are
// decoded once, and malformed input always advances. This covers inline
// background images and @font-face without parsing or executing card CSS.
fn css_urls(css: &str, mut emit: impl FnMut(String)) {
    let bytes = css.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"/*") {
            at = css[at + 2..].find("*/").map_or(bytes.len(), |n| at + n + 4);
            continue;
        }
        if matches!(bytes[at], b'\'' | b'"') {
            let (_, end) = css_string(css, at + 1, bytes[at]);
            at = end;
            continue;
        }
        let boundary = at == 0
            || !matches!(bytes[at - 1], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-');
        if boundary
            && bytes[at..]
                .get(..3)
                .is_some_and(|s| s.eq_ignore_ascii_case(b"url"))
        {
            let mut start = at + 3;
            while bytes.get(start).is_some_and(u8::is_ascii_whitespace) {
                start += 1;
            }
            if bytes.get(start) != Some(&b'(') {
                at += 3;
                continue;
            }
            start += 1;
            while bytes.get(start).is_some_and(u8::is_ascii_whitespace) {
                start += 1;
            }
            if let Some(&quote @ (b'\'' | b'"')) = bytes.get(start) {
                let (url, end) = css_string(css, start + 1, quote);
                at = end;
                while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                    at += 1;
                }
                if bytes.get(at) == Some(&b')') {
                    emit(url);
                    at += 1;
                }
                continue;
            }
            let mut url = String::new();
            at = start;
            while at < bytes.len() && bytes[at] != b')' {
                css_char(css, &mut at, &mut url);
            }
            if bytes.get(at) == Some(&b')') {
                emit(url.trim().to_owned());
                at += 1;
            }
            continue;
        }
        // All special tokens are ASCII, so byte scanning outside tokens is safe.
        at += 1;
    }
}
fn css_string(css: &str, mut at: usize, quote: u8) -> (String, usize) {
    let mut out = String::new();
    while at < css.len() && css.as_bytes()[at] != quote {
        css_char(css, &mut at, &mut out);
    }
    if at < css.len() {
        at += 1;
    }
    (out, at)
}
fn css_char(css: &str, at: &mut usize, out: &mut String) {
    let mut ch = css[*at..].chars().next().expect("character in range");
    *at += ch.len_utf8();
    if ch != '\\' {
        out.push(ch);
        return;
    }
    let Some(next) = css[*at..].chars().next() else {
        return;
    };
    if next.is_ascii_hexdigit() {
        let mut scalar = 0;
        for _ in 0..6 {
            let Some(digit) = css
                .as_bytes()
                .get(*at)
                .and_then(|b| (*b as char).to_digit(16))
            else {
                break;
            };
            scalar = scalar * 16 + digit;
            *at += 1;
        }
        if let Some(b) = css.as_bytes().get(*at).filter(|b| b.is_ascii_whitespace()) {
            let cr = *b == b'\r';
            *at += 1;
            if cr && css.as_bytes().get(*at) == Some(&b'\n') {
                *at += 1;
            }
        }
        out.push(
            char::from_u32(scalar)
                .filter(|c| *c != '\0')
                .unwrap_or('\u{fffd}'),
        );
        return;
    }
    ch = next;
    *at += ch.len_utf8();
    if ch == '\r' && css.as_bytes().get(*at) == Some(&b'\n') {
        *at += 1;
    }
    if !matches!(ch, '\r' | '\n' | '\u{c}') {
        out.push(ch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_urls_are_flat_decoded_once_and_remote_free() {
        for (raw, expected) in [
            ("./café%20a.png?x=1#part", Some("café a.png")),
            ("/x%2520y.jpg", Some("x%20y.jpg")),
            ("a+b.png", Some("a+b.png")),
            ("a%23b.png", Some("a#b.png")),
            ("100%wrong.png", Some("100%wrong.png")),
            ("../x.png", None),
            ("/a/b.png", None),
            ("a%2fb.png", None),
            ("%ff.png", None),
            ("%00.png", None),
            ("x%5cy.png", None),
            ("https://example.invalid/x.png", None),
            ("//example.invalid/a.png", None),
            ("data:image/png;base64,abc", None),
            ("#same-document", None),
        ] {
            assert_eq!(local_url(raw).as_deref(), expected, "{raw}");
        }
    }

    #[test]
    fn discovers_both_sides_fonts_css_images_posters_and_srcset() {
        assert_eq!(
            references(
                r#"<img src = 'a&amp;b.png'><video poster="poster.jpg" src="movie.mp4"></video><img srcset="small.png 1x, large.png 2x">"#,
                r#"<img src="a&amp;b.png"><source src="//example.invalid/no.mp4"><div style="background: url(bg.png)"></div>"#,
                r#"/* url(ignored.png) */ @font-face{src:URL('my\20 font.woff2')} .a{background:url(\e9.png)}"#,
                ""
            ),
            [
                "a&b.png",
                "bg.png",
                "large.png",
                "movie.mp4",
                "my font.woff2",
                "poster.jpg",
                "small.png",
                "é.png"
            ]
        );
    }

    #[test]
    fn audio_preserves_indexes_tts_and_native_filename_semantics() {
        let sound = |name: &str| AvTag::Sound { name: name.into() };
        assert_eq!(
            audio(&[
                sound("dir/a%20b.mp3"),
                AvTag::Tts {
                    language: "en".into(),
                    content: "word".into()
                },
                sound("https://example.invalid/no.mp3"),
                sound("dir/../x.mp3"),
                sound("dir/.."),
                sound("a\\b.mp3")
            ]),
            vec![
                json!({"index":0,"media_name":"a%20b.mp3"}),
                json!({"index":1,"media_name":null}),
                json!({"index":2,"media_name":null}),
                json!({"index":3,"media_name":"x.mp3"}),
                json!({"index":4,"media_name":null}),
                json!({"index":5,"media_name":null})
            ]
        );
    }
}
