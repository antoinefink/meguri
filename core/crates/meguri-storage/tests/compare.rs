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
    compare::{CollectionComparison, DeckCount, DifferentVersions, LaterVersion, NamedDifference, SideDifference},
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
    let CollectionComparison { device, other, versions, settings_differ, .. } = pair.compare();
    assert!(versions.is_empty());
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
    assert_eq!((compared.device.notes_edited.notes, compared.device.notes_edited.decks), (2, geography(2)));
    assert_eq!((compared.other.notes_edited.notes, compared.other.notes_edited.decks), (1, geography(1)));
    assert_eq!((compared.versions.notes.notes, compared.versions.notes.decks), (2, geography(2)));
    assert_eq!(compared.later_version, None); // The two paired notes have opposite edit directions.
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
    assert_eq!((compared.other.reviews, compared.device.cards_changed, compared.other.cards_changed), (2, 1, 0), "{compared:?}");
    assert_eq!(compared.versions, DifferentVersions { cards: 2, ..Default::default() });
    assert_eq!(compared.later_version, None);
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
    assert!(apart.device.is_empty() && apart.other.is_empty());
    assert_eq!(apart.versions.notes.notes, 1);
    assert_eq!(apart.later_version, Some(LaterVersion::Device));
    assert!(!apart.same());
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
    assert_eq!((compared.device.notes_edited.notes, compared.other.notes_edited.notes, compared.versions.notes.notes), (1, 0, 1), "{compared:?}");
    assert_eq!(compared.later_version, Some(LaterVersion::Device));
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

#[test]
fn a_server_schema_change_lists_27_note_versions_and_one_type_once() {
    let pair = pair();
    for collection in [&pair.device, &pair.other] {
        write(collection, |scope| {
            for id in 10..=27 { add_note(scope, id, 11); }
        });
    }
    write(&pair.other, |scope| {
        for id in 1..=27 { edit_note(scope, id, 2_000, 0); }
        let mut nt = scope.notetype(NotetypeId(70)).unwrap().unwrap();
        nt.fields[0].name = "Question".into();
        nt.mtime = EpochSecs(2_000);
        scope.put_notetype(&nt).unwrap();
        let mut col = scope.col().unwrap();
        col.schema_modified = EpochMillis(LAST_SYNC * 1000 + 1);
        // Download rewrites this value; it must never be shown as recorded activity.
        col.modified = EpochMillis(9_000_000_000_000);
        scope.put_col(&col).unwrap();
    });
    let compared = pair.compare();
    assert!(compared.device.is_empty() && compared.other.is_empty());
    assert_eq!(compared.versions.notes.notes, 27);
    assert_eq!(compared.versions.notes.decks, vec![DeckCount { deck: "Geography".into(), notes: 27 }]);
    assert_eq!(compared.versions.notetypes, only("Country"));
    assert_eq!(compared.versions.cards, 0);
    assert_eq!(compared.later_version, Some(LaterVersion::Other));
    assert_eq!(compared.device_latest_activity, Some(EpochMillis(500_000)));
    assert_eq!(compared.other_latest_activity, Some(EpochMillis(2_000_000)));
    assert!(!compared.same());
}

#[test]
fn paired_direction_requires_every_record_to_have_strict_positive_times() {
    for (device_time, other_time, expected) in [
        (2_000, 3_000, Some(LaterVersion::Other)),
        (3_000, 2_000, Some(LaterVersion::Device)),
        (2_000, 2_000, None), (0, 2_000, None), (2_000, -1, None),
        (i64::MAX, 2_000, None), (2_000, i64::MAX, None),
        (253_402_300_800, 2_000, None), (2_000, 253_402_300_800, None),
        (253_402_300_798, 253_402_300_799, Some(LaterVersion::Other)),
    ] {
        let pair = pair();
        write(&pair.device, |scope| edit_note(scope, 1, device_time, 0));
        write(&pair.other, |scope| edit_note(scope, 1, other_time, 0));
        // Equal times still need differing content.
        common::exec(pair.other.writer(), "UPDATE notes SET tags = 'other' WHERE id = 1");
        let compared = pair.compare_until(false, &|| false).unwrap();
        assert_eq!(compared.versions.notes.notes, 1);
        assert!(compared.device.is_empty() && compared.other.is_empty());
        assert_eq!(compared.later_version, expected, "{compared:?}");
    }
}

