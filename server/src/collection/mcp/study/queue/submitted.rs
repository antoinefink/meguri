// SPDX-License-Identifier: MIT
//! Answers given in another application (M18). There is no queue, session or
//! offer: only the study day and one load balancer for the whole call.
use super::*;
use meguri_model::{
    card::{CardQueue, CardType},
    ids::DeckConfigId,
    proto::deck::DeckKind,
};
use meguri_sched::{
    answer,
    load_balancer::{Entry, LoadBalancer},
    model::preset::PresetView,
    states::{fsrs_glue::FsrsCache, interval_limits::Delay},
    timing::SchedDay,
};
use meguri_storage::StorageError;
use rusqlite::OptionalExtension;

/// A tagged leech is the only note a batch rewrites. Its two images must fit
/// the recovery intent, where JSON makes every byte up to four times larger.
const NOTE_BYTES: i64 = 400 * 1024;

pub(in crate::collection::mcp::study) struct Answer {
    pub card: CardId,
    pub rating: Rating,
    pub answered_at: i64,
    pub taken: u64,
}
/// A review that is refused alone, by its public status.
pub(in crate::collection::mcp::study) type Outcome = std::result::Result<Value, &'static str>;

pub(in crate::collection::mcp::study) struct Call {
    now: i64,
    west: i32,
    day: SchedDay,
    easy_days: bool,
    models: FsrsCache,
    /// Built after the first day maintenance, as a started session does.
    balancer: Option<Option<LoadBalancer>>,
}

/// An unreadable row refuses its review. Everything else is the server's fault
/// and must never be reported as the outcome of a review.
fn row<T>(value: std::result::Result<T, StorageError>) -> Result<std::result::Result<T, ()>> {
    match value {
        Ok(value) => Ok(Ok(value)),
        Err(StorageError::Row(_)) => Ok(Err(())),
        Err(error) => Err(storage(error)),
    }
}
macro_rules! read {
    ($value:expr) => {
        match row($value)? {
            Ok(value) => value,
            Err(()) => return Ok(Err("unsupported_card")),
        }
    };
}

impl Call {
    pub fn open(c: &Connection, now: i64, west: i32) -> Result<Self> {
        let rows = BorrowedRows(c);
        if !SchedConfig::new(&rows).fsrs().map_err(storage)? {
            return Err(Error::new("unsupported_collection"));
        }
        let easy_days = match states::validate_easy_days(&rows) {
            Ok(()) => true,
            Err(e) if e.code == "preset_unsupported" => false,
            Err(e) => return Err(e),
        };
        Ok(Self {
            now,
            west,
            day: day::read(c, now, west)?,
            easy_days,
            models: FsrsCache::default(),
            balancer: None,
        })
    }

