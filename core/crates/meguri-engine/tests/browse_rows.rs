//! `browser/columns` C3 to C10 through the engine's row records: what the
//! scenarios do not cover (C15's last paragraph): unreadable rows, the
//! reading order of the row errors, a deck count over a missing deck,
//! fonts and right-to-left sort fields, template errors and blank cloze
//! cards in Question and Answer, card data with a non-string `cd`.
mod common;
use meguri_engine::{
    browse::{self, Answer, Cell, Font, Question, Row, RowFailure, RowRequest, RowTime, Tint},
    notes,
    notetypes::{self, Draft, SaveOptions},
};
use meguri_model::{
    changes::OpSource,
    ids::{CardId, DeckId, NoteId, NotetypeId},
};
use meguri_search::SearchMode;
use meguri_search::config::{Column, ColumnKey};
use meguri_storage::{ReadRows, ReaderRole};
use meguri_template::{ErrorKind, av_tags::AvSide, card::BlankKind};

const TIME: RowTime = RowTime {
    now: 1_894_701_600,
    today: 0,
};

struct Fixture {
    h: common::Harness,
    kind: NotetypeId,
}

/// A note type with two templates (the second reads Back) or a cloze one.
fn fixture(cloze: bool, front: &str, back: &str, browser_front: &str) -> Fixture {
    fixture_with(cloze, front, back, browser_front, "")
}

fn fixture_with(cloze: bool, front: &str, back: &str, browser_front: &str, browser_back: &str) -> Fixture {
    let h = common::fresh();
    let template = |name: &str, front: &str, back: &str| notetypes::NewTemplate {
        name: name.into(),
        front: front.into(),
        back: back.into(),
        browser_front: browser_front.into(),
        browser_back: browser_back.into(),
    };
    let templates = if cloze {
        vec![template("Cloze", front, back)]
    } else {
        vec![
            template("Recall", front, back),
            template("Reverse", "{{Back}}", "{{Front}}"),
        ]
    };
    let kind = notetypes::add(
        &h.collection,
        notetypes::NewNotetype {
            name: "Pair".into(),
            kind: if cloze {
                notetypes::NotetypeKind::Cloze
            } else {
                notetypes::NotetypeKind::Standard
            },
            fields: vec!["Front".into(), "Back".into()],
            templates,
            css: None,
        },
    )
    .unwrap()
    .value
    .id;
    Fixture { h, kind }
}

impl Fixture {
    fn note(&self, fields: &[&str], tags: &[&str]) -> (NoteId, Vec<CardId>) {
        let note = notes::add(
            &self.h.collection,
            notes::AddNote {
                notetype_id: self.kind,
                fields: fields.iter().map(|v| (*v).to_owned()).collect(),
                tags: tags.iter().map(|v| (*v).to_owned()).collect(),
                deck_id: DeckId(1),
                guid: None,
                update_add_defaults: false,
            },
            OpSource::UserUndoable,
        )
        .unwrap()
        .value;
        let mut cards: Vec<_> = self
            .h
            .collection
            .reader(ReaderRole::Query)
            .unwrap()
            .cards_of_note(note.id)
            .unwrap()
            .into_iter()
            .map(|card| (card.ord, card.id))
            .collect();
        cards.sort();
        (note.id, cards.into_iter().map(|(_, id)| id).collect())
    }

    fn raw(&self, sql: &str) {
        common::tagging::raw(&self.h.collection, sql, &[]);
    }

    fn rows(&self, mode: SearchMode, ids: &[i64], columns: &[Column]) -> Vec<Result<Row, RowFailure>> {
        let columns: Vec<ColumnKey> = columns.iter().copied().map(ColumnKey::Column).collect();
        browse::rows(
            &self.h.collection,
            &RowRequest {
                mode,
                ids,
                columns: &columns,
                time: TIME,
            },
        )
        .unwrap()
    }

    fn key_cells(&self, mode: SearchMode, id: i64, columns: &[ColumnKey]) -> Vec<Cell> {
        browse::rows(
            &self.h.collection,
            &RowRequest {
                mode,
                ids: &[id],
                columns,
                time: TIME,
            },
        )
        .unwrap()
        .remove(0)
        .unwrap()
        .cells
    }