#[test]
fn a_tie_or_missing_time_vetoes_direction_even_among_later_pairs() {
    for veto in [0, 500, i64::MAX, 253_402_300_800] {
        let pair = pair();
        write(&pair.other, |scope| {
            edit_note(scope, 1, 2_000, 0);
            edit_note(scope, 2, veto, 0);
            edit_note(scope, 3, 3_000, 0);
        });
        let compared = pair.compare_until(false, &|| false).unwrap();
        assert_eq!(compared.versions.notes.notes, 3);
        assert_eq!(compared.later_version, None);
    }
}

#[test]
fn shared_notes_name_only_a_matching_first_card_deck_on_both_sides() {
    // Both card walks visit card 1 before card 101. Their ordinal, rather than
    // visit order, chooses the first card independently on each side.
    for (device_ord, server_ord, server_deck, renamed, expected) in [
        (1, 1, 12, false, Some("Languages::Spanish")),
        (1, 0, 12, false, None), // Different first-card ordinals select different decks.
        (1, 1, 13, false, None), // The first cards have different deck ids.
        (1, 1, 12, true, None), // Same deck id, different names.
    ] {
        let pair = pair();
        for (collection, ord, deck, at) in [(&pair.device, device_ord, 12, 2_000), (&pair.other, server_ord, server_deck, 3_000)] {
            write(collection, |scope| {
                edit_note(scope, 1, at, 0);
                let mut first = scope.card(CardId(1)).unwrap().unwrap();
                first.ord = ord;
                scope.put(&first).unwrap();
                let mut card = common::card(NoteId(1), if ord == 0 { 1 } else { 0 });
                card.id = CardId(101);
                card.deck_id = DeckId(deck);
                scope.put(&card).unwrap();
            });
        }
        if renamed {
            write(&pair.other, |scope| {
                let mut deck = scope.deck(DeckId(12)).unwrap().unwrap();
                deck.name = "Other languages".into();
                scope.put(&deck).unwrap();
            });
        }
        let compared = pair.compare_until(false, &|| false).unwrap();
        let expected = expected.map(|deck| DeckCount { deck: deck.into(), notes: 1 }).into_iter().collect::<Vec<_>>();
        assert_eq!(compared.versions.notes.notes, 1);
        assert_eq!(compared.versions.notes.decks, expected, "{compared:?}");
    }
}

#[test]
fn shared_notes_keep_partial_common_deck_counts_after_a_card_moves() {
    let pair = pair();
    write(&pair.other, |scope| {
        edit_note(scope, 1, 2_000, 0);
        edit_note(scope, 2, 2_000, 0);
        edit_card(scope, 2, 2_000, |card| card.deck_id = DeckId(12));
    });
    let compared = pair.compare_until(false, &|| false).unwrap();
    assert_eq!(compared.versions.notes.notes, 2);
    assert_eq!(compared.versions.notes.decks, vec![DeckCount { deck: "Geography".into(), notes: 1 }]);
    assert_eq!(compared.versions.notes.other_decks, 0);
}

#[test]
fn equal_counts_and_names_never_pair_distinct_identities() {
    let pair = pair();
    for (collection, id) in [(&pair.device, 101), (&pair.other, 102)] {
        write(collection, |scope| {
            add_note(scope, id, 11);
            let mut deck = common::deck("Same name");
            deck.id = DeckId(id);
            scope.put(&deck).unwrap();
        });
    }
    write(&pair.device, |scope| edit_note(scope, 1, 2_000, -1));
    write(&pair.other, |scope| edit_note(scope, 2, 2_500, 0));
    let compared = pair.compare();
    assert!(compared.versions.is_empty());
    assert_eq!(compared.device.notes_edited.notes, 1);
    assert_eq!(compared.other.notes_edited.notes, 1);
    assert_eq!(compared.device.notes_added.notes, 1);
    assert_eq!(compared.other.notes_added.notes, 1);
    assert_eq!(compared.device.decks, only("Same name"));
    assert_eq!(compared.other.decks, only("Same name"));
    assert_eq!(compared.later_version, None);
}

