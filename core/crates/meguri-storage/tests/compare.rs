//! sync/meguri-provider MP6.3 row 4: what each of two collections holds that
//! the other lacks.
#![cfg(feature = "test-hooks")]

mod common;

use std::{cell::Cell, path::Path};

use common::clock;
use meguri_model::{
    card::CardQueue,
    config::ConfigEntry,
    ids::{CardId, DeckId, NoteId, NotetypeId, RevlogId},
    rng::SeededRandom,
    time::{EpochMillis, EpochSecs},
    usn::Usn,
};
use meguri_storage::{
    OpenOptions, OpenedCollection, ReadRows, ReaderRole, StampMode, WriteScope,
    compare::{CollectionComparison, DeckCount, NamedDifference, SideDifference},
    open_collection,
};

const LAST_SYNC: i64 = 1_000;

fn open(path: &Path) -> OpenedCollection {
    open_collection(path, &OpenOptions::new(&clock(), &SeededRandom::new(7))).unwrap()
}
fn write(collection: &OpenedCollection, body: impl FnOnce(&mut WriteScope<'_>)) {
    let frozen = clock();
    let mut scope = collection.writer().begin_write(StampMode::Raw, &frozen, None).unwrap();
    body(&mut scope);
    scope.commit().unwrap();
}
fn add_note(scope: &mut WriteScope<'_>, id: i64, deck: i64) {
    let mut note = common::note(70, &[&format!("front {id}"), "back"]);
    note.id = NoteId(id);
    note.mtime = EpochSecs(500);
    scope.put(&note).unwrap();
    let mut card = common::card(note.id, 0);
    card.id = CardId(id);
    card.deck_id = DeckId(deck);
    card.mtime = EpochSecs(500);
    scope.put(&card).unwrap();
}
fn add_review(scope: &mut WriteScope<'_>, id: i64, card: i64) {
    let mut review = common::revlog(CardId(card), 900);
    review.id = RevlogId(id);
    scope.put(&review).unwrap();
}
fn edit_note(scope: &mut WriteScope<'_>, id: i64, at: i64, usn: i32) {
    let mut note = scope.note(NoteId(id)).unwrap().unwrap();
    note.fields = format!("edited at {at}\u{1f}back");
    note.mtime = EpochSecs(at);
    note.usn = Usn(usn);
    scope.put(&note).unwrap();
}
fn edit_card(scope: &mut WriteScope<'_>, id: i64, at: i64, change: impl FnOnce(&mut meguri_model::card::Card)) {
    let mut card = scope.card(CardId(id)).unwrap().unwrap();
    change(&mut card);
    card.mtime = EpochSecs(at);
    scope.put(&card).unwrap();
}

/// Four decks, one note type, notes 1 to 9 with a card and a review each.
struct Pair {
    _dir: tempfile::TempDir,
    device: OpenedCollection,
    other: OpenedCollection,
    copy: std::path::PathBuf,
}
fn pair() -> Pair {
    let (dir, path) = common::empty_collection();
    let base = open(&path);
    write(&base, |scope| {
        let mut col = scope.col().unwrap();
        col.last_sync = EpochMillis(LAST_SYNC * 1000);
        col.schema_modified = EpochMillis(1);
        col.usn = Usn(50);
        scope.put_col(&col).unwrap();
        for (id, name) in [(11, "Geography"), (12, "Languages\u{1f}Spanish"), (13, "Music"), (14, "Art")] {
            let mut deck = common::deck(name);
            deck.id = DeckId(id);
            deck.mtime = EpochSecs(500);
            scope.put(&deck).unwrap();
        }
        let mut notetype = common::notetype("Country", &["Front", "Back"], &["Card"]);
        notetype.id = NotetypeId(70);
        notetype.mtime = EpochSecs(500);
        scope.put_notetype(&notetype).unwrap();
        for id in 1..=9 {
            add_note(scope, id, 11);
            add_review(scope, id * 10, id);
        }
    });
    base.close().unwrap();
    let copy = dir.path().join("server.anki2");
    std::fs::copy(&path, &copy).unwrap();
    Pair { device: open(&path), other: open(&copy), copy, _dir: dir }
}
impl Pair {
    fn compare(self) -> CollectionComparison {
        self.compare_until(true, &|| false).unwrap()
    }
    fn compare_until(self, synced_before: bool, cancelled: &dyn Fn() -> bool) -> Option<CollectionComparison> {
        // As a package's inspection leaves it: one file, no write-ahead log.
        self.other.close().unwrap();
        let plain = common::plain(&self.copy);
        plain.pragma_update(None, "journal_mode", "delete").unwrap();
        drop(plain);
        let before = std::fs::read(&self.copy).unwrap();
        let reader = self.device.open_reader(ReaderRole::Sync).unwrap();
        let compared = reader.compare_with_closed_copy(&self.copy, synced_before, cancelled).unwrap();
        assert_eq!(std::fs::read(&self.copy).unwrap(), before);
        compared
    }
}
fn only(name: &str) -> NamedDifference {
    NamedDifference { count: 1, first: Some(name.into()) }
}

#[test]
fn equal_collections_have_no_difference() {
    let compared = pair().compare();
    assert!(compared.same(), "{compared:?}");
}

#[test]
fn studying_alone_and_the_last_place_are_no_difference() {
    let pair = pair();
    write(&pair.device, |scope| {
        let mut deck = scope.deck(DeckId(11)).unwrap().unwrap();
        deck.common.new_studied = 9;
        deck.common.study_collapsed = true;
        deck.mtime = EpochSecs(2_000);
        scope.put(&deck).unwrap();
        let place = ConfigEntry { key: "curDeck".into(), value: b"12".to_vec(), ..Default::default() };
        scope.put(&place).unwrap();
        // A sibling put off until tomorrow.
        edit_card(scope, 3, 2_000, |card| card.queue = CardQueue::BuriedByScheduler);
    });
    assert!(pair.compare().same());
}

#[test]
fn rows_on_one_side_are_counted_there_with_their_decks() {
    let pair = pair();
    write(&pair.device, |scope| {
        for (id, deck) in [(101, 12), (102, 12), (103, 11), (104, 13), (105, 14)] {
            add_note(scope, id, deck);
        }
        add_review(scope, 5_000, 1);
        add_review(scope, 6_000, 101);
    });
    write(&pair.other, |scope| {
        let mut second = common::card(NoteId(4), 1);
        second.id = CardId(404);
        scope.put(&second).unwrap();
    });
    let CollectionComparison { device, other, settings_differ } = pair.compare();
    assert!(!settings_differ);
    assert_eq!((device.reviews, device.first_review), (2, Some(EpochMillis(5_000))));
    assert_eq!(device.notes_added.notes, 5);
    let decks: Vec<_> = device.notes_added.decks.iter().map(|d| (d.deck.as_str(), d.notes)).collect();
    assert_eq!(decks, [("Languages::Spanish", 2), ("Art", 1), ("Geography", 1)]);
    assert_eq!(device.notes_added.other_decks, 1);
    // The new notes' own cards are those notes, not a second difference.
    assert_eq!(device.cards_added, 0);
    assert_eq!(other, SideDifference { cards_added: 1, ..Default::default() });
}

#[test]
fn an_edit_is_credited_to_the_later_side_and_to_both_when_both_changed_since_the_last_sync() {
    let pair = pair();
    write(&pair.device, |scope| {
        edit_note(scope, 1, 2_000, -1);
        // Edited here before the server's own later edit.
        edit_note(scope, 2, 2_000, -1);
        // Edited here after the server's edit, which this device never saw.
        edit_note(scope, 3, 3_000, -1);
        // The server's version was already seen: only this device changed it.
        edit_note(scope, 4, 900, 0);
    });
    write(&pair.other, |scope| {
        edit_note(scope, 2, 2_500, 9);
        edit_note(scope, 3, 2_500, 9);
        edit_note(scope, 5, 2_500, 9);
    });
    let compared = pair.compare();
    let geography = |notes| vec![DeckCount { deck: "Geography".into(), notes }];
    assert_eq!((compared.device.notes_edited.notes, compared.device.notes_edited.decks), (4, geography(4)));
    assert_eq!((compared.other.notes_edited.notes, compared.other.notes_edited.decks), (3, geography(3)));
    assert_eq!(compared.device.notes_added.notes + compared.other.notes_added.notes, 0);
}

#[test]
fn a_card_with_a_review_on_one_side_is_left_to_that_review() {
    let pair = pair();
    write(&pair.device, |scope| {
        add_review(scope, 5_000, 1);
        edit_card(scope, 1, 2_000, |card| card.reps = 1);
        edit_card(scope, 2, 2_000, |card| card.deck_id = DeckId(13));
        edit_card(scope, 3, 2_000, |card| card.queue = CardQueue::Suspended);
        edit_card(scope, 4, 2_000, |card| card.flags = 2);
    });
    let compared = pair.compare();
    assert_eq!((compared.device.reviews, compared.device.cards_changed), (1, 3));
    assert!(compared.other.is_empty());
}

#[test]
fn a_review_hides_no_suspension_flag_or_move_made_on_the_other_side() {
    let pair = pair();
    write(&pair.device, |scope| {
        edit_card(scope, 1, 2_000, |card| {
            card.usn = Usn(-1);
            card.flags = 2;
        });
        edit_card(scope, 2, 2_000, |card| {
            card.usn = Usn(-1);
            card.queue = CardQueue::Suspended;
        });
        // Rescheduled here without a review.
        edit_card(scope, 3, 2_000, |card| {
            card.usn = Usn(-1);
            card.lapses = 5;
        });
    });
    write(&pair.other, |scope| {
        add_review(scope, 5_000, 1);
        edit_card(scope, 1, 3_000, |card| card.reps = 1);
        // Put off until tomorrow there, suspended here.
        edit_card(scope, 2, 1_500, |card| card.queue = CardQueue::BuriedByUser);
        add_review(scope, 5_001, 3);
        edit_card(scope, 3, 3_000, |card| card.reps = 1);
    });
    let compared = pair.compare();
    assert_eq!((compared.other.reviews, compared.device.cards_changed), (2, 3), "{compared:?}");
}

#[test]
fn an_older_version_is_superseded_only_after_a_sync_that_both_share() {
    let changed = || {
        let pair = pair();
        write(&pair.device, |scope| edit_note(scope, 1, 2_000, -1));
        pair
    };
    let shared = changed().compare();
    assert_eq!((shared.device.notes_edited.notes, shared.other.notes_edited.notes), (1, 0));
    let apart = changed().compare_until(false, &|| false).unwrap();
    assert_eq!((apart.device.notes_edited.notes, apart.other.notes_edited.notes), (1, 1));
}

/// It was edited there before this device's last sync and arrived after it.
#[test]
fn an_edit_that_reached_the_server_late_is_listed() {
    let pair = pair();
    write(&pair.device, |scope| {
        edit_note(scope, 1, 2_000, -1);
        edit_note(scope, 2, 2_000, -1);
    });
    write(&pair.other, |scope| {
        edit_note(scope, 1, 900, 50);
        edit_note(scope, 2, 900, 49);
    });
    let compared = pair.compare();
    assert_eq!((compared.device.notes_edited.notes, compared.other.notes_edited.notes), (2, 1), "{compared:?}");
}

#[test]
fn two_reviews_under_one_id_are_listed_on_both_sides() {
    let pair = pair();
    write(&pair.device, |scope| add_review(scope, 5_000, 1));
    write(&pair.other, |scope| add_review(scope, 5_000, 2));
    let compared = pair.compare();
    assert_eq!((compared.device.reviews, compared.other.reviews), (1, 1), "{compared:?}");
}

#[test]
fn decks_note_types_presets_and_settings_are_named() {
    let pair = pair();
    write(&pair.device, |scope| {
        let mut notetype = scope.notetype(NotetypeId(70)).unwrap().unwrap();
        notetype.fields.push(common::notetype("", &["x", "y", "Capital"], &["Card"]).fields.remove(2));
        notetype.mtime = EpochSecs(2_000);
        scope.put_notetype(&notetype).unwrap();
        let mut preset = common::preset("Slow");
        preset.id = meguri_model::ids::DeckConfigId(77);
        scope.put(&preset).unwrap();
    });
    write(&pair.other, |scope| {
        let mut deck = scope.deck(DeckId(13)).unwrap().unwrap();
        deck.name = "Music\u{1f}Theory".into();
        deck.mtime = EpochSecs(2_000);
        scope.put(&deck).unwrap();
        scope.put(&common::tag("later")).unwrap();
    });
    let compared = pair.compare();
    assert_eq!((compared.device.notetypes, compared.device.presets), (only("Country"), only("Slow")));
    assert_eq!(compared.device.decks, NamedDifference::default());
    assert_eq!(compared.other.decks, only("Music::Theory"));
    assert!(compared.settings_differ);
}

#[test]
fn a_cancelled_comparison_gives_nothing_and_releases_its_read_view() {
    let pair = pair();
    write(&pair.device, |scope| {
        for id in 1_000..3_000 {
            add_review(scope, id, 1);
        }
    });
    let asked = Cell::new(0);
    let cancelled = || {
        asked.set(asked.get() + 1);
        // Not before the walk, but during it.
        asked.get() == 2
    };
    assert_eq!(pair.compare_until(true, &cancelled), None);
    assert_eq!(asked.get(), 2);
}