    fn cells(&self, mode: SearchMode, id: i64, columns: &[Column]) -> Vec<Cell> {
        self.rows(mode, &[id], columns).remove(0).unwrap().cells
    }
}

fn text(value: &str) -> Cell {
    Cell::Text(value.into())
}

#[test]
fn shared_metadata_is_loaded_once_per_request_in_both_modes() {
    use meguri_storage::rusqlite::ffi;
    use std::{
        ffi::{CStr, c_int, c_uint, c_void},
        sync::{Arc, Mutex},
    };

    // Count executed typed reads, including the three parts of a note type,
    // without depending on timing or retaining the page's SQL texts.
    unsafe extern "C" fn trace(
        mask: c_uint,
        context: *mut c_void,
        _statement: *mut c_void,
        sql: *mut c_void,
    ) -> c_int {
        if mask == ffi::SQLITE_TRACE_STMT as c_uint && !sql.is_null() {
            let counts = unsafe { &*(context as *const Mutex<[usize; 4]>) };
            let sql = unsafe { CStr::from_ptr(sql.cast()) }.to_string_lossy().to_ascii_lowercase();
            for (index, table) in ["notetypes", "fields", "templates", "decks"].iter().enumerate() {
                if sql.contains(&format!(" from {table} "))
                    && let Ok(mut counts) = counts.lock()
                {
                    counts[index] += 1;
                }
            }
        }
        0
    }

    let mut f = fixture(false, "{{Front}}", "{{Back}}", "");
    let (note, cards) = f.note(&["a", "b"], &[]);
    f.raw("INSERT INTO decks SELECT 2, 'Cram', mtime_secs, usn, common, kind FROM decks WHERE id = 1");
    f.h.engine.close().unwrap();
    let counts = Arc::new(Mutex::new([0usize; 4]));
    let capture = counts.clone();
    let mut init = meguri_storage::Initializers::new();
    // Each connection's initializer retains the trace context's Arc.
    init.register(move |conn| {
        let result = unsafe {
            ffi::sqlite3_trace_v2(
                conn.handle(),
                ffi::SQLITE_TRACE_STMT as c_uint,
                Some(trace),
                Arc::as_ptr(&capture).cast_mut().cast(),
            )
        };
        assert_eq!(result, ffi::SQLITE_OK);
        Ok(())
    });
    f.h.collection = f
        .h
        .engine
        .open_raw(&f.h.path, common::open_config(&f.h.clock).initializers(init))
        .unwrap();
    f.h.collection.check_rollover().unwrap();

    for filtered in [false, true] {
        if filtered {
            f.raw(&format!("UPDATE cards SET did = 2, odid = 1 WHERE id = {}", cards[0].0));
        }
        for mode in [SearchMode::Cards, SearchMode::Notes] {
            let ids: Vec<_> = (0..400)
                .map(|index| {
                    if mode == SearchMode::Cards {
                        cards[index % 2].0
                    } else {
                        note.0
                    }
                })
                .collect();
            *counts.lock().unwrap() = [0; 4];
            let rows = f.rows(mode, &ids, &[Column::Notetype, Column::Deck]);
            assert_eq!(rows.len(), 400);
            assert!(rows.iter().all(Result::is_ok));
            assert_eq!(
                *counts.lock().unwrap(),
                [1, 1, 1, if filtered { 2 } else { 1 }],
                "{mode:?}, filtered={filtered}"
            );
        }
    }

    // A later call must see metadata edits, including the filtered home.
    f.raw(&format!("UPDATE notetypes SET name = 'Renamed' WHERE id = {}", f.kind.0));
    f.raw("UPDATE decks SET name = 'Home' WHERE id = 1");
    f.raw("UPDATE decks SET name = 'Session' WHERE id = 2");
    assert_eq!(
        f.cells(SearchMode::Cards, cards[0].0, &[Column::Notetype, Column::Deck]),
        vec![text("Renamed"), text("Session (Home)")]
    );
    assert_eq!(f.cells(SearchMode::Notes, note.0, &[Column::Notetype]), vec![text("Renamed")]);

    // Unreadable metadata is retried for each row, and still fails a row
    // even when no cells were requested. The successful filtered deck and
    // note type remain reusable while the unreadable home is retried.
    f.raw("UPDATE decks SET common = X'FF' WHERE id = 1");
    *counts.lock().unwrap() = [0; 4];
    let rows = f.rows(SearchMode::Cards, &[cards[0].0, cards[1].0, -1, cards[0].0], &[]);
    let failure = RowFailure::Unreadable {
        table: "decks",
        column: "common",
        row: "1".into(),
    };
    assert_eq!(
        rows,
        vec![Err(failure.clone()), Err(failure.clone()), Err(RowFailure::Deleted), Err(failure)]
    );
    assert_eq!(*counts.lock().unwrap(), [1, 1, 1, 4]);
    f.h.engine.close().unwrap();
}