#[test]
fn shared_versions_keep_exclusive_losses_and_settings_separate() {
    let pair = pair();
    write(&pair.device, |scope| {
        add_note(scope, 101, 12);
        edit_note(scope, 1, 2_000, 0);
        scope.put(&common::tag("device")).unwrap();
    });
    write(&pair.other, |scope| {
        add_review(scope, 8_000, 3);
        edit_note(scope, 1, 3_000, 0);
    });
    let compared = pair.compare_until(false, &|| false).unwrap();
    assert_eq!(compared.device.notes_added.notes, 1);
    assert_eq!(compared.other.reviews, 1);
    assert_eq!(compared.versions.notes.notes, 1);
    assert_eq!(compared.later_version, Some(LaterVersion::Other));
    assert!(compared.settings_differ && !compared.same());
}

#[test]
fn named_pairs_and_cards_contribute_to_the_same_direction() {
    let pair = pair();
    for (collection, at, suffix) in [(&pair.device, 1_000, "Device"), (&pair.other, 2_000, "Server")] {
        write(collection, |scope| {
            let mut deck = scope.deck(DeckId(11)).unwrap().unwrap();
            deck.name = format!("Geography {suffix}");
            deck.mtime = EpochSecs(at);
            scope.put(&deck).unwrap();
            let mut nt = scope.notetype(NotetypeId(70)).unwrap().unwrap();
            nt.name = format!("Country {suffix}");
            nt.mtime = EpochSecs(at);
            scope.put_notetype(&nt).unwrap();
            let mut preset = common::preset(&format!("Normal {suffix}"));
            preset.id = meguri_model::ids::DeckConfigId(77);
            preset.mtime = EpochSecs(at);
            scope.put(&preset).unwrap();
            edit_card(scope, 1, at, |card| card.flags = if at == 1_000 { 1 } else { 2 });
        });
    }
    let compared = pair.compare_until(false, &|| false).unwrap();
    assert!(compared.device.is_empty() && compared.other.is_empty());
    assert_eq!(compared.versions.cards, 1);
    assert_eq!(compared.versions.decks, only("Geography Device / Geography Server"));
    assert_eq!(compared.versions.notetypes, only("Country Device / Country Server"));
    assert_eq!(compared.versions.presets, only("Normal Device / Normal Server"));
    assert_eq!(compared.later_version, Some(LaterVersion::Other));
}

#[test]
fn a_named_pair_can_veto_the_notes_direction() {
    for at in [2_000, i64::MAX, 253_402_300_800] {
        let pair = pair();
        write(&pair.other, |scope| edit_note(scope, 1, 2_000, 0));
        write(&pair.device, |scope| {
            let mut deck = scope.deck(DeckId(11)).unwrap().unwrap();
            deck.name = "Geography renamed".into();
            deck.mtime = EpochSecs(at);
            scope.put(&deck).unwrap();
        });
        let compared = pair.compare_until(false, &|| false).unwrap();
        assert_eq!(compared.versions.notes.notes, 1);
        assert_eq!(compared.versions.decks.count, 1);
        assert_eq!(compared.later_version, None);
    }
}

#[test]
fn an_invalid_card_time_vetoes_the_notes_direction() {
    for at in [i64::MAX, 253_402_300_800] {
        let pair = pair();
        write(&pair.other, |scope| {
            edit_note(scope, 1, 2_000, 0);
            edit_card(scope, 1, at, |card| card.flags = 1);
        });
        let compared = pair.compare_until(false, &|| false).unwrap();
        assert_eq!(compared.versions.notes.notes, 1);
        assert_eq!(compared.versions.cards, 1);
        assert_eq!(compared.later_version, None);
    }
}

#[test]
fn review_suppression_precedes_pairing_and_does_not_supply_edit_direction() {
    let pair = pair();
    write(&pair.other, |scope| {
        add_review(scope, 5_000, 1);
        edit_card(scope, 1, 2_000, |card| card.reps = 1);
    });
    let compared = pair.compare_until(false, &|| false).unwrap();
    assert_eq!(compared.other.reviews, 1);
    assert_eq!(compared.device.cards_changed + compared.other.cards_changed, 0);
    assert!(compared.versions.is_empty());
    assert_eq!(compared.later_version, None);
}

