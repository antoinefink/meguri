//! Whole-side audio extraction (render/av-tags A1–A11). HTML context does
//! not change the grammar; directives consume their opaque content at once.
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvSide {
    Question,
    Answer,
}
impl AvSide {
    pub fn letter(self) -> char {
        match self {
            Self::Question => 'q',
            Self::Answer => 'a',
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AvTag {
    Sound { name: String },
    Tts { language: String, content: String },
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtractedSide {
    pub text: String,
    pub av: Vec<AvTag>,
}

#[derive(Clone, Copy)]
struct Name {
    end: usize,
    hash: u64,
}
#[derive(Clone, Copy)]
struct Closing {
    start: usize,
    name_start: usize,
    end: usize,
}
struct Index {
    names: HashMap<usize, Name>,
    closes: HashMap<(usize, u64), Vec<Closing>>,
    quotes: Vec<usize>,
}
fn white(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}
impl Index {
    fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut index = Self {
            names: HashMap::new(),
            closes: HashMap::new(),
            quotes: Vec::new(),
        };
        let (mut end, mut hash, mut power) = (bytes.len(), 0u64, 1u64);
        // Index a name at each prefix without rescanning overlapping names.
        // Fingerprints only select candidates: full byte equality below is
        // authoritative, including when two distinct names have one hash.
        for i in (0..bytes.len()).rev() {
            if white(bytes[i]) || bytes[i] == b']' {
                end = i;
                hash = 0;
                power = 1;
            } else {
                hash = (u64::from(bytes[i]) + 1).wrapping_mul(power).wrapping_add(hash);
                power = power.wrapping_mul(257);
            }
            if bytes[i] == b'"' {
                index.quotes.push(i);
            }
            if end == i {
                continue;
            }
            if i >= 6 && &bytes[i - 6..i] == b"[anki:" {
                index.names.insert(i, Name { end, hash });
            }
            if i >= 7 && &bytes[i - 7..i] == b"[/anki:" && bytes.get(end) == Some(&b']') {
                index.closes.entry((end - i, hash)).or_default().push(Closing {
                    start: i - 7,
                    name_start: i,
                    end,
                });
            }
        }
        index.quotes.reverse();
        for closes in index.closes.values_mut() {
            closes.reverse();
        }
        index
    }
    fn next(items: &[usize], at: usize) -> Option<usize> {
        items.get(items.partition_point(|p| *p < at)).copied()
    }
}
struct Directive<'a> {
    name: &'a str,
    options: Vec<(&'a str, &'a str)>,
    content: &'a str,
    end: usize,
}
fn directive<'a>(text: &'a str, start: usize, index: &Index) -> Option<Directive<'a>> {
    let name_start = start + 6;
    let name_info = index.names.get(&name_start)?;
    let name = &text[name_start..name_info.end];
    let candidates = index.closes.get(&(name.len(), name_info.hash))?;
    if candidates.last().is_none_or(|close| close.start < name_info.end) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut at = name_info.end;
    let mut options = Vec::new();
    let mut positions = HashMap::new();
    loop {
        while bytes.get(at).copied().is_some_and(white) {
            at += 1;
        }
        if bytes.get(at) == Some(&b']') {
            at += 1;
            break;
        }
        let key_start = at;
        while bytes.get(at).is_some_and(|b| !white(*b) && *b != b']' && *b != b'=') {
            at += 1;
        }
        if at == key_start || bytes.get(at) != Some(&b'=') {
            return None;
        }
        let key = &text[key_start..at];
        at += 1;
        let quoted_end = if bytes.get(at) == Some(&b'"') {
            Index::next(&index.quotes, at + 1)
        } else {
            None
        };
        let value = if let Some(close) = quoted_end {
            let value = &text[at + 1..close];
            at = close + 1;
            value
        } else {
            let value_start = at;
            while bytes.get(at).is_some_and(|b| !white(*b) && *b != b']' && *b != b'"') {
                at += 1;
            }
            &text[value_start..at]
        };
        if let Some(position) = positions.get(key).copied() {
            options[position] = (key, value);
        } else {
            positions.insert(key, options.len());
            options.push((key, value));
        }
    }
    let first = candidates.partition_point(|close| close.start < at);
    let close = candidates[first..]
        .iter()
        .find(|close| &text[close.name_start..close.end] == name)?;
    Some(Directive {
        name,
        options,
        content: &text[at..close.start],
        end: close.end + 1,
    })
}
fn normal(out: &mut String, tag: &Directive<'_>) {
    out.push_str("[anki:");
    out.push_str(tag.name);
    for (key, value) in &tag.options {
        out.push(' ');
        out.push_str(key);
        out.push('=');
        let quote = value.bytes().any(|b| white(b) || b == b']');
        if quote {
            out.push('"');
        }
        out.push_str(value);
        if quote {
            out.push('"');
        }
    }
    out.push(']');
    out.push_str(tag.content);
    out.push_str("[/anki:");
    out.push_str(tag.name);
    out.push(']');
}
fn marker(out: &mut ExtractedSide, side: AvSide, tag: AvTag) {
    out.text
        .push_str(&format!("[anki:play:{}:{}]", side.letter(), out.av.len()));
    out.av.push(tag);
}

