//! Activity, every year (`stats/history-reads` H11), and the oldest day of
//! the scope's review log (H9): both read the scope's rows of all history
//! (`id` ≥ 0) whatever the request's window.

use std::collections::{BTreeMap, HashSet};

use meguri_model::revlog::RevlogKind;

use super::page_day;
use crate::graphs::ScopeData;
use crate::graphs::rows::StatsRow;

/// Part `activity_days`. Member order: `days`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityDaysPart {
    /// Sparse: H1 day (folded at 0) → the number of the scope's rows of
    /// `stats/activity-heatmap` AH2 (`ease` ≥ 1, any `type`) on it, from the
    /// oldest such row with `id` ≥ 0 to today; days with a count only.
    pub days: BTreeMap<i32, ActivityDay>,
}

/// AH10: review is the remainder of the day's rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActivityDay {
    pub reviews: u64,
    pub new: u64,
    pub learning: u64,
}

/// H11's counts, fed the scope's rows with `id` ≥ 0 in id order (a later
/// id is never on an earlier day).
#[derive(Default)]
pub(crate) struct ActivityCounter {
    next_day_at: i64,
    part: ActivityDaysPart,
    open: Option<(i32, ActivityDay)>,
    reviewed: HashSet<i64>,
}

impl ActivityCounter {
    pub(crate) fn new(next_day_at: i64) -> ActivityCounter {
        ActivityCounter {
            next_day_at,
            ..ActivityCounter::default()
        }
    }

    pub(crate) fn add(&mut self, row: &StatsRow, cid: i64) {
        if row.ease == 0 {
            return;
        }
        let day = page_day(row.id, self.next_day_at);
        if self.open.as_ref().is_none_or(|(open, _)| *open != day) {
            self.store();
            self.open = Some((day, ActivityDay::default()));
        }
        let count = &mut self.open.as_mut().expect("the current day").1;
        count.reviews = count.reviews.saturating_add(1);
        let cram = row.kind == RevlogKind::Filtered && row.factor == 0;
        if !cram && self.reviewed.insert(cid) {
            count.new = count.new.saturating_add(1);
        } else if matches!(row.kind, RevlogKind::Learning | RevlogKind::Relearning) {
            count.learning = count.learning.saturating_add(1);
        }
    }

    fn store(&mut self) {
        if let Some((day, count)) = self.open.take() {
            self.part.days.insert(day, count);
        }
    }

    pub(crate) fn finish(mut self) -> ActivityDaysPart {
        self.store();
        self.part
    }
}

/// H9: the day of the scope's first row with `id` ≥ 0 (the rows come in
/// `id` order, and a later id is never on an earlier day), or none.
pub(crate) fn oldest_day(all: &ScopeData, next_day_at: i64) -> Option<i32> {
    all.rows().next().map(|scoped| page_day(scoped.row.id, next_day_at))
}
