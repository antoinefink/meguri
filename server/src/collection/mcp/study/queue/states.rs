// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::{
    card::CardType,
    clock::FixedClock,
    ids::DeckConfigId,
    proto::deck::{DeckKind, FilteredDeck},
};
use meguri_sched::{
    load_balancer::{Entry, LoadBalancer},
    model::{deck_sched::DeckSched, preset::PresetView},
    session::token::{self, StateInputs},
    states::{
        engine::{SchedulingStates, StateInput},
        fsrs_glue::FsrsCache,
        fuzz,
    },
};
use meguri_storage::queries::revlog_fsrs::HistorySelection;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) fn validate_easy_days(rows: &impl ReadRows) -> Result<()> {
    if SchedConfig::new(rows)
        .load_balancer_enabled()
        .map_err(storage)?
        && rows
            .deck_config_rows()
            .map_err(storage)?
            .iter()
            .any(|p| !matches!(p.config.easy_days_percentages.len(), 0 | 7))
    {
        return Err(unsupported());
    }
    Ok(())
}

/// Admission includes suspended, buried and future cards, not just gathered
/// entries. This must run before exposing the first session head.
pub(super) fn validate_homes(rows: &impl ReadRows, decks: &[DeckId]) -> Result<()> {
    let mut models = FsrsCache::default();
    let mut checked = std::collections::BTreeSet::new();
    for home in rows.card_home_decks_in(decks).map_err(storage)? {
        let Some(deck) = rows.deck(home).map_err(storage)? else {
            continue;
        };
        let DeckKind::Normal(normal) = &deck.kind.kind else {
            continue;
        };
        let id = DeckConfigId(normal.config_id);
        if checked.insert(id) {
            let preset = PresetView::for_config(rows, id).map_err(storage)?;
            if !meguri_sched::compat::params_support::supported(&mut models, &preset) {
                return Err(unsupported());
            }
        }
    }
    validate_easy_days(rows)
}

// Match the outer retained-queue ceiling. Refuse before constructing a large
// cache or copying a growing bucket; Retained also charges the queue and scope.
pub(super) const BALANCER_LIMIT: usize = 8 * 1024 * 1024;

/// Upper bound for a shared DayBucket's heap. Vec push doubles capacity (with
/// a four-entry minimum), including after a clone with capacity equal to len.
/// The note BTree has at least five keys per non-root node. 64 bytes per entry
/// plus a root allocation covers distinct notes, edges and allocator overhead.
pub(super) fn bucket_bytes(entries: usize) -> usize {
    if entries == 0 {
        return 0;
    }
    entries
        .saturating_mul(2)
        .max(4)
        .saturating_mul(std::mem::size_of::<Entry>())
        .saturating_add(entries.saturating_mul(64))
        .saturating_add(512)
}

