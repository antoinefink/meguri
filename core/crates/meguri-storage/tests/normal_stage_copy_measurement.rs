//! Standalone synthetic input for comparing copy_page with its parent version.
//! Register this module in tests/main.rs on either version; no new API is used.
use meguri_storage::normal_stage::{Namespace, NormalStage, PAGE};
use meguri_storage::{Cell, RowImage, Table};
use meguri_testkit::wallclock::Stopwatch;

#[test]
fn synthetic_multi_page_cards_copy() {
    const PAGES: usize = 40;
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    // Construct deterministic images before measuring; no collection fixture,
    // random input, schema setup or row readback contributes to the elapsed time.
    let images: Vec<RowImage> = (1..=PAGES * PAGE)
        .map(|i| {
            let id = i64::try_from(i).unwrap();
            vec![
                Cell::Integer(id),
                Cell::Integer(id),
                Cell::Integer(1),
                Cell::Integer(0),
                Cell::Integer(42),
                Cell::Integer(-1),
                Cell::Integer(2),
                Cell::Integer(2),
                Cell::Integer(id),
                Cell::Integer(7),
                Cell::Integer(2500),
                Cell::Integer(10),
                Cell::Integer(1),
                Cell::Integer(0),
                Cell::Integer(0),
                Cell::Integer(0),
                Cell::Integer(0),
                Cell::text(format!("{{\"synthetic\":{id}}}")),
            ]
        })
        .collect();
    let started = Stopwatch::start();
    for page in images.chunks(PAGE) {
        stage.copy_page(Table::Cards, page).unwrap();
    }
    let elapsed = started.elapsed();
    assert_eq!(stage.count(Table::Cards).unwrap(), u32::try_from(images.len()).unwrap());
    let mut after = None;
    for expected in images.chunks(PAGE) {
        let actual = stage.page(Namespace::View, Table::Cards, after.as_ref(), false).unwrap();
        assert_eq!(actual, expected);
        after = actual.last().map(|row| NormalStage::row_key(Table::Cards, row));
    }
    assert!(stage.page(Namespace::View, Table::Cards, after.as_ref(), false).unwrap().is_empty());
    eprintln!("normal stage copy: {} cards in {PAGES} pages: {elapsed:?}", images.len());
}
