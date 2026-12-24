// SPDX-License-Identifier: MIT
//! Parse original bytes; duplicate and unknown members never pass through Value.
#![allow(dead_code)]
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
fn invalid() -> Error {
    Error::new("invalid_request")
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offset {
    minutes_west: i32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Prepare {
    generation: String,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Scope {
    All(All),
    Deck(Deck),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct All {
    all: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Deck {
    deck_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    generation: String,
    scope: Scope,
    minutes_west: i32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resume {
    session_id: Option<String>,
    generation: Option<String>,
    recovery: Option<Recovery>,
    minutes_west: i32,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Recovery {
    Scheduled(Scheduled),
    Practice(Practice),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scheduled {
    scope: Scope,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Practice {
    practice_deck_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refresh {
    session_id: String,
    minutes_west: i32,
    shown_card_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    session_id: String,
    minutes_west: i32,
    answer_id: String,
    card_id: String,
    state_token: String,
    render_key: String,
    rating: Rating,
    answered_at: i64,
    taken_milliseconds: u32,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActionRequest {
    session_id: String,
    action_id: String,
    action: Action,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Flag {
        card_id: String,
        flag: u8,
    },
    Mark {
        note_id: String,
        marked: bool,
    },
    BuryCard {
        card_id: String,
    },
    SuspendCard {
        card_id: String,
    },
    BuryNote {
        note_id: String,
    },
    SuspendNote {
        note_id: String,
    },
    SetDue {
        card_id: String,
        days: String,
    },
    Forget {
        card_id: String,
        restore_position: bool,
        reset_counts: bool,
    },
    DeleteNote {
        note_id: String,
        note_revision: String,
        note_card_count: u32,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    session_id: String,
    step_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeckRequest {
    generation: String,
    action_id: String,
    action: DeckAction,
    minutes_west: i32,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum DeckAction {
    Unbury { deck_id: String },
    Rebuild { deck_id: String },
    ReturnCards { deck_id: String },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CustomRequest {
    generation: String,
    action_id: String,
    deck_id: String,
    custom: Custom,
    minutes_west: i32,
}
#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Custom {
    MoreNew { count: u32 },
    Ahead { days: u32 },
    Forgotten { days: u32 },
    Practice {},
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardInfo {
    card_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    changes: Changes,
    minutes_west: Option<i32>,
    generation: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changes {
    show_play_buttons: Option<bool>,
    interrupt_audio: Option<bool>,
    learn_ahead_minutes: Option<u32>,
    rollover_hour: Option<u8>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    session_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Media {
    session_id: String,
    name: String,
}
#[allow(dead_code)]
fn typed<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<()> {
    serde_json::from_slice::<T>(bytes)
        .map(|_| ())
        .map_err(|_| invalid())
}
// These private structs validate shapes; values are handed unchanged to the domain jobs.
#[allow(dead_code)]
pub(super) fn parse(name: &str, bytes: &[u8]) -> Result<Value> {
    if bytes.len() > 16 * 1024 {
        return Err(Error::new("request_too_large"));
    }
    match name {
        "overview" => typed::<Offset>(bytes)?,
        "prepare" => typed::<Prepare>(bytes)?,
        "start" => typed::<Start>(bytes)?,
        "resume" => typed::<Resume>(bytes)?,
        "refresh" => typed::<Refresh>(bytes)?,
        "answer" => typed::<Answer>(bytes)?,
        "action" => typed::<ActionRequest>(bytes)?,
        "undo" | "redo" => typed::<History>(bytes)?,
        "deck-action" => typed::<DeckRequest>(bytes)?,
        "custom" => typed::<CustomRequest>(bytes)?,
        "card-info" => typed::<CardInfo>(bytes)?,
        "settings" => typed::<Settings>(bytes)?,
        "end" => typed::<End>(bytes)?,
        "media" => typed::<Media>(bytes)?,
        _ => return Err(Error::new("route_not_found")),
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if let Some(w) = v.get("minutes_west") {
        if !w.as_i64().is_some_and(|n| (-1439..=1439).contains(&n)) {
            return Err(invalid());
        }
    }
    if name == "refresh" && v.get("shown_card_id").is_none() {
        return Err(invalid());
    }
    if name == "start" && v["scope"].get("all").is_some_and(|a| a != true) {
        return Err(invalid());
    }
    if name == "resume" {
        for key in ["session_id", "generation", "recovery"] {
            if v.get(key).is_none() {
                return Err(invalid());
            }
        }
        if v["recovery"]["scope"].get("all").is_some_and(|a| a != true) {
            return Err(invalid());
        }
        if !v["recovery"].is_null() && (v["session_id"].is_null() || v["generation"].is_null()) {
            return Err(invalid());
        }
    }
    if name == "action"
        && v["action"]["kind"] == "flag"
        && v["action"]["flag"].as_u64().is_none_or(|n| n > 7)
    {
        return Err(invalid());
    }
    fn bounds(v: &Value) -> Result<()> {
        match v {
            Value::String(s) if s.is_empty() || s.len() > 4096 || s.contains('\0') => {
                Err(invalid())
            }
            Value::Object(m) => {
                for (k, v) in m {
                    if k.ends_with("_id")
                        || matches!(
                            k.as_str(),
                            "generation" | "state_token" | "render_key" | "step_id"
                        )
                    {
                        if !v.is_null()
                            && !v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 256)
                        {
                            return Err(invalid());
                        }
                    }
                    bounds(v)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    if name == "settings" {
        let changes = v["changes"].as_object().ok_or_else(invalid)?;
        if (!changes.is_empty()
            && (v.get("minutes_west").is_none() || v["generation"].as_str().is_none()))
            || changes.values().any(Value::is_null)
            || changes
                .get("rollover_hour")
                .is_some_and(|v| v.as_u64().is_none_or(|n| n > 23))
            || changes
                .get("learn_ahead_minutes")
                .is_some_and(|v| v.as_u64().is_none_or(|n| n > 999))
        {
            return Err(invalid());
        }
    }
    bounds(&v)?;
    Ok(v)
}
