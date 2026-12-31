// SPDX-License-Identifier: MIT
//! W14 synchronous collection transport boundary. HTTP and publication ownership
//! live in accounts::study; scheduler/render/operation modules share its writer.
mod history;
mod input;
mod operations;
mod queue;
pub(crate) mod recovery;
mod render;
pub(crate) mod session;
pub(crate) mod submit;
use crate::{Error, Result};
pub(crate) use history::Capture;
use rusqlite::Connection;
use serde_json::{Value, json};
use session::Session;

// Docker study is available in production as well as the integration suite.
pub(crate) const AVAILABLE: bool = true;
pub(crate) fn route(path: &str) -> Option<&str> {
    path.strip_prefix("/api/me/study/").filter(|n| {
        matches!(
            *n,
            "overview"
                | "prepare"
                | "start"
                | "resume"
                | "refresh"
                | "answer"
                | "action"
                | "undo"
                | "redo"
                | "deck-action"
                | "custom"
                | "card-info"
                | "settings"
                | "end"
                | "media"
        )
    })
}
#[derive(Clone)]
pub(crate) struct Request {
    pub name: String,
    pub value: Value,
    pub received: i64,
}
impl Request {
    pub fn parse(name: &str, bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            name: name.into(),
            value: input::parse(name, bytes)?,
            received: (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64,
        })
    }
    pub fn writes(&self) -> bool {
        matches!(
            self.name.as_str(),
            "prepare" | "start" | "answer" | "action" | "undo" | "redo" | "deck-action" | "custom"
        ) || self.name == "edit"
            || (self.name == "settings"
                && self.value["changes"]
                    .as_object()
                    .is_some_and(|m| !m.is_empty()))
    }
    pub fn durable(&self) -> bool {
        matches!(
            self.name.as_str(),
            "answer" | "action" | "undo" | "redo" | "deck-action" | "custom"
        )
    }
    pub fn receipt(&self) -> Result<(String, [u8; 32])> {
        let id = if self.name == "answer" {
            text(&self.value, "answer_id")?.into()
        } else if matches!(self.name.as_str(), "action" | "custom" | "deck-action") {
            text(&self.value, "action_id")?.into()
        } else if matches!(self.name.as_str(), "undo" | "redo") {
            format!("{}:{}", self.name, text(&self.value, "step_id")?)
        } else {
            crate::crypto::random_token()?
        };
        let encoded = serde_json::to_vec(&json!([self.name, self.value]))
            .map_err(|_| Error::new("invalid_request"))?;
        Ok((id, crate::crypto::digest(&encoded)))
    }
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().ok_or_else(|| Error::new("invalid_request"))
}
pub(crate) fn error(e: Error) -> Error {
    match e.code {
        "busy" => Error::new("collection_busy"),
        "invalid_input" => Error::new("invalid_request"),
        "conflict" => Error::new("note_conflict"),
        "unsupported_collection" | "result_too_large" => Error::new("storage_unavailable"),
        _ => e,
    }
}
pub(crate) fn sql_error(e: rusqlite::Error) -> Error {
    error(super::sql_error(e))
}
pub(crate) fn day(c: &Connection, now: i64, west: i32) -> Result<meguri_sched::timing::SchedDay> {
    use meguri_sched::timing::{DayInputs, creation_offset, rollover_hour, sched_day};
    let crt = c.query_row("SELECT crt FROM col WHERE id=1", [], |r| r.get(0))?;
    let creation = super::write::config(c, "creationOffset")?;
    let rollover = super::write::config(c, "rollover")?;
    let offset = meguri_model::clock::UtcOffset::from_seconds(-west * 60)
        .ok_or_else(|| Error::new("invalid_request"))?;
    Ok(sched_day(&DayInputs {
        crt,
        creation_offset: creation_offset(creation.as_ref().and_then(Value::as_i64).map(i128::from)),
        offset,
        rollover_hour: rollover_hour(rollover.as_ref().and_then(Value::as_i64).map(i128::from))
            .unwrap_or(4),
        now: now.div_euclid(1000),
    }))
}
pub(crate) fn active<'a>(
    slot: &'a mut Option<Session>,
    generation: &str,
    epoch: i64,
    sign_in: &[u8; 32],
    request: &Request,
    allow_reauth: bool,
) -> Result<&'a mut Session> {
    let s = slot.as_mut().ok_or_else(|| Error::new("session_gone"))?;
    if s.generation != generation || s.epoch != epoch {
        return Err(Error::new("generation_changed"));
    }
    if request.value["session_id"] != s.id {
        return Err(Error::new("session_gone"));
    }
    if &s.sign_in != sign_in && !allow_reauth {
        return Err(Error::new("session_gone"));
    }
    s.touched = std::time::Instant::now();
    Ok(s)
}
pub(crate) fn project(
    c: &Connection,
    s: &mut Session,
    now: i64,
    west: i32,
    keep: Option<&str>,
) -> Result<bool> {
    let d = day(c, now, west)?;
    let changed = d.today != s.day;
    if changed {
        s.clear_history();
        s.day = d.today;
    }
    s.west = west;
    let head = queue::head(c, now, west, &s.scope, keep, &mut s.queue)?;
    issue(c, s, now, west, head)?;
    Ok(changed)
}
fn issue(c: &Connection, s: &mut Session, now: i64, west: i32, mut head: Value) -> Result<()> {
    if serde_json::to_vec(&s.scope)
        .map_err(|_| Error::new("storage_unavailable"))?
        .len()
        > 2 * 1024 * 1024
    {
        return Err(Error::new("storage_unavailable"));
    }
    if !head["cards"]
        .as_array()
        .is_some_and(|cards| cards.len() <= 3)
    {
        return Err(Error::new("storage_unavailable"));
    }
    head["server_now"] = json!(now);
    head["undo"] = s.undo.last().map(|s| s.label()).unwrap_or(Value::Null);
    head["redo"] = s.redo.last().map(|s| s.label()).unwrap_or(Value::Null);
    if serde_json::to_vec(&head)
        .map_err(|_| Error::new("storage_unavailable"))?
        .len()
        > 4 * 1024 * 1024
    {
        return Err(Error::new("storage_unavailable"));
    }
    s.siblings.clear();
    if let Some(cards) = head["cards"].as_array() {
        for card in cards {
            let note = text(card, "note_id")?.to_owned();
            let mut q = c.prepare(
                "SELECT CAST(id AS TEXT) FROM cards WHERE nid=?1 ORDER BY id LIMIT 10001",
            )?;
            let siblings = q
                .query_map([&note], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if siblings.len() > 10000 {
                return Err(Error::new("storage_unavailable"));
            }
            s.siblings.insert(note, siblings);
        }
    }
    s.time_limit = super::write::config(c, "timeLim")?
        .and_then(|v| v.as_u64())
        .filter(|n| *n > 0 && *n <= u64::from(u32::MAX));
    s.day_boundary = day(c, now, west)?.next_day_at.saturating_mul(1000);
    if s.day_boundary <= now {
        s.day_boundary = (now.div_euclid(1000) + 1) * 1000;
    }
    s.head = head;
    s.issued = now;
    s.touched = std::time::Instant::now();
    Ok(())
}
fn keep(s: &Session) -> Option<String> {
    s.head["cards"][0]["card_id"].as_str().map(str::to_owned)
}
// Non-card queue metadata survives a reload or compact receipt. Live sessions
// always retain their full server-owned selection, practice mode and totals.
fn started(s: &Session, resumed: bool) -> Value {
    let mut value = s.started(resumed);
    value["recovery"] = if s.scope["custom"]["kind"] == "practice" {
        json!({"practice_deck_id":s.scope["deck_id"]})
    } else if let Some(deck) = s.scope.get("deck_id") {
        json!({"scope":{"deck_id":deck}})
    } else {
        json!({"scope":{"all":true}})
    };
    value
}
pub(crate) fn run(
    c: &Connection,
    now: i64,
    generation: &str,
    epoch: i64,
    sign_in: [u8; 32],
    request: &Request,
    slot: &mut Option<Session>,
    backend: &super::Backend,
    context: &super::Context,
) -> Result<Value> {
    let r = &request.value;
    let name = request.name.as_str();
    let west = r["minutes_west"]
        .as_i64()
        .map(|n| n as i32)
        .or_else(|| {
            slot.as_ref()
                .filter(|s| s.sign_in == sign_in)
                .map(|s| s.west)
        })
        .unwrap_or(0);
    match name {
        "overview" => {
            let mut v = queue::overview(c, now, west, generation)?;
            v["server_now"] = json!(now);
            Ok(v)
        }
        "prepare" => {
            if r["generation"] != generation {
                return Err(Error::new("generation_changed"));
            }
            if super::write::config(c, "fsrs")? == Some(json!(true)) {
                return Ok(Value::Null);
            }
            if slot
                .as_ref()
                .is_some_and(|s| s.generation == generation && s.epoch == epoch)
            {
                return Err(Error::new("collection_busy"));
            }
            queue::prepare(c, now).map_err(|_| Error::new("fsrs_prepare_failed"))?;
            Ok(Value::Null)
        }
        "start" => {
            let resumed = slot.as_ref().is_some_and(|s| {
                s.generation == generation
                    && s.epoch == epoch
                    && s.sign_in == sign_in
                    && s.scope == r["scope"]
            });
            if !resumed {
                queue::start(c, now, west)?;
            }
            if !resumed {
                *slot = Some(Session::new(
                    generation,
                    epoch,
                    sign_in,
                    r["scope"].clone(),
                    west,
                    day(c, now, west)?.today,
                )?);
            }
            let s = slot.as_mut().ok_or_else(|| Error::new("session_gone"))?;
            let keep = keep(s);
            project(c, s, now, west, keep.as_deref())?;
            Ok(started(s, resumed))
        }
        "resume" => {
            if !r["generation"].is_null() && r["generation"] != generation {
                return Err(Error::new("generation_changed"));
            }
            if let Some(s) = slot.as_mut() {
                if s.sign_in != sign_in || (!r["session_id"].is_null() && r["session_id"] != s.id) {
                    return Ok(json!({"result":"displaced"}));
                }
                let keep = keep(s);
                project(c, s, now, west, keep.as_deref())?;
                return Ok(json!({"result":"resumed","started":started(s,true)}));
            }
            // No competing session exists under the account's serialized guard.
            // Rebuild only the current queue; never replay a custom adjustment.
            let recovery = &r["recovery"];
            if recovery.is_null() {
                return Ok(json!({"result":"expired"}));
            }
            if super::write::config(c, "fsrs")? != Some(json!(true)) {
                return Err(Error::new("fsrs_policy_pending"));
            }
            let scope = if let Some(deck) = recovery.get("practice_deck_id") {
                operations::run(
                    c,
                    now,
                    west,
                    "custom",
                    &json!({"deck_id":deck,"custom":{"kind":"practice"}}),
                )?
            } else {
                recovery["scope"].clone()
            };
            if scope.is_null() {
                return Ok(json!({"result":"expired"}));
            }
            let mut s = Session::new(
                generation,
                epoch,
                sign_in,
                scope,
                west,
                day(c, now, west)?.today,
            )?;
            project(c, &mut s, now, west, None)?;
            let value = started(&s, false);
            *slot = Some(s);
            Ok(json!({"result":"resumed","started":value}))
        }
        "custom" => {
            // Practice admission is checked by the custom operation and first
            // projection; its ephemeral selection must not run day maintenance.
            if r["custom"]["kind"] != "practice" {
                queue::start(c, now, west)?;
            }
            let scope = operations::run(c, now, west, name, r)?;
            if scope.is_null() {
                return Ok(json!({"result":"no_cards"}));
            }
            let mut s = Session::new(
                generation,
                epoch,
                sign_in,
                scope,
                west,
                day(c, now, west)?.today,
            )?;
            project(c, &mut s, now, west, None)?;
            let started = started(&s, false);
            *slot = Some(s);
            Ok(json!({"result":"started","started":started}))
        }
        "deck-action" => {
            operations::run(c, now, west, name, r)?;
            Ok(Value::Null)
        }
        "card-info" | "settings" => {
            if name == "settings" && request.writes() && text(r, "generation")? != generation {
                return Err(Error::new("generation_changed"));
            }
            operations::run(c, now, west, name, r)
        }
        "refresh" => {
            let s = active(slot, generation, epoch, &sign_in, request, false)?;
            let old = s.head["cards"]
                .as_array()
                .and_then(|cards| cards.iter().find(|c| c["card_id"] == r["shown_card_id"]))
                .cloned();
            let keep = r["shown_card_id"].as_str();
            let day_changed = project(c, s, now, west, keep)?;
            let shown = match (old, s.head["cards"][0].as_object()) {
                (Some(old), Some(_)) if old["card_id"] == s.head["cards"][0]["card_id"] => {
                    let card = &s.head["cards"][0];
                    if old["render_key"] != card["render_key"] {
                        "redrawn"
                    } else if old["state_token"] != card["state_token"]
                        || old["labels"] != card["labels"]
                    {
                        "relabelled"
                    } else {
                        "unchanged"
                    }
                }
                _ => "gone",
            };
            Ok(
                json!({"head":s.head,"shown":shown,"day_changed":day_changed,"last_answer_id":s.last_answer_id}),
            )
        }
        "answer" => {
            let s = active(slot, generation, epoch, &sign_in, request, false)?;
            if now < s.issued || now < s.last_answer_at {
                return Err(Error::new("clock_inconsistent"));
            }
            let original_issued = s.issued;
            let offered = s.head["cards"][0].clone();
            let boundary = s.day_boundary;
            let shown = keep(s);
            let day_changed = project(c, s, now, west, shown.as_deref())?;
            let current = s.head["cards"][0].clone();
            // The W14 wire token binds C5 and the original displayed intervals,
            // even if refresh or Go back has already replaced the offered head.
            let outcome = if current["card_id"] != r["card_id"] {
                Some("not_current")
            } else if day_changed
                || now >= boundary
                || offered["card_id"] != r["card_id"]
                || offered["state_token"] != r["state_token"]
                || offered["render_key"] != r["render_key"]
                || current["state_token"] != r["state_token"]
                || current["render_key"] != r["render_key"]
                || current["labels"] != offered["labels"]
            {
                Some("changed")
            } else {
                None
            };
            if let Some(result) = outcome {
                return Ok(json!({"result":result,"head":s.head,"session_id":s.id}));
            }
            let mut answer = r.clone();
            let floor = original_issued.max(s.last_answer_at);
            let answered = r["answered_at"]
                .as_i64()
                .ok_or_else(|| Error::new("invalid_request"))?
                .clamp(floor, now);
            answer["answered_at"] = json!(answered);
            let cap = current["max_answer_milliseconds"]
                .as_u64()
                .unwrap_or(60_000);
            let ms = r["taken_milliseconds"].as_u64().unwrap_or(0).min(cap);
            answer["taken_milliseconds"] = json!(ms);
            let mut value = queue::answer(c, now, west, &s.scope, &answer, &mut s.queue)?;
            if value["result"] == "accepted" {
                s.totals.answer(text(r, "card_id")?, ms);
                s.last_answer_id = Some(text(r, "answer_id")?.into());
                s.last_answer_at = answered;
                let crossed = s.time_limit.is_some_and(|limit| {
                    s.totals.milliseconds.saturating_sub(s.timebox_start)
                        >= limit.saturating_mul(1000)
                });
                value["time_limit_reached"] = json!(crossed);
                if crossed {
                    s.timebox_start = s.totals.milliseconds;
                }
                if s.scope["custom"]["kind"] == "practice" {
                    if let Some(done) = s.scope.get_mut("done").and_then(Value::as_array_mut) {
                        done.push(r["card_id"].clone());
                    }
                }
            }
            // Retain the post-answer order, including ephemeral practice progress.
            issue(c, s, now, west, value["head"].clone())?;
            value["session_id"] = json!(s.id);
            value["day_changed"] = json!(day_changed);
            Ok(value)
        }
        "action" => {
            let s = active(slot, generation, epoch, &sign_in, request, false)?;
            let original_siblings = s.siblings.clone();
            let shown = keep(s);
            project(c, s, now, west, shown.as_deref())?;
            history::prune(c, s);
            let action = &r["action"];
            let current = &s.head["cards"][0];
            if let Some(id) = action.get("card_id") {
                if id != &current["card_id"] {
                    return Err(Error::new("invalid_request"));
                }
            }
            if let Some(id) = action.get("note_id") {
                if id != &current["note_id"] {
                    return Err(Error::new("invalid_request"));
                }
            }
            if action["kind"] == "delete_note"
                && (action["note_revision"] != current["note_revision"]
                    || action["note_card_count"] != current["note_card_count"]
                    || original_siblings.get(action["note_id"].as_str().unwrap_or(""))
                        != s.siblings.get(action["note_id"].as_str().unwrap_or("")))
            {
                return Err(Error::new("note_conflict"));
            }
            operations::run(c, now, west, name, r)?;
            let keep = keep(s);
            project(c, s, now, west, keep.as_deref())?;
            Ok(json!({"head":s.head}))
        }
        "undo" | "redo" => {
            let s = active(slot, generation, epoch, &sign_in, request, false)?;
            if day(c, now, s.west)?.today != s.day {
                s.clear_history();
                return Err(Error::new("undo_unavailable"));
            }
            history::prune(c, s);
            let stack = if name == "undo" {
                &mut s.undo
            } else {
                &mut s.redo
            };
            let step = stack
                .last()
                .filter(|s| r["step_id"] == s.id)
                .cloned()
                .ok_or_else(|| Error::new("undo_unavailable"))?;
            history::compensate(c, &step, now)?;
            stack.pop();
            s.totals = step.totals;
            s.scope = step.scope;
            project(c, s, now, west, step.keep.as_deref())?;
            Ok(json!({"head":s.head}))
        }
        "edit" => {
            let s = active(slot, generation, epoch, &sign_in, request, false)?;
            let shown = keep(s);
            project(c, s, now, west, shown.as_deref())?;
            history::prune(c, s);
            if r["note_id"] != s.head["cards"][0]["note_id"] {
                return Err(Error::new("invalid_request"));
            }
            let input: super::EditInput = serde_json::from_value(r["input"].clone())
                .map_err(|_| Error::new("invalid_request"))?;
            let (result, stamps, _) = backend.edit_note_in_transaction(
                c,
                context,
                &input,
                &crate::mcp_service::Runtime,
                &[],
            )?;
            if let Some(stamps) = stamps {
                stamps.save(c)?;
            }
            project(c, s, now, west, shown.as_deref())?;
            serde_json::to_value(result).map_err(|_| Error::new("internal_error"))
        }
        "end" => {
            active(slot, generation, epoch, &sign_in, request, false)?;
            *slot = None;
            Ok(Value::Null)
        }
        "media" => {
            let s = active(slot, generation, epoch, &sign_in, request, false)?;
            if !s.media().contains(text(r, "name")?) {
                return Err(Error::new("not_found"));
            }
            Ok(Value::Null)
        }
        _ => Err(Error::new("route_not_found")),
    }
}
pub(crate) fn compact(value: &Value) -> Value {
    let mut v = value.clone();
    if let Some(m) = v.as_object_mut() {
        m.remove("head");
    }
    if let Some(started) = v.get_mut("started").and_then(Value::as_object_mut) {
        started.insert("head".into(), Value::Null);
    }
    v
}
pub(crate) fn decorate(
    c: &Connection,
    slot: &mut Option<Session>,
    now: i64,
    value: &mut Value,
) -> Result<()> {
    if let Some(s) = slot {
        history::prune(c, s);
        s.trim();
        s.head["undo"] = s.undo.last().map(|s| s.label()).unwrap_or(Value::Null);
        s.head["redo"] = s.redo.last().map(|s| s.label()).unwrap_or(Value::Null);
        s.head["server_now"] = json!(now);
        if let Some(m) = value.as_object_mut() {
            if m.contains_key("head") {
                m.insert("head".into(), s.head.clone());
            }
        }
        if value.get("started").is_some() {
            value["started"]["head"] = s.head.clone();
        }
    }
    Ok(())
}
pub(crate) fn record(
    slot: &mut Option<Session>,
    old: &Option<Session>,
    name: &str,
    changes: Vec<history::Change>,
) -> Result<()> {
    let Some(s) = slot else {
        return Ok(());
    };
    if name == "settings" {
        if !changes.is_empty() {
            s.redo.clear();
        }
        return Ok(());
    }
    if name == "custom" && old.as_ref().is_some_and(|before| before.id == s.id) {
        // A no-match custom request keeps the existing session and its history.
        return Ok(());
    }
    let fresh = (name == "custom").then(|| {
        let mut before = s.clone();
        if let Some(source) = s.scope.get("source_deck_id") {
            // The new filtered deck can disappear on undo. Return to the
            // original normal tree; the inverse records the filtered scope.
            before.scope = json!({"deck_id":source});
            before.head = Value::Null;
        }
        before
    });
    let before = if let Some(fresh) = &fresh {
        fresh
    } else {
        let Some(before) = old else {
            return Ok(());
        };
        before
    };
    if name != "custom" && s.id != before.id && s.sign_in == before.sign_in {
        return Ok(());
    }
    if matches!(name, "undo" | "redo") {
        let source = if name == "undo" {
            before.undo.last()
        } else {
            before.redo.last()
        }
        .ok_or_else(|| Error::new("undo_unavailable"))?;
        let step = history::Step {
            id: crate::crypto::random_token()?,
            name: source.name.clone(),
            changes: changes
                .into_iter()
                .filter(|c| c.layout.table != "col")
                .collect(),
            totals: before.totals.clone(),
            scope: before.scope.clone(),
            keep: keep(before),
        };
        history::rebase(&mut s.undo, &step.changes);
        history::rebase(&mut s.redo, &step.changes);
        if name == "undo" {
            s.redo.push(step);
        } else {
            s.undo.push(step);
        }
    } else if matches!(
        name,
        "answer" | "action" | "edit" | "custom" | "deck-action"
    ) {
        let mut changes = changes;
        let maintenance = matches!(name, "answer" | "custom" | "action" | "deck-action") && changes.iter().any(|ch| {
            if ch.layout.table != "config"
                || !matches!(ch.key.as_slice(),[history::Atom::Text(key)] if key==b"lastUnburied")
            {
                return false;
            }
            let old = ch
                .layout
                .columns
                .iter()
                .position(|n| n == "val")
                .and_then(|i| ch.before.as_ref()?.get(i))
                .and_then(|a| {
                    if let history::Atom::Blob(b) = a {
                        serde_json::from_slice::<Value>(b).ok()
                    } else {
                        None
                    }
                })
                .and_then(|v| v.as_u64())
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0);
            meguri_sched::timing::needs_unbury(old, s.day)
        });
        // Normalize the undo preimage to the shared D7 restoration, including
        // a restored card subsequently graded in this same transaction. The
        // durable receipt retains the exact original preimage for recovery.
        // Under a current marker D8.2 still restores burials from before today.
        let day_start = s.day_boundary.div_euclid(1000) - 86_400;
        if name != "edit" {
            for ch in &mut changes {
                let expired = ch.layout.table == "cards"
                    && ch.layout.columns.iter().position(|n| n == "mod").is_some_and(|m| {
                        matches!(ch.before.as_ref().map(|row| &row[m]),
                            Some(history::Atom::Integer(at)) if *at < day_start)
                    });
                if ch.layout.table == "cards" && (maintenance || expired) {
                    let column = |name: &str| ch.layout.columns.iter().position(|n| n == name);
                    if let (Some(q), Some(t), Some(d), Some(row)) = (
                        column("queue"),
                        column("type"),
                        column("due"),
                        ch.before.as_mut(),
                    ) {
                        if matches!(row[q], history::Atom::Integer(-2 | -3)) {
                            if let (history::Atom::Integer(kind), history::Atom::Integer(due)) =
                                (&row[t], &row[d])
                            {
                                if let Some(queue) =
                                    meguri_sched::timing::unburied_queue(*kind, *due)
                                {
                                    row[q] = history::Atom::Integer(queue);
                                }
                            }
                        }
                    }
                }
            }
        }
        changes.retain(|ch| {
            if matches!(name,"answer"|"custom"|"action"|"deck-action") && ch.layout.table=="config" {
                if matches!(ch.key.as_slice(),[history::Atom::Text(key)] if key==b"rollover") {return false;}
                if maintenance && matches!(ch.key.as_slice(),[history::Atom::Text(key)] if key==b"lastUnburied") {return false;}
            }
            ch.before!=ch.after
        });
        if changes.is_empty()
            && s.totals.answers == before.totals.answers
            && s.scope == before.scope
        {
            return Ok(());
        }
        history::record(
            s,
            if name == "answer" {
                "Answer"
            } else if name == "edit" {
                "Edit note"
            } else if name == "custom" {
                "Custom study"
            } else if name == "deck-action" {
                "Deck action"
            } else {
                "Card action"
            },
            changes,
            before.totals.clone(),
            before.scope.clone(),
            keep(before),
        )?;
    }
    // The caller decorates immediately afterward and prunes both stacks there.
    Ok(())
}

