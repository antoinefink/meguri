//! `sched/review-session` C13.1: the review's Delete Note takes the note and
//! all its cards as one step of the session, and its undo puts the card that
//! was shown first.
mod session_support;
use meguri_engine::{
    CancelToken, EngineError, OpSource, ProgressSink, SessionId, StepKind, UndoScope, UndoStatus,
    session::{CurrentChange, Head, HeadDiff, SessionEvent},
};
use meguri_model::{
    clock::Clock,
    ids::{CardId, DeckId, NoteId},
    time::EpochMillis,
};
use meguri_sched::answer::Rating;
use meguri_storage::{ReadRows, ReaderRole, Table};
use session_support::Harness;

/// The spec's example: note A with three new cards, note B with one.
struct Example {
    h: Harness,
    a: NoteId,
    a_cards: Vec<CardId>,
    b_card: CardId,
}

fn example() -> Example {
    let h = Harness::new(0);
    let template = |name: &str, front: &str| meguri_engine::notetypes::NewTemplate {
        name: name.into(),
        front: front.into(),
        back: "{{Back}}".into(),
        ..Default::default()
    };
    let nt = meguri_engine::notetypes::add(
        &h.collection,
        meguri_engine::notetypes::NewNotetype {
            name: "Three faces".into(),
            kind: meguri_engine::notetypes::NotetypeKind::Standard,
            fields: vec!["Front".into(), "Back".into(), "More".into()],
            templates: vec![
                template("One", "{{Front}}"),
                template("Two", "{{#More}}{{More}} 2{{/More}}"),
                template("Three", "{{#More}}{{More}} 3{{/More}}"),
            ],
            css: None,
        },
    )
    .unwrap()
    .value
    .id;
    let add = |front: &str, more: &str| {
        meguri_engine::notes::add(
            &h.collection,
            meguri_engine::notes::AddNote {
                notetype_id: nt,
                fields: vec![front.into(), "back".into(), more.into()],
                tags: Vec::new(),
                deck_id: DeckId(1),
                guid: None,
                update_add_defaults: false,
            },
            OpSource::UserUndoable,
        )
        .unwrap()
        .value
        .id
    };
    let (a, b) = (add("a", "more"), add("b", ""));
    let cards = |note| {
        let mut cards = h.collection.reader(ReaderRole::Query).unwrap().cards_of_note(note).unwrap();
        cards.sort_by_key(|card| card.ord);
        cards.into_iter().map(|card| card.id).collect::<Vec<_>>()
    };
    let (a_cards, b_cards) = (cards(a), cards(b));
    assert_eq!((a_cards.len(), b_cards.len()), (3, 1));
    Example {
        a,
        a_cards,
        b_card: b_cards[0],
        h,
    }
}

fn ids(head: &Head) -> Vec<CardId> {
    head.items.iter().map(|item| item.card_id).collect()
}

fn cards_of(h: &Harness, note: NoteId) -> u64 {
    h.collection.reader(ReaderRole::Query).unwrap().cards_of_note(note).unwrap().len() as u64
}

fn delete(h: &Harness, note: NoteId, session: SessionId) -> (Option<usize>, HeadDiff) {
    let (deleted, diff) = h
        .review
        .delete_note(note, cards_of(h, note), session, CancelToken::new(), ProgressSink::new())
        .unwrap();
    (deleted.map(|result| result.value), diff.unwrap())
}

fn note_exists(h: &Harness, note: NoteId) -> bool {
    h.collection.reader(ReaderRole::Query).unwrap().note(note).unwrap().is_some()
}

#[test]
fn deleting_the_shown_note_takes_every_card_and_undo_puts_the_shown_card_first() {
    let Example { h, a, a_cards, b_card } = example();
    let (id, head) = h.start();
    assert_eq!(ids(&head), [a_cards[0], b_card, a_cards[1]]);
    assert_eq!(head.counts.new, 4);

    let (deleted, first) = delete(&h, a, id);
    assert_eq!(deleted, Some(1));
    assert_eq!(ids(&first.head), [b_card]);
    assert_eq!(first.removed, [a_cards[0], a_cards[1]], "the shown card first");
    assert_eq!(first.head.counts.new, 1);
    assert_eq!(first.head, h.review.head(id, 3).unwrap());
    assert!(!note_exists(&h, a));
    assert!(h.logs().is_empty(), "no answer is recorded");
    match h.collection.peek_undo(UndoScope::Session(id)).unwrap() {
        UndoStatus::Available(step) => {
            assert_eq!((step.session, step.kind, step.name), (Some(id), StepKind::Other, "Delete Note"));
        }
        other => panic!("the session's undo offers the deletion: {other:?}"),
    }

    let restored = h.review.undo(UndoScope::Session(id)).unwrap();
    assert_eq!(ids(&restored), [a_cards[0], b_card, a_cards[1]]);
    assert_eq!(restored.counts.new, 4);
    assert!(note_exists(&h, a));

    let redone = h.review.redo(UndoScope::Session(id)).unwrap();
    assert_eq!(ids(&redone), ids(&first.head));
    assert_eq!(redone.counts, first.head.counts);
    assert!(!note_exists(&h, a));
    assert_eq!(ids(&h.review.undo(UndoScope::Session(id)).unwrap())[0], a_cards[0]);
    h.review.end(id).unwrap();
}