pub(super) fn balancing(
    rows: &impl ReadRows,
    now: i64,
    west: i32,
    day: meguri_sched::timing::SchedDay,
) -> Result<(Option<LoadBalancer>, usize)> {
    if !SchedConfig::new(rows)
        .load_balancer_enabled()
        .map_err(storage)?
    {
        return Ok((None, 0));
    }
    let homes = rows
        .deck_rows()
        .map_err(storage)?
        .into_iter()
        .filter_map(|d| match &d.kind.kind {
            DeckKind::Normal(n) => Some((d.id, DeckConfigId(n.config_id))),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    let presets = rows
        .deck_config_rows()
        .map_err(storage)?
        .into_iter()
        .map(|p| (p.id, p.config.easy_days_percentages.clone()))
        .collect::<Vec<_>>();
    let counted = rows
        .answer_due_range(day.today)
        .map_err(storage)?
        .into_iter()
        .filter_map(|r| {
            homes.get(&r.deck).map(|p| {
                (
                    *p,
                    r.day,
                    Entry {
                        card: r.card,
                        note: r.note,
                    },
                )
            })
        })
        .collect::<Vec<_>>();
    // Easy Days has one 99-element array per stored preset. Only presets with
    // counted rows allocate the 99 Arc<DayBucket>s and the day-map entry. The
    // allowances include BTree nodes/edges and Arc headers, not unused homes.
    let mut bytes = presets.len().saturating_mul(384);
    let mut buckets = BTreeMap::<DeckConfigId, [usize; 99]>::new();
    for (preset, day, _) in &counted {
        if *day >= 99 {
            continue;
        }
        let days = buckets.entry(*preset).or_insert_with(|| {
            bytes = bytes.saturating_add(12 * 1024);
            [0; 99]
        });
        let count = &mut days[*day as usize];
        let next = count.saturating_add(1);
        bytes = bytes.saturating_add(bucket_bytes(next).saturating_sub(bucket_bytes(*count)));
        *count = next;
        if bytes > BALANCER_LIMIT {
            return Err(storage("retained balancer limit"));
        }
    }
    if bytes > BALANCER_LIMIT {
        return Err(storage("retained balancer limit"));
    }
    Ok((
        Some(
            LoadBalancer::new(
                day.today,
                day.next_day_at,
                &FixedClock::new(now, day::offset(west)?),
                presets,
                counted,
            )
            .map_err(|_| unsupported())?,
        ),
        bytes,
    ))
}

pub(super) struct Prediction {
    pub preset: PresetView,
    pub retention: f32,
    pub states: SchedulingStates,
    pub token: String,
    pub preview: bool,
}

impl Prediction {
    pub(super) fn labels(&self, practice: bool) -> [String; 4] {
        self.answers().map(|chosen| {
            if practice {
                String::new()
            } else {
                chosen.label.text()
            }
        })
    }

    /// W14 binds the exact displayed intervals as well as native C5, which
    /// deliberately excludes load-balancer cache contents. Keep C5 unchanged.
    pub(super) fn wire_token(&self, practice: bool) -> String {
        let mut hash = Sha256::new();
        hash.update(b"meguri-web-study-state-v1\0");
        let labels = self.labels(practice);
        for value in std::iter::once(self.token.as_str()).chain(labels.iter().map(String::as_str)) {
            hash.update((value.len() as u64).to_be_bytes());
            hash.update(value.as_bytes());
        }
        hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    pub(super) fn read(
        c: &Connection,
        card: &Card,
        now: i64,
        projection: &projection::Projection,
        _west: i32,
    ) -> Result<Self> {
        let balancer = projection.balancer.as_ref();
        Self::at(c, card, now, &projection.day, balancer, projection.practice)
    }

    /// The prediction itself needs no queue, only its study day and balancer.
    pub(super) fn at(
        c: &Connection,
        card: &Card,
        now: i64,
        day: &meguri_sched::timing::SchedDay,
        balancer: Option<&LoadBalancer>,
        practice: bool,
    ) -> Result<Self> {
        let rows = BorrowedRows(c);
        let cfg = SchedConfig::new(&rows);
        let member = rows
            .deck(card.deck_id)
            .map_err(storage)?
            .ok_or_else(missing)?;
        let filtered: Option<FilteredDeck> = match &member.kind.kind {
            DeckKind::Filtered(definition)
                if card.original_deck_id.0 > 0 && card.original_deck_id != card.deck_id =>
            {
                Some(definition.clone())
            }
            DeckKind::Normal(_) if card.original_deck_id.0 == 0 => None,
            _ => return Err(unsupported()),
        };
        let home = if filtered.is_some() {
            rows.deck(card.original_deck_id)
                .map_err(storage)?
                .ok_or_else(missing)?
        } else {
            member
        };
        let DeckKind::Normal(normal) = &home.kind.kind else {
            return Err(unsupported());
        };
        let preset_id = DeckConfigId(normal.config_id);
        let preset = PresetView::for_config(&rows, preset_id).map_err(storage)?;
        let retention =
            DeckSched::new(Some(normal), &home.common).retention(preset.fields().desired_retention);
        let preview = filtered.as_ref().is_some_and(|f| !f.reschedule);
        let mut models = FsrsCache::default();
        let mut history = Vec::new();
        if !preview
            && !practice
            && card.card_type != CardType::New
            && card.data.memory_state.is_none()
        {
            rows.visit_fsrs_histories(
                &HistorySelection::Cards(vec![card.id]),
                |_, found| -> std::result::Result<(), meguri_storage::StorageError> {
                    history.extend_from_slice(found);
                    Ok(())
                },
            )
            .map_err(storage)?;
        }
        let memory = if preview || practice {
            card.data.memory_state
        } else {
            meguri_sched::memory::resolve::on_the_fly(
                &mut models,
                &preset,
                card,
                &history,
                day.next_day_at,
            )
            .map_err(|_| unsupported())?
        };
        let last = match card.data.last_review_secs {
            Some(t) => Some(t),
            None => rows.fsrs_last_review_time(card.id).map_err(storage)?,
        };
        let short_term = cfg.fsrs_short_term_with_steps().map_err(storage)?;
        let ahead = cfg.collapse_time().map_err(storage)?;
        let input = StateInput {
            card,
            preset: &preset,
            memory_state: memory,
            last_review_time: last,
            desired_retention: retention,
            today: day.today,
            next_day_at: day.next_day_at,
            now: now.div_euclid(1000),
            short_term_with_steps: short_term,
            learn_ahead: ahead,
        };
        let states = if practice {
            // Practice offers no intervals and makes no scheduler transition.
            meguri_sched::states::filtered::preview_states(&FilteredDeck::default(), ahead)
        } else if let Some(definition) = filtered.as_ref().filter(|_| preview) {
            meguri_sched::states::filtered::preview_states(definition, ahead)
        } else if let Some(cache) = balancer {
            let mut chooser = cache.chooser(
                preset_id,
                preset.fields().bury_reviews.then_some(card.note_id),
                fuzz::seed(card.id.0 as u64, u64::from(card.reps)),
            );
            meguri_sched::states::engine::next_states(&mut models, &input, Some(&mut chooser))
                .map_err(|_| unsupported())?
        } else {
            meguri_sched::states::engine::next_states(&mut models, &input, None)
                .map_err(|_| unsupported())?
        };
        let raw: Vec<u8> = c
            .query_row(
                "SELECT CAST(data AS BLOB) FROM cards WHERE id=?1",
                [card.id.0],
                |r| r.get(0),
            )
            .map_err(storage)?;
        let preset_mtime = rows
            .deck_config(preset_id)
            .map_err(storage)?
            .map(|p| p.mtime);
        let token = token::state_token(&StateInputs {
            card,
            raw_data: &raw,
            preset_id,
            preset_mtime,
            home_retention: normal.desired_retention,
            effective_home: token::effective_home_fingerprint(&preset, retention),
            short_term_with_steps: short_term,
            learn_ahead: ahead,
            today: day.today,
            next_day_at: day.next_day_at,
            history_memory: if card.data.memory_state.is_none() {
                memory
            } else {
                None
            },
            history_last_review: if card.data.last_review_secs.is_none() {
                last
            } else {
                None
            },
        });
        let token = token::with_filtered_options(token, filtered.as_ref());
        let token = token.iter().map(|b| format!("{b:02x}")).collect();
        Ok(Self {
            preset,
            retention,
            states,
            token,
            preview,
        })
    }

    pub(super) fn answers(&self) -> [&meguri_sched::states::engine::AnswerState; 4] {
        [
            &self.states.again,
            &self.states.hard,
            &self.states.good,
            &self.states.easy,
        ]
    }
}
