// SPDX-License-Identifier: MIT
//! Read-only W14 card rendering. Scheduling belongs to queue, media IO to the
//! transport. Browse editor revisions remain separate from study deletion.
mod media;
#[cfg(test)]
mod tests;

use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use meguri_model::{card::Card, notetype::Notetype, proto::deck::DeckKind};
use meguri_sched::model::card_sched::CardSched;
use meguri_storage::paging::ReadRows;
use meguri_template::{
    CardSpecials, FieldMap, NodeKind, ParsedTemplate, card::RenderMode, display, type_answer,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const MAX_HTML: usize = 1024 * 1024;
const RENDER_TIME: Duration = Duration::from_millis(250);
const FALLBACK_TEXT: usize = 16 * 1024;

fn missing() -> Error {
    Error::new("not_found")
}
fn unreadable() -> Error {
    Error::new("invalid_request")
}
fn storage(_: meguri_storage::StorageError) -> Error {
    Error::new("storage_unavailable")
}

/// Study deletion uses the same exact note/notetype/sibling revision as actions.
/// The Browse editor obtains its separate account-bound signed revision via W12.
pub(super) fn card(c: &Connection, card: &Card, _now: i64) -> Result<Value> {
    let started = Instant::now();
    let rows = meguri_storage::paging::BorrowedRows(c);
    let note = rows
        .note(card.note_id)
        .map_err(storage)?
        .ok_or_else(missing)?;
    let nt = rows
        .notetype(note.notetype_id)
        .map_err(storage)?
        .ok_or_else(missing)?;
    let cloze = nt.config.kind == 1;
    let template = if cloze {
        nt.templates.first()
    } else {
        nt.templates.iter().find(|t| t.ord == u32::from(card.ord))
    }
    .ok_or_else(missing)?;
    let values: Vec<_> = note.field_values().collect();
    if values.len() != nt.fields.len() {
        return Err(unreadable());
    }
    let home = CardSched::new(card).home_deck();
    let deck = rows.deck(home).map_err(storage)?;
    let deck_name = deck.as_ref().map(|d| d.human_name());
    let tags = super::super::read::tag_list(&note.tags);
    let specials = CardSpecials {
        ord: u32::from(card.ord),
        notetype_name: &nt.name,
        template_name: &template.name,
        deck_name: deck_name.as_deref(),
        flags: i64::from(card.flags),
        card_id: card.id.0,
        tags: &tags,
    };
    let revision = super::operations::note_revision(c, card.note_id.0)?;
    let count: i64 = c.query_row(
        "SELECT count(*) FROM cards WHERE nid=?1",
        [card.note_id.0],
        |r| r.get(0),
    )?;
    let hide = rows
        .config_value("hideAudioPlayButtons")
        .map_err(storage)?
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let review_extra = rows
        .config_value("reviewExtra")
        .map_err(storage)?
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let autoplay = match deck.as_ref().map(|d| &d.kind.kind) {
        Some(DeckKind::Normal(d)) => rows
            .deck_config(d.config_id.into())
            .map_err(storage)?
            .map(|p| !p.config.disable_autoplay)
            .unwrap_or(true),
        _ => true,
    };
    let source_bytes = template
        .config
        .q_format
        .len()
        .saturating_add(template.config.a_format.len())
        .saturating_add(nt.config.css.len())
        .saturating_add(review_extra.len());
    let mut rendered = if started.elapsed() > RENDER_TIME
        || source_bytes > MAX_HTML
        || note.fields.len() > MAX_HTML
    {
        fallback(&note.fields)
    } else {
        let fields = FieldMap::new(
            nt.fields
                .iter()
                .zip(&values)
                .map(|(f, v)| (f.name.as_str(), *v)),
            &specials,
        );
        let q = ParsedTemplate::parse(&template.config.q_format);
        let a = ParsedTemplate::parse(&template.config.a_format);
        if started.elapsed() > RENDER_TIME
            || input_over_budget(&q, &a, &fields, &nt.config.css, review_extra.len())
        {
            fallback(&note.fields)
        } else {
            sides(&q, &a, &fields, &nt, &values, cloze, hide, &review_extra)?
        }
    };
    if rendered.bytes() > MAX_HTML || started.elapsed() > RENDER_TIME {
        rendered = fallback(&note.fields);
    }
    let mut result = json!({
        "card_id": card.id.0.to_string(), "note_id": card.note_id.0.to_string(),
        "note_revision": revision,
        "flag": card.user_flag(), "marked": tags.iter().any(|t| t.eq_ignore_ascii_case("marked")),
        "note_card_count": count, "question_html": rendered.question,
        "answer_html": rendered.answer, "css": rendered.css,
        // Frame-only HTML, unchanged from the snapshot. The isolated runtime
        // must parse it once after #qa in each fresh document, never on reveal
        // or in the trusted account DOM (W14.6, card-runtime C2.3).
        "review_extra": rendered.review_extra,
        "body_class": format!("card card{}", u32::from(card.ord) + 1),
        "typed_answer": rendered.type_in.is_some(), "media": rendered.media,
        "audio": {"question": rendered.question_audio, "answer": rendered.answer_audio, "autoplay": autoplay},
    });
    if let Some(descriptor) = rendered.type_in {
        result["typed_correct"] = json!(type_answer::expected_text(&descriptor.expected));
        result["typed_mode"] = json!(match descriptor.mode {
            type_answer::Mode::Plain => "plain",
            type_answer::Mode::Nc => "nc",
        });
        result["typed_case_insensitive"] = json!(descriptor.case_insensitive);
        result["typed_font"] = json!(descriptor.font);
        result["typed_size"] = json!(descriptor.size);
    }
    // Hash only display identity, not scheduler state, collection stamps, time,
    // or an account's MAC. Note stamps catch edits changed back to old content.
    let mut hash = Sha256::new();
    hash.update(b"meguri-web-card-render-v1\0");
    hash.update(revision);
    // Effective settings invalidate even an inert fallback or a silent card.
    hash.update(serde_json::to_vec(&(hide, &review_extra)).map_err(|_| unreadable())?);
    hash.update(serde_json::to_vec(&result).map_err(|_| unreadable())?);
    result["render_key"] = json!(URL_SAFE_NO_PAD.encode(hash.finalize()));
    Ok(result)
}

struct Sides {
    question: String,
    answer: String,
    css: String,
    review_extra: String,
    type_in: Option<type_answer::Descriptor>,
    media: Vec<String>,
    question_audio: Vec<Value>,
    answer_audio: Vec<Value>,
}
impl Sides {
    fn bytes(&self) -> usize {
        self.question
            .len()
            .saturating_add(self.answer.len())
            .saturating_add(self.css.len())
            .saturating_add(self.review_extra.len())
            .saturating_add(
                self.type_in
                    .as_ref()
                    .map_or(0, |d| d.expected.len().saturating_add(d.font.len())),
            )
    }
}

#[allow(clippy::too_many_arguments)]
fn sides(
    q: &ParsedTemplate,
    a: &ParsedTemplate,
    fields: &FieldMap,
    nt: &Notetype,
    values: &[&str],
    cloze: bool,
    hide: bool,
    review_extra: &str,
) -> Result<Sides> {
    let comparable = meguri_template::card::render(q, a, fields, cloze, RenderMode::Review);
    let display = display::compose(
        &comparable,
        &nt.config.css,
        fields.ord(),
        display::RenderHost {
            hide_play_buttons: hide,
            ..Default::default()
        },
    );
    let mut question = web_controls(&display.question, &display.question_replay_ids);
    let mut answer = web_controls(&display.answer, &display.answer_replay_ids);
    let typed_fields: Vec<_> = nt
        .fields
        .iter()
        .zip(values)
        .map(|(f, v)| type_answer::Field {
            name: &f.name,
            value: v,
            font: &f.config.font_name,
            size: f.config.font_size,
        })
        .collect();
    // Keep markers in the wire HTML: the isolated runtime replaces them. The
    // shared resolver determines the expected field, including cloze/nc/ci.
    let (typed_question, descriptor) = type_answer::question(
        &question,
        q,
        &typed_fields,
        fields.card_number(),
        type_answer::WarningForm::Display,
        true,
    )
    .map_err(|_| unreadable())?;
    if descriptor.is_none() {
        question = typed_question;
        answer = type_answer::answer(&answer, None, "");
    }
    let media = media::references(&question, &answer, &nt.config.css, review_extra);
    // The usual card carries CSS separately. If a display marker in the CSS
    // changed it, retain the composed whole-side form so native transform order
    // remains intact, including type markers authored inside a style block.
    let prefix = format!("<style>{}</style>", nt.config.css);
    let css = if question.starts_with(&prefix) && answer.starts_with(&prefix) {
        question.drain(..prefix.len());
        answer.drain(..prefix.len());
        nt.config.css.clone()
    } else {
        String::new()
    };
    Ok(Sides {
        question,
        answer,
        css,
        review_extra: review_extra.to_owned(),
        type_in: descriptor,
        media,
        question_audio: media::audio(&comparable.question_av),
        answer_audio: media::audio(&comparable.answer_av),
    })
}

fn web_controls(html: &str, owned: &[String]) -> String {
    // Edit positively owned generated anchors only. Authored lookalikes and
    // scripts stay byte-for-byte; no WebKit bridge is shipped to the browser.
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    for id in owned {
        let needle = format!("id=\"{id}\"");
        let Some(found) = html[at..].find(&needle).map(|n| n + at) else {
            continue;
        };
        let Some(end) = html[found..].find('>').map(|n| n + found) else {
            continue;
        };
        let tag = &html[found..end];
        let prefix = "onclick=\"pycmd('play:";
        let Some(command) = tag.find(prefix) else {
            continue;
        };
        let start = command + prefix.len();
        let Some(close) = tag[start..].find("'); return false;\"").map(|n| n + start) else {
            continue;
        };
        let Some((side, index)) = tag[start..close].split_once(':') else {
            continue;
        };
        if !matches!(side, "q" | "a")
            || index.is_empty()
            || !index.bytes().all(|b| b.is_ascii_digit())
        {
            continue;
        }
        out.push_str(&html[at..found + command]);
        out.push_str(&format!(
            "data-side=\"{}\" data-audio-index=\"{index}\"",
            if side == "q" { "question" } else { "answer" }
        ));
        at = found + close + "'); return false;\"".len();
    }
    out.push_str(&html[at..]);
    out
}

// Count replacement expansion before rendering, including repeated FrontSide.
// A deliberately generous filter allowance bounds transient work as well as
// final output; very large authored cards use the text path.
fn input_over_budget(
    q: &ParsedTemplate,
    a: &ParsedTemplate,
    fields: &FieldMap,
    css: &str,
    extra_bytes: usize,
) -> bool {
    fn estimate(t: &ParsedTemplate, f: &FieldMap, front: usize) -> usize {
        t.nodes()
            .iter()
            .fold(t.source().len(), |n, node| match &node.kind {
                NodeKind::Replacement { key, filters } => {
                    let bytes = if key == "FrontSide" {
                        front
                    } else {
                        f.get(key).map_or(0, str::len)
                    };
                    let mut growth = 1 + filters.len().saturating_mul(16);
                    if filters.iter().any(|f| f == "cloze") {
                        growth = growth.max(cloze_growth(f.get(key).unwrap_or("")));
                    }
                    n.saturating_add(bytes.saturating_add(256).saturating_mul(growth))
                }
                _ => n,
            })
    }
    let front = estimate(q, fields, 0);
    front
        .saturating_add(estimate(a, fields, front))
        .saturating_add(css.len().saturating_mul(2))
        .saturating_add(extra_bytes)
        > MAX_HTML
}

/// Each open cloze on the front encodes everything below it again, about six
/// bytes for a punctuation character and then three times more per level
/// (`render/cloze` C12, at most ten levels). The renderer has no cap of its own
/// and the size check follows it, so refuse hostile nesting before rendering.
fn cloze_growth(field: &str) -> usize {
    let bytes = field.as_bytes();
    let (mut at, mut open, mut deepest) = (0usize, 0u32, 0u32);
    while at < bytes.len() {
        if bytes[at..].starts_with(b"{{c") {
            open += 1;
            deepest = deepest.max(open);
            at += 3;
        } else if bytes[at..].starts_with(b"}}") {
            open = open.saturating_sub(1);
            at += 2;
        } else {
            at += 1;
        }
    }
    if deepest < 2 { 1 } else { 8 * 3usize.pow(deepest.min(10) - 1) }
}

fn fallback(fields: &str) -> Sides {
    // Strip executable/hidden markup before escaping, and cap before projection
    // as well as afterwards. Truncate only at UTF-8 boundaries.
    let mut end = fields.len().min(FALLBACK_TEXT);
    while !fields.is_char_boundary(end) {
        end -= 1;
    }
    let text = super::super::browse::visible_text(&fields[..end].replace('\u{1f}', "\n"));
    let html = format!(
        "<p>This card is too large or took too long to render. Its text is shown below.</p><pre>{}</pre>",
        htmlescape::encode_minimal(&text)
    );
    Sides {
        question: html.clone(),
        answer: html,
        css: String::new(),
        review_extra: String::new(),
        type_in: None,
        media: vec![],
        question_audio: vec![],
        answer_audio: vec![],
    }
}