    /// The caller owns a savepoint and rolls it back unless this is accepted.
    pub fn answer(&mut self, c: &Connection, request: &Answer) -> Result<Outcome> {
        let rows = BorrowedRows(c);
        let Some(card) = read!(rows.card(request.card)) else {
            return Ok(Err("not_found"));
        };
        if card.original_deck_id.0 != 0 {
            return Ok(Err("filtered_deck"));
        }
        let Some(deck) = read!(rows.deck(card.deck_id)) else {
            return Ok(Err("unsupported_card"));
        };
        let DeckKind::Normal(normal) = &deck.kind.kind else {
            return Ok(Err("filtered_deck"));
        };
        if card.queue == CardQueue::Suspended {
            return Ok(Err("suspended"));
        }
        let home = DeckConfigId(normal.config_id);
        let preset = match row(PresetView::for_config(&rows, home))? {
            Ok(preset) if self.easy_days => preset,
            _ => return Ok(Err("unsupported_preset")),
        };
        if !meguri_sched::compat::params_support::supported(&mut self.models, &preset) {
            return Ok(Err("unsupported_preset"));
        }
        day::maintain(c, self.now, self.west)?;
        let card = rows.card(card.id).map_err(storage)?.ok_or_else(missing)?;
        if self.balancer.is_none() {
            self.balancer = Some(states::balancing(&rows, self.now, self.west, self.day)?.0);
        }
        let balancer = self.balancer.as_ref().and_then(Option::as_ref);
        let prediction =
            match states::Prediction::at(c, &card, self.now, &self.day, balancer, false) {
                Ok(prediction) => prediction,
                Err(e) if e.code == "preset_unsupported" => return Ok(Err("unsupported_card")),
                Err(e) => return Err(e),
            };
        let answered = self.answered(c, &card, request.answered_at)?;
        let chosen = meguri_sched::ops::grade_now::select(&prediction.states, request.rating);
        let Ok(mut plan) = answer::plan(
            &card,
            prediction.states.current,
            &chosen,
            &prediction.preset,
            prediction.retention,
            self.day.today,
            answered,
            request.taken,
        ) else {
            return Ok(Err("unsupported_card"));
        };
        let due_at = match chosen.delay {
            // The step runs from now, however long ago the answer was given.
            Delay::Seconds(_) => {
                let late = self.now.div_euclid(1000) - answered.div_euclid(1000);
                let due = i64::from(plan.card.due) + late;
                let Ok(stored) = i32::try_from(due) else {
                    return Ok(Err("unsupported_card"));
                };
                plan.card.due = stored;
                due
            }
            Delay::Days(days) => self.day.next_day_at + (i64::from(days) - 1) * 86_400,
        };
        if plan.leech {
            let bytes: Option<i64> = c
                .query_row(
                    "SELECT octet_length(flds)+octet_length(tags) FROM notes WHERE id=?1",
                    [card.note_id.0],
                    |r| r.get(0),
                )
                .optional()?;
            if bytes.is_none_or(|bytes| bytes > NOTE_BYTES) {
                return Ok(Err("unsupported_card"));
            }
        }
        effects::answer(
            c,
            self.now,
            answered,
            self.day.today,
            &card,
            &prediction,
            &chosen,
            &plan,
            request.rating,
        )?;
        if plan.card.queue == CardQueue::Review
            && let Some(Some(cache)) = &mut self.balancer
        {
            let entry = Entry {
                card: card.id,
                note: card.note_id,
            };
            cache.append(home, plan.card.interval, entry);
        }
        debug_assert!(plan.card.card_type != CardType::New);
        let interval = i64::from(chosen.revlog.interval);
        // As stored in the card, so every later read gives the same number.
        let stored: Value = serde_json::from_str(&plan.card.data.to_text()).map_err(storage)?;
        Ok(Ok(json!({
            "due_at_ms": due_at * 1000,
            "interval": {"value": interval.abs(), "unit": if interval < 0 {"seconds"} else {"days"}},
            "stability": stored["s"],
            "leech": plan.leech,
            "suspended": plan.suspended,
        })))
    }

    /// Between the card's last review and now. A taken row ID moves the answer
    /// by milliseconds, never behind every other row of the table.
    fn answered(&self, c: &Connection, card: &Card, requested: i64) -> Result<i64> {
        let newest: Option<i64> =
            c.query_row("SELECT max(id) FROM revlog WHERE cid=?1", [card.id.0], |r| {
                r.get(0)
            })?;
        let stored = card.data.last_review_secs.map(|s| s.saturating_mul(1000));
        let floor = stored
            .max(newest.map(|id| id.saturating_add(1)))
            .unwrap_or(card.id.0);
        let wanted = requested.clamp(floor.min(self.now), self.now).max(1);
        let mut taken = c.prepare("SELECT id FROM revlog WHERE id>=?1 AND id<?1+1000 ORDER BY id")?;
        let mut free = wanted;
        for id in taken.query_map([wanted], |r| r.get::<_, i64>(0))? {
            if id? != free {
                break;
            }
            free += 1;
        }
        Ok(free)
    }
}

pub(in crate::collection::mcp::study) fn ready(c: &Connection) -> Result<()> {
    register(c)
}
