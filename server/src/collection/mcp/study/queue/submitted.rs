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
use meguri_storage::{StorageError, queries::revlog_fsrs::HistorySelection};
use rusqlite::OptionalExtension;

/// A new leech is the only note a batch rewrites. This only keeps the capture
/// itself from failing; `submit` decides what fits a commit.
const NOTE_BYTES: i64 = 1024 * 1024;

pub(in crate::collection::mcp::study) struct Answer {
    pub card: CardId,
    pub rating: Rating,
    pub answered_at: i64,
    pub taken: u64,
}
/// A review that is refused alone, by its public status.
pub(in crate::collection::mcp::study) type Refused = &'static str;
pub(in crate::collection::mcp::study) struct Accepted {
    pub outcome: Value,
    /// For the load balancer, once the caller keeps the answer.
    entry: Option<(DeckConfigId, u32, Entry)>,
}

pub(in crate::collection::mcp::study) struct Call {
    now: i64,
    west: i32,
    day: SchedDay,
    easy_days: bool,
    models: FsrsCache,
    /// Built after day maintenance, as a started session does.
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

    /// Everything that can refuse a card without predicting its answers.
    pub fn check(&mut self, c: &Connection, id: CardId) -> Result<std::result::Result<(Card, DeckConfigId), Refused>> {
        let rows = BorrowedRows(c);
        let Some(card) = read!(rows.card(id)) else {
            return Ok(Err("not_found"));
        };
        if card.original_deck_id.0 != 0 {
            return Ok(Err("filtered_deck"));
        }
        if card.queue == CardQueue::Suspended {
            return Ok(Err("suspended"));
        }
        let Some(deck) = read!(rows.deck(card.deck_id)) else {
            return Ok(Err("unsupported_card"));
        };
        let DeckKind::Normal(normal) = &deck.kind.kind else {
            return Ok(Err("filtered_deck"));
        };
        let home = DeckConfigId(normal.config_id);
        let preset = match row(PresetView::for_config(&rows, home))? {
            Ok(preset) if self.easy_days => preset,
            _ => return Ok(Err("unsupported_preset")),
        };
        if !meguri_sched::compat::params_support::supported(&mut self.models, &preset) {
            return Ok(Err("unsupported_preset"));
        }
        // Without stored memory the prediction reads the card's history.
        if card.card_type != CardType::New && card.data.memory_state.is_none() {
            let selection = HistorySelection::Cards(vec![card.id]);
            read!(rows.visit_fsrs_histories(&selection, |_, _| Ok::<(), StorageError>(())));
        }
        if card.data.last_review_secs.is_none() {
            read!(rows.fsrs_last_review_time(card.id));
        }
        // An answer also touches the siblings and every parent deck.
        read!(rows.cards_of_note(card.note_id));
        let mut name = deck.name.as_str();
        while let Some((parent, _)) = name.rsplit_once('\u{1f}') {
            read!(rows.deck_with_name(parent));
            name = parent;
        }
        Ok(Ok((card, home)))
    }

    /// Day maintenance can touch every buried card, too many for a recovery
    /// intent. Like a session start it is idempotent and commits by itself.
    pub fn maintain(&self, c: &Connection) -> Result<()> {
        day::maintain(c, self.now, self.west)
    }

    pub fn keep(&mut self, accepted: Accepted) -> Value {
        if let (Some(Some(cache)), Some((preset, day, entry))) = (&mut self.balancer, accepted.entry) {
            cache.append(preset, day, entry);
        }
        accepted.outcome
    }

    /// The caller owns a savepoint and rolls it back unless it keeps the answer.
    pub fn answer(&mut self, c: &Connection, request: &Answer) -> Result<std::result::Result<Accepted, Refused>> {
        let rows = BorrowedRows(c);
        let (card, home) = match self.check(c, request.card)? {
            Ok(found) => found,
            Err(status) => return Ok(Err(status)),
        };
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
                    "SELECT octet_length(flds)+octet_length(tags)+octet_length(sfld) FROM notes WHERE id=?1",
                    [card.note_id.0],
                    |r| r.get(0),
                )
                .optional()?;
            if bytes.is_none_or(|bytes| bytes > NOTE_BYTES) {
                return Ok(Err("unsupported_card"));
            }
            read!(rows.note(card.note_id));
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
        let entry = (plan.card.queue == CardQueue::Review).then_some((
            home,
            plan.card.interval,
            Entry {
                card: card.id,
                note: card.note_id,
            },
        ));
        let interval = i64::from(chosen.revlog.interval);
        // As stored in the card, so every later read gives the same number.
        let stored: Value = serde_json::from_str(&plan.card.data.to_text()).map_err(storage)?;
        let outcome = json!({
            "due_at_ms": due_at * 1000,
            "interval": {"value": interval.abs(), "unit": if interval < 0 {"seconds"} else {"days"}},
            "stability": stored["s"],
            "leech": plan.leech,
            "suspended": plan.suspended,
        });
        Ok(Ok(Accepted { outcome, entry }))
    }

    /// Between the card's last review and now. A taken row ID moves the answer
    /// to the next free millisecond, never behind every other row of the table.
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
        let mut taken = c.prepare("SELECT id FROM revlog WHERE id>=?1 ORDER BY id")?;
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