/// The queue alone would put another card first: the undo still shows the
/// card the deletion took from the screen.
#[test]
fn undo_shows_the_deleted_card_again_even_when_the_queue_has_another_first() {
    let Example { h, a, a_cards, b_card } = example();
    let (id, head) = h.start();
    let first = &head.items[0];
    h.review
        .answer(id, first.card_id, Rating::Easy, first.state_token, EpochMillis(h.clock.now_ms()), 0)
        .unwrap();
    let head = h.review.head(id, 3).unwrap();
    assert_eq!(ids(&head), [b_card, a_cards[1], a_cards[2]]);
    // A2 is on screen while B1 leads the queue.
    let head = h.review.refresh_card(id, a_cards[1]).unwrap();
    assert_eq!(ids(&head)[0], a_cards[1]);
    let (_, diff) = delete(&h, a, id);
    assert_eq!(ids(&diff.head), [b_card]);
    assert_eq!(diff.removed[0], a_cards[1]);
    assert_eq!(h.logs().len(), 1, "the earlier answer was written first");

    let restored = h.review.undo(UndoScope::Session(id)).unwrap();
    assert_eq!(ids(&restored), [a_cards[1], b_card, a_cards[2]]);
    h.settle();
    assert_eq!(h.review.head(id, 3).unwrap(), restored, "the observer keeps it first");
    h.review.end(id).unwrap();
}

#[test]
fn the_last_note_ends_the_session_and_undo_brings_it_back() {
    let h = Harness::new(1);
    let (id, head) = h.start();
    let note = head.items[0].note_id;
    let (_, diff) = delete(&h, note, id);
    assert!(diff.head.items.is_empty());
    assert_eq!(diff.head.terminal_state, meguri_engine::session::ReviewTerminalState::Finished);
    assert_eq!(ids(&h.review.undo(UndoScope::Session(id)).unwrap()), ids(&head));
    h.review.end(id).unwrap();
}

#[test]
fn a_note_already_gone_records_no_step_and_another_session_is_refused() {
    let Example { h, a, .. } = example();
    let (id, _) = h.start();
    let refused = h
        .review
        .delete_note(a, 3, SessionId(id.0 + 100), CancelToken::new(), ProgressSink::new());
    assert!(matches!(refused, Err(EngineError::InvalidArgument { .. })), "{refused:?}");
    assert!(note_exists(&h, a));
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let stopped = h.review.delete_note(a, 3, id, cancelled, ProgressSink::new());
    assert!(matches!(stopped, Err(EngineError::Cancelled)), "{stopped:?}");
    assert!(note_exists(&h, a));
    delete(&h, a, id);
    let before = h.collection.peek_undo(UndoScope::Session(id)).unwrap();
    let (deleted, diff) = delete(&h, a, id);
    assert_eq!(deleted, None);
    assert!(diff.removed.is_empty());
    assert_eq!(h.collection.peek_undo(UndoScope::Session(id)).unwrap(), before);
    h.review.end(id).unwrap();
}

/// Neither the deletion nor its redo is a change made elsewhere; another
/// deletion of the restored card is.
#[test]
fn only_a_deletion_made_elsewhere_reports_the_shown_card_removed() {
    let Example { h, a, a_cards, .. } = example();
    let (id, _) = h.start();
    let stream = h.engine.stream().subscribe();
    let removed = || {
        let mut cards = Vec::new();
        while let Some(event) = stream.try_recv() {
            if let meguri_engine::EventKind::Extension(e) = &event.kind
                && let Some(SessionEvent::CurrentCardChanged {
                    card_id,
                    change: CurrentChange::Removed,
                    ..
                }) = e.as_any().downcast_ref()
            {
                cards.push(*card_id);
            }
        }
        cards
    };
    delete(&h, a, id);
    h.settle();
    h.review.undo(UndoScope::Session(id)).unwrap();
    h.settle();
    h.review.redo(UndoScope::Session(id)).unwrap();
    h.settle();
    h.review.undo(UndoScope::Session(id)).unwrap();
    h.settle();
    assert_eq!(removed(), []);
    meguri_engine::notes::delete(&h.collection, vec![a], OpSource::LocalApi).unwrap();
    h.settle();
    assert_eq!(removed(), [a_cards[0]]);
    h.review.end(id).unwrap();
}

/// What the question stated must hold as the deletion commits: the note is
/// the current card's and has that many cards.
#[test]
fn a_deletion_whose_question_no_longer_holds_writes_nothing() {
    let Example { h, a, a_cards, b_card } = example();
    let (id, head) = h.start();
    let b = h.collection.reader(ReaderRole::Query).unwrap().card(b_card).unwrap().unwrap().note_id;
    for (note, cards, table) in [(a, 1, Table::Cards), (a, 2, Table::Cards), (b, 1, Table::Notes)] {
        let refused = h.review.delete_note(note, cards, id, CancelToken::new(), ProgressSink::new());
        assert!(matches!(&refused, Err(EngineError::Stale { table: t, .. }) if *t == table), "{refused:?}");
        assert!(note_exists(&h, note));
    }
    assert_eq!(ids(&h.review.head(id, 3).unwrap()), ids(&head));
    assert!(matches!(h.collection.peek_undo(UndoScope::Session(id)).unwrap(), UndoStatus::Unavailable(_)));
    let (deleted, diff) = delete(&h, a, id);
    assert_eq!(deleted, Some(1));
    assert_eq!(diff.removed[0], a_cards[0]);
    h.review.end(id).unwrap();
}