#[test]
fn cards_mode_cells_come_in_request_order_with_the_answer_prefix_removed() {
    let f = fixture(false, "{{Front}}", "{{Front}}<br>{{Back}}", "");
    let (_, cards) = f.note(&["<b>Baum</b>", "tree"], &["Marked", "b"]);
    let columns = [
        Column::Tags,
        Column::Answer,
        Column::SortField,
        Column::Question,
        Column::CardType,
        Column::Deck,
        Column::Notetype,
    ];
    let row = f.rows(SearchMode::Cards, &[cards[0].0], &columns).remove(0).unwrap();
    assert_eq!(
        row.cells,
        vec![
            // A note save stores the tags in unicase order (tags T4).
            text("b Marked"),
            Cell::Answer(Answer::Text("tree".into())),
            text("Baum"),
            Cell::Question(Question::Text("Baum".into())),
            text("Recall"),
            text("Default"),
            text("Pair"),
        ]
    );
    assert_eq!(row.tint, Tint::Marked);
    assert!(row.state.marked && !row.state.leech);
    assert_eq!(row.font, Font::default());
    assert!(!row.sort_field_rtl);
    // Notes mode: Cards counts the note's cards, and no row error for a
    // request without Question or Answer.
    let (note, _) = f.note(&["a", "b"], &[]);
    assert_eq!(
        f.cells(SearchMode::Notes, note.0, &[Column::CardType, Column::Deck]),
        vec![Cell::Count(2), text("Default")]
    );
}

#[test]
fn row_errors_follow_the_c3_1_reading_order_and_never_stop_other_rows() {
    let f = fixture(false, "{{Front}}", "{{Back}}", "");
    let (_, a) = f.note(&["a", "1"], &[]);
    let (b_note, b) = f.note(&["b", "2"], &[]);
    let (c_note, c) = f.note(&["c", "3"], &[]);
    let (_, d) = f.note(&["d", "4"], &[]);
    let (_, e) = f.note(&["e", "5"], &[]);
    let (_, g) = f.note(&["g", "6"], &[]);
    f.raw(&format!("UPDATE cards SET did = 999 WHERE id = {}", a[0].0));
    f.raw(&format!("UPDATE cards SET odid = 998, odue = 1 WHERE id = {}", d[0].0));
    f.raw(&format!("UPDATE cards SET ord = 7 WHERE id = {}", e[0].0));
    f.raw(&format!("UPDATE notes SET mid = 4242 WHERE id = {}", c_note.0));
    // An undecodable card, and a note that does not decode on a card whose
    // deck is missing: the note is read before the deck.
    f.raw(&format!("UPDATE cards SET ivl = -1 WHERE id = {}", g[0].0));
    f.raw(&format!("UPDATE notes SET tags = X'00' WHERE id = {}", b_note.0));
    f.raw(&format!("UPDATE cards SET did = 999 WHERE id = {}", b[0].0));
    // Warm both caches before the failures, then reuse them after the
    // failures. A hit must not bypass any row's own validation.
    let ids = [a[1].0, a[0].0, -1, b[0].0, c[0].0, d[0].0, e[0].0, g[0].0, a[1].0];
    let rows = f.rows(SearchMode::Cards, &ids, &[Column::Deck, Column::Question]);
    assert!(rows[0].is_ok());
    let failures: Vec<_> = rows[1..].iter().map(|row| row.as_ref().err().cloned()).collect();
    assert_eq!(failures[0], Some(RowFailure::Damaged));
    assert_eq!(failures[1], Some(RowFailure::Deleted));
    assert!(
        matches!(&failures[2], Some(RowFailure::Unreadable { table: "notes", column: "tags", .. })),
        "{:?}",
        failures[2]
    );
    assert_eq!(failures[3], Some(RowFailure::Damaged));
    assert_eq!(failures[4], Some(RowFailure::Damaged));
    assert_eq!(failures[5], Some(RowFailure::Damaged));
    assert!(
        matches!(&failures[6], Some(RowFailure::Unreadable { table: "cards", column: "ivl", row }) if *row == g[0].0.to_string()),
        "{:?}",
        failures[6]
    );
    assert_eq!(failures[7], None);
}

