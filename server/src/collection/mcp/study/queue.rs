// SPDX-License-Identifier: MIT
//! W14's scheduler adapter. The caller owns authority, transaction, receipts
//! and the in-memory session. No borrowed writer or transaction escapes a request.
mod day;
mod effects;
mod overview;
mod projection;
mod states;
pub(super) mod submitted;

use crate::{Error, Result};
use meguri_model::{
    card::Card,
    ids::{CardId, DeckId},
};
use meguri_sched::{answer::Rating, model::sched_config::SchedConfig, queue::Counts};
use meguri_storage::{ReadRows, paging::BorrowedRows};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The idle observer owns no transaction or publication lock. data_version is
/// connection-local: keep this small read-only connection so commits by every
/// request/native writer are visible, including writes preserving col stamps.
/// Clones share only the observer; each tentative session owns its witness and
/// scheduler state, so failed publication cannot advance the retained cache.
#[derive(Clone)]
struct Observer(Option<Arc<Mutex<Connection>>>);
impl Observer {
    fn open(c: &Connection) -> Result<Self> {
        let connection = if let Some(path) = c.path().filter(|p| !p.is_empty()) {
            let observer = crate::collection::schema::open_mcp(std::path::Path::new(path), false)?;
            observer.pragma_update(None, "cache_size", -16)?;
            observer.pragma_update(None, "mmap_size", 0)?;
            Some(Arc::new(Mutex::new(observer)))
        } else {
            None
        };
        Ok(Self(connection))
    }
    fn version(&self, c: &Connection) -> Result<u64> {
        if let Some(observer) = &self.0 {
            let observer = observer.lock().map_err(storage)?;
            let version: i64 = observer
                .pragma_query_value(None, "data_version", |r| r.get(0))
                .map_err(storage)?;
            u64::try_from(version).map_err(storage)
        } else {
            Ok(c.total_changes())
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
struct DatabaseState {
    col: (i64, i64, i64, i64),
    schema: i64,
    version: u64,
}
impl DatabaseState {
    fn read(c: &Connection, observer: &Observer) -> Result<Self> {
        let col = c.query_row("SELECT crt,mod,scm,usn FROM col WHERE id=1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        let schema = c.pragma_query_value(None, "schema_version", |r| r.get(0))?;
        Ok(Self {
            col,
            schema,
            version: observer.version(c)?,
        })
    }
}
#[derive(Clone)]
pub(crate) struct Retained {
    projection: projection::Projection,
    observer: Observer,
    database: DatabaseState,
    scope: Value,
    west: i32,
    observed_changes: u64,
}
impl Retained {
    pub(crate) fn bytes(&self) -> usize {
        self.projection
            .retained_bytes()
            .saturating_add(32 * 1024)
            .saturating_add(
                serde_json::to_vec(&self.scope).map_or(usize::MAX, |v| v.len().saturating_mul(4)),
            )
    }
    fn bounded(&self) -> Result<()> {
        if self.bytes() > 8 * 1024 * 1024 {
            return Err(storage("retained queue limit"));
        }
        Ok(())
    }
    /// Called only after collection COMMIT under publication. Do not mask a
    /// write made after the last projection (settings, for example).
    pub(crate) fn published(slot: &mut Option<Self>, c: &Connection) -> Result<()> {
        if let Some(state) = slot {
            let database = DatabaseState::read(c, &state.observer)?;
            if state.observed_changes != c.total_changes()
                || state.database.col != database.col
                || state.database.schema != database.schema
            {
                *slot = None;
            } else {
                state.database = database;
            }
        }
        Ok(())
    }
}
fn retained<'a>(
    c: &Connection,
    now: i64,
    west: i32,
    scope: &Value,
    keep: Option<&str>,
    slot: &'a mut Option<Retained>,
) -> Result<&'a mut Retained> {
    let observer = match slot.as_ref() {
        Some(s) => s.observer.clone(),
        None => Observer::open(c)?,
    };
    let database = DatabaseState::read(c, &observer)?;
    let day = day::read(c, now, west)?;
    let rebuild = slot.as_ref().is_none_or(|s| {
        s.database != database
            || s.scope != *scope
            || s.west != west
            || s.projection.day.today != day.today
            || s.projection.day.next_day_at != day.next_day_at
    });
    if rebuild {
        let state = Retained {
            projection: projection::Projection::read(c, now, west, scope, keep)?,
            observer,
            database,
            scope: scope.clone(),
            west,
            observed_changes: c.total_changes(),
        };
        state.bounded()?;
        *slot = Some(state);
    }
    let state = slot
        .as_mut()
        .ok_or_else(|| storage("missing retained queue"))?;
    state.projection.keep(keep);
    state.observed_changes = c.total_changes();
    Ok(state)
}

fn storage(_: impl std::fmt::Display) -> Error {
    Error::new("storage_unavailable")
}
fn invalid() -> Error {
    Error::new("invalid_request")
}
fn missing() -> Error {
    Error::new("not_found")
}
fn unsupported() -> Error {
    Error::new("preset_unsupported")
}
fn id(value: &Value) -> Result<i64> {
    value
        .as_str()
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|v| *v > 0)
        .ok_or_else(invalid)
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

pub(super) fn maintain(c: &Connection, now: i64, west: i32) -> Result<()> {
    day::maintain(c, now, west)
}

pub(super) fn head(
    c: &Connection,
    now: i64,
    west: i32,
    scope: &Value,
    keep: Option<&str>,
    slot: &mut Option<Retained>,
) -> Result<Value> {
    register(c)?;
    retained(c, now, west, scope, keep, slot)?
        .projection
        .head(c, now, west)
}

pub(super) fn answer(
    c: &Connection,
    now: i64,
    west: i32,
    scope: &Value,
    request: &Value,
    slot: &mut Option<Retained>,
) -> Result<Value> {
    register(c)?;
    let card_id = CardId(id(&request["card_id"])?);
    let rating = match request["rating"].as_str() {
        Some("again") => Rating::Again,
        Some("hard") => Rating::Hard,
        Some("good") => Rating::Good,
        Some("easy") => Rating::Easy,
        _ => return Err(invalid()),
    };
    let taken = request["taken_milliseconds"].as_u64().ok_or_else(invalid)?;
    let answered_at = request["answered_at"]
        .as_i64()
        .ok_or_else(invalid)?
        .min(now);
    // Reuse the exact queue/cache which supplied the labels. Rebuild only when
    // its database/day/scope witness changed; C4 then retains an eligible head.
    let state = retained(c, now, west, scope, request["card_id"].as_str(), slot)?;
    let projection = &mut state.projection;
    let current = projection.entries(now).first().cloned();
    if current
        .as_ref()
        .is_none_or(|(_, entry)| entry.id != card_id)
    {
        return Ok(json!({"result":"not_current","head":projection.head(c,now,west)?}));
    }
    let rows = BorrowedRows(c);
    let card = rows.card(card_id).map_err(storage)?.ok_or_else(missing)?;
    let prediction = states::Prediction::read(c, &card, now, &projection, west)?;
    let rendered = super::render::card(c, &card, now)?;
    let state_token = prediction.wire_token(projection.practice);
    if request["state_token"].as_str() != Some(state_token.as_str())
        || request["render_key"].as_str() != rendered["render_key"].as_str()
    {
        return Ok(json!({"result":"changed","head":projection.head(c,now,west)?}));
    }
    if projection.practice {
        let mut next_scope = scope.clone();
        if let Some(done) = next_scope.get_mut("done").and_then(Value::as_array_mut) {
            done.push(Value::String(card_id.0.to_string()));
        }
        // Practice is the only entirely ephemeral selection: no history, day
        // marker, counters or publication stamp, for any of the four buttons.
        projection.exclude_done(&next_scope);
        let head = projection.head(c, now, west)?;
        state.scope = next_scope;
        state.bounded()?;
        return Ok(json!({"result":"accepted","head":head,
            "day_changed":false,"time_limit_reached":false,"leech":null}));
    }
    // Rejecting an offer above writes nothing, including day maintenance.
    // Timing/issued-offer and last-answer floors are enforced by transport
    // before entering this function. States use receipt time (W14.4).
    let chosen = meguri_sched::ops::grade_now::select(&prediction.states, rating);
    // Counters and sibling burial read the queue, so grade the restored card.
    day::maintain(c, now, west)?;
    let card = day::offered(rows.card(card_id).map_err(storage)?.ok_or_else(missing)?);
    let plan = meguri_sched::answer::plan(
        &card,
        prediction.states.current,
        &chosen,
        &prediction.preset,
        prediction.retention,
        projection.day.today,
        answered_at,
        taken,
    )
    .map_err(|_| invalid())?;
    let buried = effects::answer(
        c,
        now,
        answered_at,
        projection.day.today,
        &card,
        &prediction,
        &chosen,
        &plan,
        rating,
    )?;
    projection.accept(&card, &plan.card, chosen.state, &buried, now)?;
    // The accepted head uses P4/P5, not a fresh gather of its just-written
    // learning timestamp. Graded custom study keeps scheduler repetitions.
    let leech = plan.leech.then(|| json!({"card_id":card.id.0.to_string(),
        "question":meguri_text::html::strip_markup(rendered["question_html"].as_str().unwrap_or_default()),
        "lapses":plan.card.lapses,"suspended":plan.suspended}));
    let head = projection.head(c, now, west)?;
    state.database = DatabaseState::read(c, &state.observer)?;
    state.observed_changes = c.total_changes();
    state.bounded()?;
    Ok(json!({"result":"accepted","head":head,
        "day_changed":false,"time_limit_reached":false,"leech":leech}))
}

#[cfg(test)]
mod tests;
