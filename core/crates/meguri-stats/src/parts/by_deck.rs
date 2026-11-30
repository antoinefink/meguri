//! By Deck (`stats/history-reads` H10, U291): a table of the page scope's
//! decks, its cards partitioned by home deck so the rows add up, unlike the
//! page's other parts, which follow G2.1's deck rule.

use std::collections::{BTreeMap, HashMap, HashSet};

use meguri_model::ids::DeckId;

use super::decks::{DeckEntry, home_deck};
use super::{PERIOD_DAYS, period_start};
use crate::graphs::records::retention::outcome;
use crate::graphs::records::reviews::counted;
use crate::graphs::rows::StatsRow;
use crate::graphs::{History, Scope, ScopeData};

/// One row's values in one period window (H10.2). Member order: `reviews`,
/// `time_ms`, `passed`, `failed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeckValues {
    /// Its cards' rows that `stats/graphs-revlog` V2 counts.
    pub reviews: u64,
    /// Their summed `time`, in 64 bits.
    pub time_ms: i64,
    /// Its cards' rows of H4.1 (V4.1) answered with anything but Again.
    pub passed: u64,
    /// Those answered Again.
    pub failed: u64,
}

impl DeckValues {
    fn is_empty(&self) -> bool {
        *self == DeckValues::default()
    }
}

/// A row's values per period window (H1). Member order: `one_month`,
/// `three_months`, `six_months`, `one_year`, `all_time`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeckWindows {
    pub one_month: DeckValues,
    pub three_months: DeckValues,
    pub six_months: DeckValues,
    pub one_year: DeckValues,
    /// Every row the request reads; only with `allHistory`.
    pub all_time: Option<DeckValues>,
}

impl DeckWindows {
    /// The windows present, in member order.
    pub fn values(&self) -> impl Iterator<Item = &DeckValues> {
        [&self.one_month, &self.three_months, &self.six_months, &self.one_year]
            .into_iter()
            .chain(self.all_time.as_ref())
    }
}

/// One row of the table (H10.1). Member order: `deck`, `own_cards`,
/// `cards`, `windows`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeckRow {
    /// The row's deck: a top-level normal deck (All Decks), or a direct
    /// normal subdeck of the scope's deck, or that deck itself for its own
    /// cards.
    pub deck: DeckId,
    /// The scope deck's row of its own cards: only the cards whose home
    /// deck is that deck, outside its subdecks. It does not filter the page
    /// (`stats/statistics-page` S7.15).
    pub own_cards: bool,
    /// Its existing cards, suspended and buried included; the window plays
    /// no part.
    pub cards: u64,
    pub windows: DeckWindows,
}

/// Part `by_deck`. Member order: `rows`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ByDeckPart {
    /// The rows in the deck tree's order (`sched/counts` C1's sibling
    /// order), the own-cards row first; a deck with no cards and no reviews
    /// in any window is not a row.
    pub rows: Vec<DeckRow>,
}