#[test]
fn notes_mode_reads_every_card_and_counts_decks_that_do_not_exist() {
    let f = fixture(false, "{{Front}}", "{{Back}}", "");
    let (spread, spread_cards) = f.note(&["a", "1"], &[]);
    // Only the second card's deck is missing: the deck count is 2 and the
    // row is no error (only the first card's records count, C3.1).
    f.raw(&format!("UPDATE cards SET did = 999 WHERE id = {}", spread_cards[1].0));
    assert_eq!(
        f.cells(SearchMode::Notes, spread.0, &[Column::Deck]),
        vec![Cell::DeckCount(2)]
    );
    let (bare, _) = f.note(&["b", "2"], &[]);
    f.raw(&format!("DELETE FROM cards WHERE nid = {}", bare.0));
    let (broken, broken_cards) = f.note(&["c", "3"], &[]);
    f.raw(&format!("UPDATE cards SET reps = -4 WHERE id = {}", broken_cards[1].0));
    let rows = f.rows(SearchMode::Notes, &[bare.0, 12, broken.0], &[Column::Reviews]);
    assert_eq!(rows[0], Err(RowFailure::Damaged));
    assert_eq!(rows[1], Err(RowFailure::Deleted));
    assert!(matches!(
        &rows[2],
        Err(RowFailure::Unreadable { table: "cards", column: "reps", .. })
    ));
}

#[test]
fn first_card_values_in_notes_mode_come_from_the_lowest_card_id() {
    let f = fixture(false, "{{Front}}", "{{Back}}", "");
    let (note, cards) = f.note(&["a", "b"], &[]);
    // Swap the ids so the Reverse card (ordinal 1) is the first card.
    for (from, to) in [(cards[0].0, -1), (cards[1].0, cards[0].0), (-1, cards[1].0)] {
        f.raw(&format!("UPDATE cards SET id = {to} WHERE id = {from}"));
    }
    f.raw(&format!(
        "UPDATE cards SET type = 2, queue = 2, due = 3, ivl = 5, factor = 2500, reps = 7, data = '{{\"pos\":4}}' WHERE nid = {} AND ord = 1",
        note.0
    ));
    assert_eq!(
        f.cells(
            SearchMode::Notes,
            note.0,
            &[Column::Question, Column::Position, Column::Reviews, Column::Due]
        ),
        vec![
            Cell::Question(Question::Text("b".into())),
            Cell::Position(4),
            Cell::Count(7),
            Cell::Instant {
                secs: TIME.now + 3 * 86_400,
                wrapped: false
            },
        ]
    );
}