/// Reset only synthetic records, leaving content identical on both sides.
fn clear_activity(pair: &Pair) {
    for collection in [&pair.device, &pair.other] {
        for (table, column) in [("notes", "mod"), ("cards", "mod"), ("decks", "mtime_secs"),
            ("deck_config", "mtime_secs"), ("notetypes", "mtime_secs")] {
            common::exec(collection.writer(), &format!("UPDATE {table} SET {column} = 0"));
        }
        common::exec(collection.writer(), "DELETE FROM revlog");
    }
}

#[test]
fn latest_activity_includes_unchanged_rows_and_converts_seconds_once() {
    for (table, column) in [("notes", "mod"), ("cards", "mod"), ("decks", "mtime_secs"),
        ("deck_config", "mtime_secs"), ("notetypes", "mtime_secs")] {
        let pair = pair();
        // The empty builder may not have a preset: supply one on both sides.
        for collection in [&pair.device, &pair.other] {
            write(collection, |scope| {
                let mut preset = common::preset("Normal");
                preset.id = meguri_model::ids::DeckConfigId(77);
                scope.put(&preset).unwrap();
            });
        }
        clear_activity(&pair);
        common::exec(pair.device.writer(), &format!("UPDATE {table} SET {column} = 1800000000"));
        common::exec(pair.other.writer(), &format!("UPDATE {table} SET {column} = 1800000001"));
        let compared = pair.compare();
        assert!(compared.same(), "{compared:?}");
        assert_eq!(compared.device_latest_activity, Some(EpochMillis(1_800_000_000_000)), "{table}");
        assert_eq!(compared.other_latest_activity, Some(EpochMillis(1_800_000_001_000)), "{table}");
        assert!(compared.versions.is_empty() && compared.later_version.is_none());
    }
}

#[test]
fn review_ids_are_milliseconds_and_compete_with_row_times() {
    let pair = pair();
    for collection in [&pair.device, &pair.other] {
        write(collection, |scope| add_review(scope, 1_800_000_000_123, 1));
    }
    // The review is unchanged; the device also has a later edit stamp with unchanged text.
    common::exec(pair.device.writer(), "UPDATE notes SET mod = 1800000001 WHERE id = 1");
    let compared = pair.compare();
    assert!(compared.same());
    assert_eq!(compared.device_latest_activity, Some(EpochMillis(1_800_000_001_000)));
    assert_eq!(compared.other_latest_activity, Some(EpochMillis(1_800_000_000_123)));
}

#[test]
fn missing_nonpositive_and_overflowing_activity_never_invents_a_date() {
    for (table, column) in [("notes", "mod"), ("cards", "mod"), ("decks", "mtime_secs"),
        ("deck_config", "mtime_secs"), ("notetypes", "mtime_secs")] {
        for stamp in [0, -1, 253_402_300_800, i64::MAX] {
            let pair = pair();
            for collection in [&pair.device, &pair.other] {
                write(collection, |scope| {
                    let mut preset = common::preset("Normal");
                    preset.id = meguri_model::ids::DeckConfigId(77);
                    scope.put(&preset).unwrap();
                });
            }
            clear_activity(&pair);
            for collection in [&pair.device, &pair.other] {
                common::exec(collection.writer(), &format!("UPDATE {table} SET {column} = {stamp}"));
                // Even a positive collection modification time is irrelevant to row activity.
                common::exec(collection.writer(), "UPDATE col SET mod = 1800000000999");
            }
            let compared = pair.compare();
            assert!(compared.same());
            assert_eq!(compared.device_latest_activity, None, "{table}: {stamp}");
            assert_eq!(compared.other_latest_activity, None, "{table}: {stamp}");
        }
    }
}

#[test]
fn review_activity_rejects_out_of_range_milliseconds_and_accepts_year_9999() {
    for (stamp, expected) in [(0, None), (-1, None), (i64::MAX, None),
        (253_402_300_800_000, None), (253_402_300_799_999, Some(EpochMillis(253_402_300_799_999)))] {
        let pair = pair();
        clear_activity(&pair);
        for collection in [&pair.device, &pair.other] {
            write(collection, |scope| add_review(scope, 5_000, 1));
            common::exec(collection.writer(), &format!("UPDATE revlog SET id = {stamp}"));
        }
        let compared = pair.compare();
        assert!(compared.same());
        assert_eq!(compared.device_latest_activity, expected, "{stamp}");
        assert_eq!(compared.other_latest_activity, expected, "{stamp}");
    }
}