/// The rows' decks and which row each home deck counts in (H10.1). A deck
/// is a row's when its folded name is the row deck's or starts with it and
/// U+001F, as G2.1's subtree is found.
fn layout(scope: &Scope, decks: &[DeckEntry]) -> (Vec<(DeckId, bool)>, BTreeMap<i64, usize>) {
    const SEPARATOR: char = '\u{1f}';
    let mut rows: Vec<(DeckId, bool)> = Vec::new();
    let mut of_home: BTreeMap<i64, usize> = BTreeMap::new();
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    let normal: HashSet<&str> = decks.iter().filter(|deck| !deck.filtered).map(|deck| deck.folded.as_str()).collect();
    // The normal decks one level below `parent` (none: the top level), in
    // order, each with its subtree. A deck whose parent is missing (damaged
    // data) is a row of the nearest level where a normal deck exists above
    // it, so its cards are still in exactly one row (H10.1).
    let mut add_level = |parent: Option<&str>, rows: &mut Vec<(DeckId, bool)>| {
        for deck in decks.iter().filter(|deck| !deck.filtered) {
            let rest = match parent {
                None => Some(deck.folded.as_str()),
                Some(parent) => deck.folded.strip_prefix(parent).and_then(|rest| rest.strip_prefix(SEPARATOR)),
            };
            let Some(rest) = rest else { continue };
            // A normal deck between `parent` and this one holds it instead.
            let base = deck.folded.len() - rest.len();
            let held = rest
                .match_indices(SEPARATOR)
                .any(|(at, _)| normal.contains(&deck.folded[..base + at]));
            if held {
                continue;
            }
            by_name.insert(deck.folded.as_str(), rows.len());
            rows.push((DeckId(deck.id), false));
        }
    };
    match scope {
        Scope::Deck(deck) => {
            if let Some(entry) = decks.iter().find(|entry| entry.id == deck.0) {
                // First the deck's own cards, outside its subdecks.
                rows.push((*deck, true));
                add_level(Some(&entry.folded), &mut rows);
            }
        }
        // A Search scope never reaches here (H1: `unsupported_scope`).
        Scope::Collection | Scope::Search(_) => add_level(None, &mut rows),
    }
    // Selected normal names cannot be proper ancestors of one another.
    // Probe the exact name, then only U+001F-delimited ancestors; equal
    // names use the last emitted row, as the old membership scan did.
    for member in decks {
        let mut name = member.folded.as_str();
        loop {
            if let Some(&at) = by_name.get(name) {
                of_home.insert(member.id, at);
                break;
            }
            let Some((parent, _)) = name.rsplit_once(SEPARATOR) else { break };
            name = parent;
        }
    }
    if let Some((deck, true)) = rows.first() {
        of_home.insert(deck.0, 0);
    }
    (rows, of_home)
}

/// H10's table: its rows from the decks and the scope's cards, then fed the
/// window's rows.
pub(crate) struct ByDeckCounter {
    rows: Vec<DeckRow>,
    of_home: BTreeMap<i64, usize>,
    bounds: [i64; 4],
}

impl ByDeckCounter {
    pub(crate) fn new(
        scope: &ScopeData,
        page_scope: &Scope,
        history: History,
        next_day_at: i64,
        decks: &[DeckEntry],
    ) -> ByDeckCounter {
        let (layout, of_home) = layout(page_scope, decks);
        let mut rows: Vec<DeckRow> = layout
            .iter()
            .map(|(deck, own_cards)| DeckRow {
                deck: *deck,
                own_cards: *own_cards,
                cards: 0,
                windows: DeckWindows {
                    all_time: (history == History::AllHistory).then(DeckValues::default),
                    ..DeckWindows::default()
                },
            })
            .collect();
        // Each existing card of the scope in its home deck's row, if any.
        // Under G2.1 the scope holds every card whose home deck is in its
        // tree.
        for card in scope.cards() {
            if let Some(at) = of_home.get(&home_deck(card.did, card.odid)) {
                rows[*at].cards += 1;
            }
        }
        ByDeckCounter {
            rows,
            of_home,
            bounds: PERIOD_DAYS.map(|days| period_start(next_day_at, days)),
        }
    }

    /// A row of the window, with its card's `did` and `odid` (none for a
    /// deleted card's row, which is in no row).
    pub(crate) fn add(&mut self, row: &StatsRow, card_decks: Option<(i64, i64)>) {
        let reviewed = counted(row);
        let answered = outcome(row);
        if !reviewed && answered.is_none() {
            return;
        }
        let Some(at) = card_decks.and_then(|(did, odid)| self.of_home.get(&home_deck(did, odid))) else {
            return;
        };
        let add = |values: &mut DeckValues| {
            if reviewed {
                values.reviews += 1;
                values.time_ms += i64::from(row.time);
            }
            match answered {
                Some(result) if result.passed => values.passed += 1,
                Some(_) => values.failed += 1,
                None => {}
            }
        };
        let windows = &mut self.rows[*at].windows;
        let timed = [
            &mut windows.one_month,
            &mut windows.three_months,
            &mut windows.six_months,
            &mut windows.one_year,
        ];
        for (values, start) in timed.into_iter().zip(self.bounds) {
            if row.id >= start {
                add(values);
            }
        }
        if let Some(all) = windows.all_time.as_mut() {
            add(all);
        }
    }