pub fn extract(text: &str, side: AvSide) -> ExtractedSide {
    transform(text, side, Transform::Extract)
}

/// Type-answer A6.1.1: same grammar, dropping sound and tts without
/// decoding filenames or requiring a tts language.
pub fn remove(text: &str) -> String {
    transform(text, AvSide::Question, Transform::Remove).text
}

/// Browser columns C10: preserve raw sound names until the one-line text step.
/// TTS display includes directives without a language, including empty ones.
pub fn browser_display(text: &str) -> String {
    transform(text, AvSide::Question, Transform::Browser).text
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Transform {
    Extract,
    Remove,
    Browser,
}

fn transform(text: &str, side: AvSide, mode: Transform) -> ExtractedSide {
    if !text.contains('[') {
        return ExtractedSide {
            text: text.to_owned(),
            av: Vec::new(),
        };
    }
    let mut index: Option<Index> = None;
    let mut last_bracket: Option<Option<usize>> = None;
    let mut out = ExtractedSide {
        text: String::with_capacity(text.len()),
        av: Vec::new(),
    };
    let mut at = 0;
    while let Some(relative) = text[at..].find('[') {
        let start = at + relative;
        out.text.push_str(&text[at..start]);
        if text[start..].starts_with("[sound:") {
            let name_start = start + 7;
            let has_closing = last_bracket
                .get_or_insert_with(|| text.rfind(']'))
                .is_some_and(|last| last >= name_start);
            if has_closing
                && let Some(relative_end) = text[name_start..].find(']')
                && relative_end > 0
            {
                let end = name_start + relative_end;
                if mode == Transform::Browser {
                    out.text.push('🔉');
                    out.text.push_str(&text[name_start..end]);
                    out.text.push('🔉');
                } else if mode == Transform::Extract {
                    marker(
                        &mut out,
                        side,
                        AvTag::Sound {
                            name: meguri_text::entities::decode_text(&text[name_start..end]).into_owned(),
                        },
                    );
                }
                at = end + 1;
                continue;
            }
        }
        if text[start..].starts_with("[anki:")
            && let Some(tag) = directive(text, start, index.get_or_insert_with(|| Index::new(text)))
        {
            if mode == Transform::Browser && tag.name == "tts" {
                out.text.push('💬');
                out.text.push_str(tag.content);
                out.text.push('💬');
            } else if mode == Transform::Remove && tag.name == "tts" {
                // Omit the entire directive, including its opaque content.
            } else if tag.name == "tts" {
                let language = tag
                    .options
                    .iter()
                    .find(|(key, _)| *key == "lang")
                    .map_or("", |(_, value)| *value);
                if language.is_empty() {
                    out.text.push_str("[tts: lang not set]");
                } else {
                    marker(
                        &mut out,
                        side,
                        AvTag::Tts {
                            language: language.into(),
                            content: tag.content.into(),
                        },
                    );
                }
            } else {
                normal(&mut out.text, &tag);
            }
            at = tag.end;
            continue;
        }
        out.text.push('[');
        at = start + 1;
    }
    out.text.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_preserve_plain_sound_and_mixed_directives() {
        let plain = "<div class=\"card\">Hello &amp; world</div>";
        assert_eq!(
            extract(plain, AvSide::Question),
            ExtractedSide {
                text: plain.to_owned(),
                av: Vec::new(),
            }
        );

        let sound_only = "<p class=\"a\">hi [sound:a&amp;b.mp3] [sound:] [sound:unclosed";
        assert_eq!(
            extract(sound_only, AvSide::Answer),
            ExtractedSide {
                text: "<p class=\"a\">hi [anki:play:a:0] [sound:] [sound:unclosed".to_owned(),
                av: vec![AvTag::Sound {
                    name: "a&b.mp3".to_owned()
                }],
            }
        );

        let mixed = "pre [sound:x.mp3] mid [anki:tts lang=\"en_US\"]hello[/anki:tts] post";
        assert_eq!(
            extract(mixed, AvSide::Question),
            ExtractedSide {
                text: "pre [anki:play:q:0] mid [anki:play:q:1] post".to_owned(),
                av: vec![
                    AvTag::Sound { name: "x.mp3".to_owned() },
                    AvTag::Tts {
                        language: "en_US".to_owned(),
                        content: "hello".to_owned(),
                    },
                ],
            }
        );
    }

    #[test]
    fn unclosed_and_empty_sound_runs_preserve_input() {
        let unclosed = "[sound:".repeat(10_000);
        let empty = "[sound:]".repeat(10_000);
        let out_unclosed = extract(&unclosed, AvSide::Question);
        let out_empty = extract(&empty, AvSide::Question);
        assert_eq!(out_unclosed.text, unclosed);
        assert!(out_unclosed.av.is_empty());
        assert_eq!(out_empty.text, empty);
        assert!(out_empty.av.is_empty());
    }
}