/// W12 parses original bytes too. A session-bound edit joins the same guarded
/// write/capture path instead of trying to infer its preimage on refresh.
pub(crate) fn edit_request(bytes: &[u8]) -> Result<Option<Request>> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Edit {
        session_id: Option<String>,
        note_id: String,
        revision: String,
        #[serde(default, deserialize_with = "present")]
        fields: Option<super::Fields>,
        #[serde(default, deserialize_with = "present")]
        add_tags: Option<Vec<String>>,
        #[serde(default, deserialize_with = "present")]
        remove_tags: Option<Vec<String>>,
    }
    let e: Edit = serde_json::from_slice(bytes).map_err(|_| Error::new("invalid_request"))?;
    let Some(session_id) = e.session_id else {
        return Ok(None);
    };
    if session_id.is_empty() || session_id.len() > 256 {
        return Err(Error::new("invalid_request"));
    }
    let input = super::EditInput {
        note_id: e.note_id.clone(),
        revision: e.revision,
        fields: e.fields,
        add_tags: e.add_tags,
        remove_tags: e.remove_tags,
    };
    Ok(Some(Request {
        name: "edit".into(),
        value: json!({"session_id":session_id,"note_id":e.note_id,"input":input}),
        received: (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64,
    }))
}

fn present<'de, D, T>(d: D) -> std::result::Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

#[cfg(test)]
mod tests;

pub(crate) fn prune(c: &Connection, s: &mut Session) {
    history::prune(c, s);
    s.head["undo"] = s.undo.last().map(|s| s.label()).unwrap_or(Value::Null);
    s.head["redo"] = s.redo.last().map(|s| s.label()).unwrap_or(Value::Null);
}