    pub(crate) fn finish(mut self) -> ByDeckPart {
        self.rows
            .retain(|row| row.cards > 0 || row.windows.values().any(|values| !values.is_empty()));
        ByDeckPart { rows: self.rows }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck(id: i64, folded: &str, filtered: bool) -> DeckEntry {
        DeckEntry {
            id,
            folded: folded.to_owned(),
            filtered,
        }
    }

    #[test]
    fn h10_layout_respects_boundaries_and_input_order() {
        // Descendants precede their parents; x and xtra share no subtree.
        let decks = [
            deck(30, "ab\u{1f}leaf", false),
            deck(21, "a\u{1f}x\u{1f}deep", false),
            deck(11, "ab", false),
            deck(10, "a", false),
            deck(22, "a\u{1f}xtra", false),
            deck(20, "a\u{1f}x", false),
            deck(23, "a\u{1f}xtra\u{1f}deep", true),
            deck(24, "a\u{1f}x\u{1f}filter", true),
            deck(40, "outside", true),
        ];
        let (rows, members) = layout(&Scope::Collection, &decks);
        assert_eq!(rows, [(DeckId(11), false), (DeckId(10), false)]);
        assert_eq!(
            members,
            BTreeMap::from([(10, 1), (11, 0), (20, 1), (21, 1), (22, 1), (23, 1), (24, 1), (30, 0)])
        );

        let (rows, members) = layout(&Scope::Deck(DeckId(10)), &decks);
        assert_eq!(rows, [(DeckId(10), true), (DeckId(22), false), (DeckId(20), false)]);
        assert_eq!(members, BTreeMap::from([(10, 0), (20, 2), (21, 2), (22, 1), (23, 1), (24, 2)]));
    }

    #[test]
    fn h10_layout_skips_filtered_and_missing_intermediate_parents() {
        let decks = [
            deck(51, "lost\u{1f}bridge\u{1f}child\u{1f}deep", false),
            deck(52, "lost\u{1f}bridge", true),
            deck(53, "lost\u{1f}bridge\u{1f}child", false),
            deck(54, "lost\u{1f}bridge\u{1f}child\u{1f}filter", true),
            deck(55, "lost\u{1f}missing\u{1f}kid\u{1f}deep", true),
            deck(56, "lost\u{1f}missing\u{1f}kid", false),
            deck(57, "lost", true),
        ];
        let (rows, members) = layout(&Scope::Collection, &decks);
        assert_eq!(rows, [(DeckId(53), false), (DeckId(56), false)]);
        assert_eq!(members, BTreeMap::from([(51, 0), (53, 0), (54, 0), (55, 1), (56, 1)]));

        let (rows, members) = layout(&Scope::Deck(DeckId(57)), &decks);
        assert_eq!(rows, [(DeckId(57), true), (DeckId(53), false), (DeckId(56), false)]);
        assert_eq!(members, BTreeMap::from([(51, 1), (53, 1), (54, 1), (55, 2), (56, 2), (57, 0)]));
    }

    #[test]
    fn h10_layout_equal_folded_names_use_the_last_row_and_scope_id_keeps_own_row() {
        let decks = [
            deck(1, "root", false),
            deck(2, "root\u{1f}child", false),
            deck(3, "root\u{1f}child", false),
            deck(4, "root\u{1f}child\u{1f}filter", true),
            deck(5, "root", false),
            deck(6, "root\u{1f}child", true),
        ];
        let (rows, members) = layout(&Scope::Collection, &decks);
        assert_eq!(rows, [(DeckId(1), false), (DeckId(5), false)]);
        assert_eq!(members, BTreeMap::from([(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1)]));

        let (rows, members) = layout(&Scope::Deck(DeckId(1)), &decks);
        assert_eq!(rows, [(DeckId(1), true), (DeckId(2), false), (DeckId(3), false)]);
        assert_eq!(members, BTreeMap::from([(1, 0), (2, 2), (3, 2), (4, 2), (6, 2)]));
        assert_eq!(layout(&Scope::Deck(DeckId(99)), &decks), (Vec::new(), BTreeMap::new()));
    }
}