#[test]
fn fonts_and_a_right_to_left_sort_field_come_from_the_note_type_c6() {
    let f = fixture(false, "{{Front}}", "{{Back}}", "");
    let (note, cards) = f.note(&["שלום", "b"], &[]);
    let stored = f
        .h
        .collection
        .reader(ReaderRole::Query)
        .unwrap()
        .notetype(f.kind)
        .unwrap()
        .unwrap();
    let mut draft = Draft::of(stored);
    draft.notetype.templates[0].config.browser_font_name = "Hiragino".into();
    draft.notetype.templates[1].config.browser_font_size = 18;
    draft.notetype.fields[0].config.rtl = true;
    notetypes::save(&f.h.collection, draft, SaveOptions::default()).unwrap();
    let rows = f.rows(SearchMode::Cards, &[cards[0].0, cards[1].0], &[Column::SortField]);
    let (first, second) = (rows[0].as_ref().unwrap(), rows[1].as_ref().unwrap());
    assert_eq!(
        first.font,
        Font {
            name: Some("Hiragino".into()),
            size: None
        }
    );
    assert_eq!(second.font, Font { name: None, size: Some(18) });
    assert!(first.sort_field_rtl && second.sort_field_rtl);
    let note_row = f.rows(SearchMode::Notes, &[note.0], &[Column::SortField]).remove(0).unwrap();
    assert_eq!(note_row.font, first.font);
    let mut draft = Draft::of(
        f.h.collection
            .reader(ReaderRole::Query)
            .unwrap()
            .notetype(f.kind)
            .unwrap()
            .unwrap(),
    );
    draft.notetype.fields[0].config.rtl = false;
    notetypes::save(&f.h.collection, draft, SaveOptions::default()).unwrap();
    assert!(!f.rows(SearchMode::Cards, &[cards[0].0], &[Column::SortField])[0]
        .as_ref()
        .unwrap()
        .sort_field_rtl);
}

#[test]
fn template_errors_and_blank_cloze_cards_are_typed_in_both_cells_c10() {
    let f = fixture(false, "{{Front}}", "{{Back}}", "{{Absent}}");
    let (_, cards) = f.note(&["a", "b"], &[]);
    assert_eq!(
        f.cells(SearchMode::Cards, cards[0].0, &[Column::Question, Column::Answer]),
        vec![
            Cell::Question(Question::TemplateError {
                kind: ErrorKind::UnknownField,
                side: AvSide::Question
            }),
            Cell::Answer(Answer::TemplateError {
                kind: ErrorKind::UnknownField,
                side: AvSide::Question
            }),
        ]
    );
    let f = fixture(true, "{{cloze:Front}}", "{{cloze:Front}}", "");
    let (_, cards) = f.note(&["{{c1::犬}} と 猫", ""], &[]);
    assert_eq!(
        f.cells(SearchMode::Cards, cards[0].0, &[Column::Question, Column::Answer, Column::CardType]),
        vec![
            Cell::Question(Question::Text("[...] と 猫".into())),
            Cell::Answer(Answer::Text("犬 と 猫".into())),
            text("Cloze 1"),
        ]
    );
    f.raw("UPDATE cards SET ord = 8");
    assert_eq!(
        f.cells(SearchMode::Cards, cards[0].0, &[Column::Question, Column::Answer, Column::CardType]),
        vec![
            Cell::Question(Question::MissingCloze {
                kind: BlankKind::MissingCloze,
                text: String::new()
            }),
            Cell::Answer(Answer::MissingCloze {
                kind: BlankKind::MissingCloze
            }),
            text("Cloze 9"),
        ]
    );
}

#[test]
fn each_card_data_column_reads_the_first_cards_data_in_both_modes() {
    use meguri_engine::browse::Percent;

    let f = fixture(false, "{{Front}}", "{{Back}}", "");
    let (note, cards) = f.note(&["a", "b"], &[]);
    f.raw(&format!(
        "UPDATE cards SET data = '{{\"pos\":5,\"s\":10,\"d\":1,\"lrt\":{}}}' WHERE id = {}",
        TIME.now, cards[0].0
    ));
    let columns = [
        (Column::Position, Cell::Position(5)),
        (Column::Stability, Cell::TimeSpan(864_000.0)),
        (Column::Difficulty, Cell::Percent(Percent::Real(0.0))),
        (Column::Retrievability, Cell::Percent(Percent::Real(100.0))),
    ];
    for (mode, id) in [(SearchMode::Cards, cards[0].0), (SearchMode::Notes, note.0)] {
        for (column, expected) in &columns {
            assert_eq!(f.cells(mode, id, &[*column]), vec![expected.clone()], "{mode:?} {column:?}");
        }
    }
}

