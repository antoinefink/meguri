//! The Deck Preview (`specs/package/deck-preview.md` D1 to D5): an
//! inspected package read into memory, searched, rendered with its own
//! media, and still importable afterwards.
use std::sync::Arc;

use meguri_engine::CancelToken;
use meguri_engine::rendering::Platform;
use meguri_package::apkg::{DeckPreview, PreviewQuery};
use meguri_testkit::normal_support::Fixture;

use crate::apkg_import::{ALL_OFF, add_note, apply, dump, export, inspect, with_media};

fn open(target: &Fixture, package: &std::path::Path) -> DeckPreview {
    let session = Arc::new(inspect(target, package).unwrap());
    DeckPreview::open(session, Some(&target.collection), &CancelToken::new()).unwrap()
}

#[test]
fn preview_reads_the_package_and_marks_the_notes_the_collection_holds() {
    let source = Fixture::new(3);
    source.clock.step_ms(5000);
    add_note(&source, source.notetype, &["El Gato", "the cat"]);
    add_note(&source, source.notetype, &["vorlo", "the brimp"]);
    let package = export(&source, "deck.apkg");
    // The target holds the fixture's first three notes (same GUIDs).
    let target = Fixture::new(3);
    let before = dump(&target);
    let preview = open(&target, &package);
    let overview = preview.overview();
    assert_eq!(overview.notes_in_collection, 3);
    assert_eq!(overview.notetypes.len(), 1);
    assert_eq!(overview.notetypes[0].notes, 5);
    assert!(!overview.decks.is_empty());
    assert_eq!(overview.decks[0].cards, 5);
    assert_eq!(overview.sample_rows.len(), 5);

    let all = preview.search(&PreviewQuery::default());
    assert_eq!(all.len(), 5);
    let mut keys: Vec<String> = all.iter().map(|row| row.sort_field.to_lowercase()).collect();
    let sorted = {
        let mut copy = keys.clone();
        copy.sort();
        copy
    };
    assert_eq!(keys, sorted, "rows come in sort-field order");
    keys.clear();

    // Case and accents are ignored; every word must match.
    let cat = preview.search(&PreviewQuery { text: "GATO cát".into(), ..PreviewQuery::default() });
    assert_eq!(cat.len(), 1);
    assert_eq!(cat[0].sort_field, "El Gato");
    assert!(!cat[0].in_collection);
    assert!(preview.search(&PreviewQuery { text: "gato dog".into(), ..PreviewQuery::default() }).is_empty());

    let fresh = preview.search(&PreviewQuery { not_in_collection: true, ..PreviewQuery::default() });
    assert_eq!(fresh.len(), 2);
    let notes = preview.search(&PreviewQuery { notes: true, ..PreviewQuery::default() });
    assert_eq!(notes.len(), 5);
    assert_eq!(notes[0].note_cards, 1);
    assert_eq!(overview.decks[notes[0].deck as usize].cards, 5);
    assert_eq!(overview.notetypes[notes[0].notetype as usize].notes, 5);

    let detail = preview.note_detail(cat[0].card_id).unwrap();
    assert_eq!(detail.fields[0].1, "El Gato");
    assert_eq!(detail.labels[2], cat[0].card);
    assert_eq!(detail.cards, vec![cat[0].card_id]);
    assert!(preview.note_detail(-5).is_none());
    assert_eq!(dump(&target), before, "the preview writes nothing to the collection");
}

