//! What differs between two collections, for the
//! keep-collection question (`sync/meguri-provider` MP6.3 row 4).
//!
//! Read only. Both sides are walked in primary-key order, one row of each at a
//! time, so memory grows with the differences and not with the collections.
//! The result is for display: it proves nothing that a transfer relies on.
//!
//! A row that only one side holds may be new there or deleted on the other
//! side. No stored fact tells the two apart, so callers say "only here".

use std::collections::{BTreeMap, HashMap, HashSet};

use meguri_model::{deck::human_name, time::EpochMillis};
use rusqlite::{Connection, Row, fallible_streaming_iterator::FallibleStreamingIterator, types::ValueRef};

use crate::{Reader, StorageError, one_way::open_closed_copy, verified_replace::ReplaceError};

/// The decks named under one count, most notes first.
pub const NAMED_DECKS: usize = 3;
/// Rows read between two looks at the caller's cancellation.
const CANCEL_STRIDE: u32 = 1024;
/// Where a client last was, or a day's housekeeping. No choice of the person's
/// is in them, and studying alone changes them.
const PLACE_KEYS: [&str; 5] = ["activeDecks", "curDeck", "curModel", "lastUnburied", "localOffset"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeckCount {
    /// The name as shown, components joined by `::`.
    pub deck: String,
    pub notes: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteDifference {
    pub notes: u64,
    /// At most [`NAMED_DECKS`]; a note counts in the deck of its first card.
    pub decks: Vec<DeckCount>,
    /// How many further decks hold the rest.
    pub other_decks: u64,
}
/// Named things: how many, and the first name in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamedDifference {
    pub count: u64,
    pub first: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideDifference {
    /// Reviews the other side does not hold, and when the first of them was.
    pub reviews: u64,
    pub first_review: Option<EpochMillis>,
    pub notes_added: NoteDifference,
    /// Notes both sides hold whose text, tags or note type were changed here.
    pub notes_edited: NoteDifference,
    /// Cards only here, of notes that both sides hold.
    pub cards_added: u64,
    /// Cards moved, suspended, flagged or rescheduled here. The schedule of a
    /// card with a review that only one side holds is left to that review.
    pub cards_changed: u64,
    /// Only here, or changed here.
    pub decks: NamedDifference,
    pub notetypes: NamedDifference,
    pub presets: NamedDifference,
}
impl SideDifference {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}
/// Differing rows with the same identity whose two versions both receive credit.
/// Each row appears once here, rather than in either side's differences.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DifferentVersions {
    pub notes: NoteDifference,
    pub cards: u64,
    pub decks: NamedDifference,
    pub notetypes: NamedDifference,
    pub presets: NamedDifference,
}
impl DifferentVersions {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaterVersion {
    Device,
    Other,
}

/// Aggregate only paired differing rows. Every pair must have valid times
/// and the same strict direction; a tie, unknown time or mixed direction vetoes it.
#[derive(Default)]
struct EditTimes {
    seen: bool,
    later: Option<LaterVersion>,
}
impl EditTimes {
    fn see(&mut self, device: i64, other: i64) {
        let later = if timestamp(device, true).is_none() || timestamp(other, true).is_none() || device == other {
            None
        } else if device > other {
            Some(LaterVersion::Device)
        } else {
            Some(LaterVersion::Other)
        };
        self.later = if !self.seen || self.later == later { later } else { None };
        self.seen = true;
    }
}
/// Positive dates through the end of year 9999, in either stored unit.
fn timestamp(value: i64, seconds: bool) -> Option<i64> {
    let millis = if seconds { value.checked_mul(1000) } else { Some(value) };
    millis.filter(|value| (1..=253_402_300_799_999).contains(value))
}
/// Display metadata only: invalid stamps supply no date.
fn activity(latest: &mut Option<EpochMillis>, value: i64, seconds: bool) {
    if let Some(value) = timestamp(value, seconds) {
        *latest = Some(EpochMillis(latest.map_or(value, |at| at.0.max(value))));
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CollectionComparison {
    pub device: SideDifference,
    pub other: SideDifference,
    pub versions: DifferentVersions,
    pub later_version: Option<LaterVersion>,
    /// Latest recorded edit or review, including unchanged rows. Never col.mod.
    pub device_latest_activity: Option<EpochMillis>,
    pub other_latest_activity: Option<EpochMillis>,
    /// Tags or collection settings differ: named by no count above.
    pub settings_differ: bool,
}
impl CollectionComparison {
    pub fn same(&self) -> bool {
        self.device.is_empty() && self.other.is_empty() && self.versions.is_empty() && !self.settings_differ
    }
}

enum Stop {
    Cancelled,
    Storage(StorageError),
}
impl From<rusqlite::Error> for Stop {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage(error.into())
    }
}
type Step<T> = Result<T, Stop>;

/// Counts rows and asks the caller now and then.
struct Cancel<'a> {
    asked: &'a dyn Fn() -> bool,
    rows: u32,
}
impl Cancel<'_> {
    fn check(&mut self) -> Step<()> {
        self.rows = self.rows.wrapping_add(1);
        if self.rows.is_multiple_of(CANCEL_STRIDE) && (self.asked)() {
            return Err(Stop::Cancelled);
        }
        Ok(())
    }
}

/// Which side a changed row is credited to. The later change, both on a tie,
/// and an earlier one too when that side changed the row since this device last
/// synced. Without a last sync that both sides share, an older version is not
/// known to be superseded: both sides are credited.
struct Credit {
    /// Milliseconds.
    last_shared: Option<i64>,
    /// The sync count this device continues from: the server stamped a row at
    /// or above it after that sync, however old the edit itself is.
    next_usn: i64,
}
impl Credit {
    /// Each row's modification time in seconds, and its usn.
    fn sides(&self, device: (i64, i64), other: (i64, i64)) -> (bool, bool) {
        let ((device, device_usn), (other, other_usn)) = (device, other);
        let Some(last_shared) = self.last_shared else { return (true, true) };
        // Seconds against milliseconds: the second of the sync itself counts.
        let since = other_usn >= self.next_usn || other.saturating_mul(1000).saturating_add(999) > last_shared;
        (device >= other || device_usn == -1, other >= device || since)
    }
}

/// Walks both sides of one statement whose first column is the ordered
/// integer key. `visit` gets the device's row, the other side's, or both.
fn walk(
    device: &Connection,
    other: &Connection,
    sql: &str,
    cancel: &mut Cancel<'_>,
    mut visit: impl FnMut(Option<&Row<'_>>, Option<&Row<'_>>) -> rusqlite::Result<()>,
) -> Step<()> {
    let (mut left, mut right) = (device.prepare(sql)?, other.prepare(sql)?);
    let (mut left, mut right) = (left.query([])?, right.query([])?);
    left.advance()?;
    right.advance()?;
    loop {
        cancel.check()?;
        let key = |row: Option<&Row<'_>>| row.map(|row| row.get::<_, i64>(0)).transpose();
        let (a, b) = (key(left.get())?, key(right.get())?);
        let (use_left, use_right) = match (a, b) {
            (None, None) => return Ok(()),
            (Some(a), Some(b)) => (a <= b, b <= a),
            (a, b) => (a.is_some(), b.is_some()),
        };
        visit(left.get().filter(|_| use_left), right.get().filter(|_| use_right))?;
        if use_left {
            left.advance()?;
        }
        if use_right {
            right.advance()?;
        }
    }
}

/// Columns `from..` hold the same values. Text compares as its bytes, so a
/// legacy cell's storage class is no difference by itself.
fn same_cells(a: &Row<'_>, b: &Row<'_>, from: usize) -> rusqlite::Result<bool> {
    fn bytes(value: ValueRef<'_>) -> Option<&[u8]> {
        match value {
            ValueRef::Text(bytes) | ValueRef::Blob(bytes) => Some(bytes),
            _ => None,
        }
    }
    for index in from..a.as_ref().column_count() {
        let (a, b) = (a.get_ref(index)?, b.get_ref(index)?);
        let same = match (bytes(a), bytes(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a == b,
        };
        if !same {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The notes one side is credited with, and the first card's deck of each.
type FirstCard = Option<(i64, i64)>;
#[derive(Default)]
struct Notes {
    added: HashMap<i64, FirstCard>,
    edited: HashMap<i64, FirstCard>,
}
impl Notes {
    fn see_card(&mut self, note: i64, ord: i64, deck: i64) {
        for notes in [&mut self.added, &mut self.edited] {
            if let Some(first) = notes.get_mut(&note) {
                see_first_card(first, ord, deck);
            }
        }
    }
}
fn see_first_card(first: &mut FirstCard, ord: i64, deck: i64) {
    if first.is_none_or(|(seen, _)| ord < seen) {
        *first = Some((ord, deck));
    }
}
fn by_deck(notes: impl ExactSizeIterator<Item = Option<i64>>, names: &Named) -> NoteDifference {
    let total = notes.len() as u64;
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for deck in notes.flatten() {
        if let Some((name, ..)) = names.get(&deck) {
            *counts.entry(name.as_str()).or_default() += 1;
        }
    }
    let mut decks: Vec<_> = counts
        .into_iter()
        .map(|(deck, notes)| DeckCount { deck: deck.to_owned(), notes })
        .collect();
    // Stable, so equal counts stay in name order.
    decks.sort_by_key(|deck| std::cmp::Reverse(deck.notes));
    let other_decks = decks.len().saturating_sub(NAMED_DECKS) as u64;
    decks.truncate(NAMED_DECKS);
    NoteDifference { notes: total, decks, other_decks }
}

/// A small table of named rows: name, modification seconds, usn, content.
type Named = BTreeMap<i64, (String, i64, i64, Vec<u8>)>;
fn named(
    device: &Named,
    other: &Named,
    credit: &Credit,
    times: &mut EditTimes,
) -> (NamedDifference, NamedDifference, NamedDifference) {
    let (mut here, mut there, mut versions) = (Vec::new(), Vec::new(), Vec::new());
    for (id, row) in device {
        match other.get(id) {
            None => here.push(&row.0),
            Some(b) if (&b.0, &b.3) != (&row.0, &row.3) => {
                let (left, right) = credit.sides((row.1, row.2), (b.1, b.2));
                if left && right {
                    versions.push((&row.0, &b.0));
                    times.see(row.1, b.1);
                } else if left {
                    here.push(&row.0);
                } else if right {
                    there.push(&b.0);
                }
            }
            Some(_) => {}
        }
    }
    there.extend(other.iter().filter(|(id, _)| !device.contains_key(id)).map(|(_, row)| &row.0));
    let count = |names: Vec<&String>| NamedDifference {
        count: names.len() as u64,
        first: names.into_iter().min().cloned(),
    };
    let paired = NamedDifference {
        count: versions.len() as u64,
        first: versions.into_iter().min().map(|(a, b)| if a == b { a.clone() } else { format!("{a} / {b}") }),
    };
    (count(here), count(there), paired)
}
/// Length-prefixed, so that two different rows never hash the same bytes.
fn add_cell(content: &mut Vec<u8>, cell: &[u8]) {
    content.extend((cell.len() as u64).to_le_bytes());
    content.extend(cell);
}
fn named_rows(conn: &Connection, sql: &str, latest: &mut Option<EpochMillis>) -> rusqlite::Result<Named> {
    conn.prepare(sql)?
        .query_map([], |row| {
            activity(latest, row.get(2)?, true);
            let mut content = Vec::new();
            add_cell(&mut content, row.get_ref(4)?.as_bytes().unwrap_or_default());
            Ok((row.get(0)?, (human_name(&row.get::<_, String>(1)?), row.get(2)?, row.get(3)?, content)))
        })?
        .collect()
}
/// A note type's fields and card templates belong to it.
fn notetypes(conn: &Connection, latest: &mut Option<EpochMillis>) -> rusqlite::Result<Named> {
    let mut types = named_rows(conn, "SELECT id, name, mtime_secs, usn, config FROM notetypes", latest)?;
    for table in ["fields", "templates"] {
        let mut parts = conn.prepare(&format!("SELECT ntid, ord, name, config FROM {table} ORDER BY ntid, ord"))?;
        let mut parts = parts.query([])?;
        while let Some(row) = parts.next()? {
            if let Some((_, _, _, content)) = types.get_mut(&row.get(0)?) {
                add_cell(content, table.as_bytes());
                add_cell(content, &row.get::<_, i64>(1)?.to_le_bytes());
                add_cell(content, row.get_ref(2)?.as_bytes().unwrap_or_default());
                add_cell(content, row.get_ref(3)?.as_bytes().unwrap_or_default());
            }
        }
    }
    Ok(types)
}
type Settings = (Vec<String>, BTreeMap<String, Vec<u8>>);
/// Tag names and the settings that are a person's choice.
fn settings(conn: &Connection) -> rusqlite::Result<Settings> {
    let tags = conn
        .prepare("SELECT tag FROM tags ORDER BY tag COLLATE BINARY")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut config: BTreeMap<String, Vec<u8>> = conn
        .prepare("SELECT key, val FROM config")?
        .query_map([], |row| Ok((row.get(0)?, row.get_ref(1)?.as_bytes().unwrap_or_default().to_vec())))?
        .collect::<rusqlite::Result<_>>()?;
    config.retain(|key, _| !PLACE_KEYS.contains(&key.as_str()));
    Ok((tags, config))
}

fn compare(
    device: &Connection,
    other: &Connection,
    synced_before: bool,
    cancelled: &dyn Fn() -> bool,
) -> Step<CollectionComparison> {
    let mut cancel = Cancel { asked: cancelled, rows: 0 };
    // Two collections created at different moments never shared a sync.
    let col = |conn: &Connection| {
        conn.query_row("SELECT crt, ls, usn, scm FROM col WHERE id = 1", [], |row| {
            Ok([row.get::<_, i64>(0)?, row.get(1)?, row.get(2)?, row.get(3)?])
        })
    };
    let ([created, last_sync, next_usn, _], [other_created, _, _, other_schema]) = (col(device)?, col(other)?);
    // A schema time after the sync: the server's collection was changed as a
    // whole since, and an upload clears the usn of its rows.
    let shared = synced_before && last_sync > 0 && created == other_created && other_schema <= last_sync;
    let credit = Credit { last_shared: shared.then_some(last_sync), next_usn };
    let mut result = CollectionComparison::default();
    let CollectionComparison {
        device: here, other: there, versions,
        device_latest_activity: latest_here, other_latest_activity: latest_there, ..
    } = &mut result;
    let mut times = EditTimes::default();

    let (mut reviewed_here, mut reviewed_there) = (HashSet::new(), HashSet::new());
    let reviews = "SELECT id, cid, ease, ivl, lastIvl, factor, time, type FROM revlog ORDER BY id";
    walk(device, other, reviews, &mut cancel, |a, b| {
        for (row, latest) in [(a, &mut *latest_here), (b, &mut *latest_there)] {
            if let Some(row) = row {
                activity(latest, row.get(0)?, false);
            }
        }
        // Two devices that answered in the same millisecond each hold a review under one id.
        if let (Some(a), Some(b)) = (a, b)
            && same_cells(a, b, 1)?
        {
            return Ok(());
        }
        for (side, reviewed, row) in [(&mut *here, &mut reviewed_here, a), (&mut *there, &mut reviewed_there, b)] {
            let Some(row) = row else { continue };
            side.reviews += 1;
            if side.first_review.is_none() {
                side.first_review = Some(EpochMillis(row.get(0)?));
            }
            reviewed.insert(row.get::<_, i64>(1)?);
        }
        Ok(())
    })?;

    let (mut notes_here, mut notes_there) = (Notes::default(), Notes::default());
    let mut notes_versions: HashMap<i64, [FirstCard; 2]> = HashMap::new();
    walk(device, other, "SELECT id, mod, usn, mid, tags, flds FROM notes ORDER BY id", &mut cancel, |a, b| {
        for (row, latest) in [(a, &mut *latest_here), (b, &mut *latest_there)] {
            if let Some(row) = row {
                activity(latest, row.get(1)?, true);
            }
        }
        match (a, b) {
            (Some(row), None) => {
                notes_here.added.insert(row.get(0)?, None);
            }
            (None, Some(row)) => {
                notes_there.added.insert(row.get(0)?, None);
            }
            (Some(a), Some(b)) if !same_cells(a, b, 3)? => {
                let (left, right) = credit.sides((a.get(1)?, a.get(2)?), (b.get(1)?, b.get(2)?));
                if left && right {
                    notes_versions.insert(a.get(0)?, [None; 2]);
                    times.see(a.get(1)?, b.get(1)?);
                } else if left {
                    notes_here.edited.insert(a.get(0)?, None);
                } else if right {
                    notes_there.edited.insert(b.get(0)?, None);
                }
            }
            _ => {}
        }
        Ok(())
    })?;

    // A sibling put off until tomorrow (queues -2 and -3) is the day's
    // housekeeping: such a card compares by everything but its queue. The deck
    // of a card in a filtered deck is its home deck.
    let cards = "SELECT id, mod, usn, nid, ord, CASE WHEN odid != 0 THEN odid ELSE did END,
        queue, flags, type, odid, due, ivl, factor, reps, lapses, left, odue, data FROM cards ORDER BY id";
    walk(device, other, cards, &mut cancel, |a, b| {
        for (side, (row, notes, latest)) in
            [(a, &mut notes_here, &mut *latest_here), (b, &mut notes_there, &mut *latest_there)].into_iter().enumerate()
        {
            if let Some(row) = row {
                activity(latest, row.get(1)?, true);
                notes.see_card(row.get(3)?, row.get(4)?, row.get(5)?);
                if let Some(first) = notes_versions.get_mut(&row.get::<_, i64>(3)?) {
                    see_first_card(&mut first[side], row.get(4)?, row.get(5)?);
                }
            }
        }
        match (a, b) {
            (Some(row), None) if !notes_here.added.contains_key(&row.get(3)?) => here.cards_added += 1,
            (None, Some(row)) if !notes_there.added.contains_key(&row.get(3)?) => there.cards_added += 1,
            (Some(a), Some(b)) => {
                let (from, to): (i64, i64) = (a.get(6)?, b.get(6)?);
                let buried = |queue| matches!(queue, -3 | -2);
                // No review explains a move, a suspension or a flag.
                let chosen = a.get::<_, i64>(5)? != b.get::<_, i64>(5)?
                    || (from == -1) != (to == -1)
                    || a.get::<_, i64>(7)? != b.get::<_, i64>(7)?;
                let rescheduled = (from != to && !buried(from) && !buried(to)) || !same_cells(a, b, 8)?;
                if chosen || rescheduled {
                    // A side's own review explains its new schedule. With no
                    // shared sync, a review on either side explains both.
                    let card = a.get(0)?;
                    let (seen_here, seen_there) = (reviewed_here.contains(&card), reviewed_there.contains(&card));
                    let apart = credit.last_shared.is_none();
                    let (left, right) = credit.sides((a.get(1)?, a.get(2)?), (b.get(1)?, b.get(2)?));
                    let left = left && (chosen || !(seen_here || apart && seen_there));
                    let right = right && (chosen || !(seen_there || apart && seen_here));
                    if left && right {
                        versions.cards += 1;
                        times.see(a.get(1)?, b.get(1)?);
                    } else {
                        here.cards_changed += u64::from(left);
                        there.cards_changed += u64::from(right);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    // A deck's `common` holds the day's counters and whether it is folded.
    let decks = "SELECT id, name, mtime_secs, usn, kind FROM decks";
    let decks_here = named_rows(device, decks, latest_here)?;
    let decks_there = named_rows(other, decks, latest_there)?;
    here.notes_added = by_deck(notes_here.added.values().map(|first| first.map(|(_, deck)| deck)), &decks_here);
    here.notes_edited = by_deck(notes_here.edited.values().map(|first| first.map(|(_, deck)| deck)), &decks_here);
    there.notes_added = by_deck(notes_there.added.values().map(|first| first.map(|(_, deck)| deck)), &decks_there);
    there.notes_edited = by_deck(notes_there.edited.values().map(|first| first.map(|(_, deck)| deck)), &decks_there);
    // Both first cards must agree on the deck's identity and name. The device
    // supplies both the id and name; a move or rename supplies no shared context.
    versions.notes = by_deck(
        notes_versions.values().map(|first| match *first {
            [Some((_, a)), Some((_, b))] if a == b => match (decks_here.get(&a), decks_there.get(&b)) {
                (Some(left), Some(right)) if left.0 == right.0 => Some(a),
                _ => None,
            },
            _ => None,
        }),
        &decks_here,
    );
    let presets = "SELECT id, name, mtime_secs, usn, config FROM deck_config";
    (here.decks, there.decks, versions.decks) = named(&decks_here, &decks_there, &credit, &mut times);
    (here.presets, there.presets, versions.presets) = named(
        &named_rows(device, presets, latest_here)?,
        &named_rows(other, presets, latest_there)?,
        &credit,
        &mut times,
    );
    (here.notetypes, there.notetypes, versions.notetypes) = named(
        &notetypes(device, latest_here)?,
        &notetypes(other, latest_there)?,
        &credit,
        &mut times,
    );
    result.later_version = times.later;
    result.settings_differ = settings(device)? != settings(other)?;
    Ok(result)
}

impl Reader {
    /// Compares the open collection, in one read view, with a closed collection
    /// file that a package inspection just produced. `None`: `cancelled` said
    /// so, or the file has a schema this cannot read. `synced_before`: this
    /// collection last synced with the one the file is a copy of.
    ///
    /// It holds a read transaction for the whole walk: never call it on the
    /// interactive or query reader.
    pub fn compare_with_closed_copy(
        &self,
        path: &std::path::Path,
        synced_before: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<CollectionComparison>, ReplaceError> {
        if cancelled() {
            return Ok(None);
        }
        let Some(other) = open_closed_copy(path)? else { return Ok(None) };
        let view = self.begin_snapshot()?;
        let compared = compare(view.conn(), &other, synced_before, cancelled);
        drop(view);
        match compared {
            Ok(comparison) => Ok(Some(comparison)),
            Err(Stop::Cancelled) => Ok(None),
            Err(Stop::Storage(error)) => Err(error.into()),
        }
    }
}