#[test]
fn card_data_with_a_non_string_cd_reads_as_no_keys_in_the_cells_c1() {
    let f = fixture(false, "{{Front}}", "{{Back}}", "");
    let (_, cards) = f.note(&["a", "b"], &[]);
    f.raw(&format!(
        "UPDATE cards SET due = 9, data = '{{\"pos\":5,\"s\":10,\"d\":5,\"cd\":5}}' WHERE id = {}",
        cards[0].0
    ));
    assert_eq!(
        f.cells(
            SearchMode::Cards,
            cards[0].0,
            &[Column::Position, Column::Stability, Column::Difficulty, Column::Retrievability]
        ),
        vec![Cell::Position(9), Cell::Empty, Cell::Empty, Cell::Empty]
    );
}

#[test]
fn a_row_request_writes_nothing() {
    let f = fixture(false, "{{Front}}", "{{Back}}", "");
    let (note, cards) = f.note(&["a", "b"], &[]);
    let stamps = |f: &Fixture| {
        (
            common::col_mod(&f.h.collection),
            common::query_int(&f.h.collection, "SELECT sum(mod) + sum(usn) FROM cards"),
            common::query_int(&f.h.collection, "SELECT sum(mod) + sum(usn) FROM notes"),
        )
    };
    let before = stamps(&f);
    f.rows(SearchMode::Cards, &[cards[0].0], &Column::ALL);
    f.rows(SearchMode::Notes, &[note.0], &Column::ALL);
    assert_eq!(stamps(&f), before);
}

#[test]
fn a_browser_answer_format_is_used_for_the_answer_cell_c10() {
    // The browser question repeats in the browser answer, so its beginning
    // goes; the review answer format is not used.
    let f = fixture_with(false, "{{Front}}", "{{Back}} review", "Q:{{Front}}", "Q:{{Front}} [sound:a.mp3]{{Back}}");
    let (_, cards) = f.note(&["Baum", "tree"], &[]);
    assert_eq!(
        f.cells(SearchMode::Cards, cards[0].0, &[Column::Question, Column::Answer]),
        vec![
            Cell::Question(Question::Text("Q:Baum".into())),
            Cell::Answer(Answer::Text("🔉a.mp3🔉tree".into())),
        ]
    );
}

/// `browser/workspace` V3: a field column's cells by exact field name, in
/// request order among the other cells; each card of a note repeats them.
#[test]
fn field_columns_show_the_value_a_dash_nothing_or_the_media() {
    let f = fixture(false, "{{Front}}", "{{Back}}", "");
    let field = |name: &str| ColumnKey::Field(name.to_owned());
    let columns = [
        field("Back"),
        ColumnKey::Column(Column::SortField),
        field("Missing"),
        field("back"),
        field("Front"),
    ];
    let (word, word_cards) = f.note(&["x", "<i>tree</i>  <br>top"], &[]);
    let expected = vec![
        text("tree   top"),
        text("x"),
        Cell::NoField,
        Cell::NoField,
        text("x"),
    ];
    for card in &word_cards {
        assert_eq!(f.key_cells(SearchMode::Cards, card.0, &columns), expected, "{card:?}");
    }
    assert_eq!(f.key_cells(SearchMode::Notes, word.0, &columns), expected);

    let (sound, _) = f.note(&["s", "say [sound:a&amp;b.mp3] then [sound:c.mp3]"], &[]);
    let (image, _) = f.note(&["i", r#"<img src="cat.png"><img src="dog.png">"#], &[]);
    let (both, _) = f.note(&["b", r#"[sound:z.ogg] <img src='y.jpg'>"#], &[]);
    let (empty, _) = f.note(&["e", "<br> "], &[]);
    let back = [field("Back")];
    let media = |sound: Option<&str>, image: Option<&str>| Cell::Media {
        sound: sound.map(str::to_owned),
        image: image.map(str::to_owned),
    };
    assert_eq!(f.key_cells(SearchMode::Notes, sound.0, &back), [media(Some("a&b.mp3"), None)]);
    assert_eq!(f.key_cells(SearchMode::Notes, image.0, &back), [media(None, Some("cat.png"))]);
    assert_eq!(f.key_cells(SearchMode::Notes, both.0, &back), [media(Some("z.ogg"), Some("y.jpg"))]);
    assert_eq!(f.key_cells(SearchMode::Notes, empty.0, &back), [Cell::Empty]);
}
