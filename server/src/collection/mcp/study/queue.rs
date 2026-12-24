// SPDX-License-Identifier: MIT
//! W14's scheduler adapter. The caller owns authority, transaction, receipts
//! and the in-memory session. No connection or card data escapes a request.
mod day;
mod effects;
mod overview;
mod projection;
mod states;

use crate::{Error, Result};
use meguri_model::{card::Card, ids::{CardId, DeckId}};
use meguri_sched::{answer::Rating, model::sched_config::SchedConfig, queue::Counts};
use meguri_storage::{ReadRows, paging::BorrowedRows};
use rusqlite::Connection;
use serde_json::{Value, json};

fn storage(_: impl std::fmt::Display) -> Error { Error::new("storage_unavailable") }
fn invalid() -> Error { Error::new("invalid_request") }
fn missing() -> Error { Error::new("not_found") }
fn unsupported() -> Error { Error::new("preset_unsupported") }
fn id(value: &Value) -> Result<i64> {
    value.as_str().and_then(|v| v.parse::<i64>().ok()).filter(|v| *v > 0).ok_or_else(invalid)
}
fn counts(value: Counts) -> Value {
    json!({"new":value.new,"learning":value.learning,"review":value.review})
}
fn register(c: &Connection) -> Result<()> {
    meguri_search::sqlfns::register(c).map_err(storage)?;
    meguri_sched::sqlfns::register(c).map_err(storage)
}

pub(super) fn overview(c: &Connection, now: i64, west: i32, generation: &str) -> Result<Value> {
    register(c)?;
    overview::read(c, now, west, generation)
}

/// Separate explicit publication: a read or a session start never enables FSRS.
/// Transport serializes this with session admission and generation validation.
pub(super) fn prepare(c: &Connection, now: i64) -> Result<()> {
    effects::prepare(c, now).map_err(|_| Error::new("fsrs_prepare_failed"))
}

/// Scope-specific admission is also checked in the first head, since this
/// interface deliberately does not receive the selected scope.
pub(super) fn start(c: &Connection, now: i64, west: i32) -> Result<()> {
    register(c)?;
    let rows = BorrowedRows(c);
    if !SchedConfig::new(&rows).fsrs().map_err(storage)? {
        return Err(Error::new("fsrs_policy_pending"));
    }
    states::validate_easy_days(&rows)?;
    day::maintain(c, now, west)
}

pub(super) fn head(c: &Connection, now: i64, west: i32, scope: &Value, keep: Option<&str>) -> Result<Value> {
    register(c)?;
    let mut projection = projection::Projection::read(c, now, west, scope, keep)?;
    projection.head(c, now, west)
}

pub(super) fn answer(c: &Connection, now: i64, west: i32, scope: &Value, request: &Value) -> Result<Value> {
    register(c)?;
    let card_id = CardId(id(&request["card_id"])?);
    let rating = match request["rating"].as_str() {
        Some("again") => Rating::Again, Some("hard") => Rating::Hard,
        Some("good") => Rating::Good, Some("easy") => Rating::Easy,
        _ => return Err(invalid()),
    };
    let taken = request["taken_milliseconds"].as_u64().ok_or_else(invalid)?;
    let answered_at = request["answered_at"].as_i64().ok_or_else(invalid)?.min(now);
    // Transport supplies only its bound shown card. C4 permits keeping it after
    // a rebuild, but this projection still checks current database eligibility.
    let mut projection = projection::Projection::read(c, now, west, scope, request["card_id"].as_str())?;
    let current = projection.entries(now).first().cloned();
    if current.as_ref().is_none_or(|(_, entry)| entry.id != card_id) {
        return Ok(json!({"result":"not_current","head":projection.head(c,now,west)?}));
    }
    let rows = BorrowedRows(c);
    let card = rows.card(card_id).map_err(storage)?.ok_or_else(missing)?;
    let prediction = states::Prediction::read(c, &card, now, &projection, west)?;
    let rendered = super::render::card(c, &card, now)?;
    if request["state_token"].as_str() != Some(prediction.token.as_str())
        || request["render_key"].as_str() != rendered["render_key"].as_str()
    {
        return Ok(json!({"result":"changed","head":projection.head(c,now,west)?}));
    }
    let mut next_scope = scope.clone();
    if let Some(done) = next_scope.get_mut("done").and_then(Value::as_array_mut) {
        done.push(Value::String(card_id.0.to_string()));
    }
    if projection.practice {
        // Practice is the only entirely ephemeral selection: no history, day
        // marker, counters or publication stamp, for any of the four buttons.
        return Ok(json!({"result":"accepted","head":head(c,now,west,&next_scope,None)?,
            "day_changed":false,"time_limit_reached":false,"leech":null}));
    }
    // Rejecting an offer above writes nothing, including day maintenance.
    // Timing/issued-offer and last-answer floors are enforced by transport
    // before entering this function. States use receipt time (W14.4).
    let chosen = meguri_sched::ops::grade_now::select(&prediction.states, rating);
    let plan = meguri_sched::answer::plan(&card, prediction.states.current, &chosen,
        &prediction.preset, prediction.retention, projection.day.today, answered_at, taken)
        .map_err(|_| invalid())?;
    day::maintain(c, now, west)?;
    let buried = effects::answer(c, now, projection.day.today, &card, &prediction, &chosen, &plan, rating)?;
    projection.accept(&card, &plan.card, chosen.state, &buried, now)?;
    // The accepted head uses P4/P5, not a fresh gather of its just-written
    // learning timestamp. Custom selection additionally excludes the accepted id.
    projection.exclude_done(&next_scope);
    let leech = plan.leech.then(|| json!({"card_id":card.id.0.to_string(),
        "question":meguri_text::html::strip_markup(rendered["question_html"].as_str().unwrap_or_default()),
        "lapses":plan.card.lapses,"suspended":plan.suspended}));
    Ok(json!({"result":"accepted","head":projection.head(c,now,west)?,
        "day_changed":false,"time_limit_reached":false,"leech":leech}))
}

#[cfg(test)]
mod tests;