#[test]
fn inspector_fields_separate_blocks_without_changing_search_sort_or_rendering() {
    let source = Fixture::new(0);
    let back = "<div style=\"color: blue\">Answer.</div><p>Still styled.</p>";
    let cases = [
        ("<p>First.</p><p>Second.</p>", "First. Second."),
        ("<ul><li>Red.</li><li>Blue.</li></ul>", "Red. Blue."),
        ("Before.<div style=\"color: red\">Inside.</div>After.", "Before. Inside. After."),
        ("<div>One.</div><div class=\"next\">Two.</div>", "One. Two."),
        ("<h2>Heading.</h2><blockquote>Quote.</blockquote>", "Heading. Quote."),
        ("<table><tr><td>A</td><td>B</td></tr><tr><td>C</td></tr></table>", "A B C"),
        ("One.<br class=\"break\">Two.<BR data-x=\"yes\" />Three.", "One. Two. Three."),
        ("<p style=\"color: red\">Left.</p><p style=\"color: blue\">Right.</p>", "Left. Right."),
        ("<p>First.</p>\n<p>Second.</p>", "First. Second."),
        ("ka<span>ta</span><b>na</b>", "katana"),
        ("<b>Left.</b>  <i>Right.</i>", "Left.  Right."),
        ("one  \t two\n\nthree", "one  \t two  three"),
        ("<p>Left.  </p><p>Right.</p>", "Left.  Right."),
        ("<p>Left.</p><p>  Right.</p>", "Left.  Right."),
        ("Left. <br class=\"break\">Right.", "Left. Right."),
        ("Left.<br class=\"break\"> Right.", "Left. Right."),
        ("A<!-- <div -->B", "AB"),
        ("A<script>if (x <p && y) {}</script>B", "AB"),
        ("A<style>/* <p */</style>B", "AB"),
        ("A<!-- <p>hidden</p> -->B", "AB"),
        ("A<script>let html = '<p>hidden</p>';</script>B", "AB"),
        ("<div title=\"a > b\">Hello</div>", "Hello"),
        ("&lt;p&gt;First.&lt;/p&gt;&lt;p&gt;Second.&lt;/p&gt;", "<p>First.</p><p>Second.</p>"),
        ("&lt;b&gt; &amp;amp;", "<b> &amp;"),
        ("[sound:a&amp;b.mp3]", "a&b.mp3"),
        ("<img src=\"pic&amp;one.png\">", "pic&one.png"),
        ("<img src=\"pic<p class=x>.png\">", "pic.png"),
        ("<img alt=\"<p>hidden</p>\" src=\"pic.png\">", "pic.png"),
    ];
    let mut ids = Vec::new();
    for (html, _) in &cases {
        source.clock.step_ms(1000);
        ids.push(add_note(&source, source.notetype, &[html, back]));
    }
    let package = export(&source, "inspector.apkg");
    let target = Fixture::new(0);
    let before = dump(&target);
    let preview = open(&target, &package);
    let rows = preview.search(&PreviewQuery::default());
    assert_eq!(rows.len(), cases.len());
    for ((html, expected), id) in cases.iter().zip(&ids) {
        let row = rows.iter().find(|row| row.note_id == id.0).unwrap();
        let sort_text = meguri_text::checksum::sort_text(html);
        let expected_sort = meguri_text::html::text_line(&sort_text);
        assert_eq!(row.sort_field, expected_sort, "sort field: {html}");
        let detail = preview.note_detail(row.card_id).unwrap();
        assert_eq!(detail.fields[0].1, *expected, "inspector field: {html}");
        assert_eq!(detail.fields[1].1, "Answer. Still styled.");
    }
    let matched = preview.search(&PreviewQuery { text: "First.Second".into(), ..PreviewQuery::default() });
    assert_eq!(matched.len(), 1, "search retains H6's paragraph joining");
    assert_eq!(matched[0].note_id, ids[0].0);
    let styled = rows.iter().find(|row| row.note_id == ids[2].0).unwrap();
    let card = preview.render(styled.card_id, Platform::Mac, &CancelToken::new()).unwrap();
    assert!(card.question.unwrap().contains(cases[2].0), "the card keeps the original field HTML");
    assert!(card.answer.unwrap().contains(back), "the answer keeps the original field HTML");
    assert_eq!(dump(&target), before, "inspecting fields writes nothing");
}

#[test]
fn a_rendered_card_decodes_only_the_media_it_names() {
    let source = Fixture::new(0);
    source.clock.step_ms(1000);
    add_note(&source, source.notetype, &["<img src=\"a.png\">", "back"]);
    let package = with_media(
        &export(&source, "deck.apkg"),
        "media.apkg",
        &[("a.png", b"pixels"), ("b.png", b"other"), ("_font.woff2", b"font"), ("my pic.png", b"spaced"),
          ("preview-partial", b"not a folder")],
    );
    let target = Fixture::new(0);
    let preview = open(&target, &package);
    assert_eq!(preview.overview().media_names, vec!["a.png".to_owned(), "b.png".to_owned(), "_font.woff2".to_owned(),
        "my pic.png".to_owned(), "preview-partial".to_owned()]);
    let row = &preview.search(&PreviewQuery::default())[0];
    let card = preview.render(row.card_id, Platform::Mac, &CancelToken::new()).unwrap();
    assert!(card.question.unwrap().contains("a.png"));
    let folder = preview.media_directory();
    assert_eq!(std::fs::read(folder.join("a.png")).unwrap(), b"pixels");
    assert!(!folder.join("b.png").exists(), "media no card shows stays in the package");
    assert_eq!(std::fs::read(folder.join("_font.woff2")).unwrap(), b"font", "deck-wide files come with the first card");
    // A second render reuses the decoded file.
    preview.render(row.card_id, Platform::Mac, &CancelToken::new()).unwrap();
    // A percent-encoded reference names the decoded file; a media name never collides with the partial folder.
    preview.write_media(&["my%20pic.png".to_owned(), "preview-partial".to_owned()], &CancelToken::new()).unwrap();
    assert_eq!(std::fs::read(folder.join("my pic.png")).unwrap(), b"spaced");
    assert_eq!(std::fs::read(folder.join("preview-partial")).unwrap(), b"not a folder");
}

#[test]
fn the_previewed_session_still_imports_and_the_preview_keeps_answering() {
    let source = Fixture::new(2);
    source.clock.step_ms(5000);
    add_note(&source, source.notetype, &["neu", "new"]);
    let package = export(&source, "deck.apkg");
    let target = Fixture::new(0);
    let session = Arc::new(inspect(&target, &package).unwrap());
    let preview = DeckPreview::open(session.clone(), Some(&target.collection), &CancelToken::new()).unwrap();
    let result = apply(&target, &session, ALL_OFF).unwrap();
    assert_eq!(result.counts.notes_added, 3);
    assert_eq!(preview.search(&PreviewQuery::default()).len(), 3, "the preview reads from memory");
    let row = &preview.search(&PreviewQuery::default())[0];
    assert!(preview.render(row.card_id, Platform::Mac, &CancelToken::new()).is_ok());
}
