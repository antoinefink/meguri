//! Deterministic scratch-copy measurements, with counts but no timing thresholds.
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
        .map(|i| card(i64::try_from(i).unwrap()))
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

fn card(id: i64) -> RowImage {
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
}

#[test]
fn synthetic_revlog_copy_page_and_batch() {
    const CARDS: i64 = 20_000;
    const REVIEWS: i64 = 100_000;
    let page_dir = tempfile::tempdir().unwrap();
    let batch_dir = tempfile::tempdir().unwrap();
    let page_stage = NormalStage::create(&page_dir.path().join("collection.anki2")).unwrap();
    let batch_stage = NormalStage::create(&batch_dir.path().join("collection.anki2")).unwrap();
    let cards: Vec<_> = (1..=CARDS).map(card).collect();
    // 7919 is coprime to 20,000, so each pass visits every cid out of order.
    let revlog: Vec<RowImage> = (1..=REVIEWS).map(|id| vec![
        Cell::Integer(id),
        Cell::Integer((id * 7919) % CARDS + 1),
        Cell::Integer(-1),
        Cell::Integer(3),
        Cell::Integer(7),
        Cell::Integer(3),
        Cell::Integer(2500),
        Cell::Integer(1000),
        Cell::Integer(1),
    ]).collect();
    let tables = [(Table::Cards, &cards), (Table::Revlog, &revlog)];
    let started = Stopwatch::start();
    for (table, images) in tables {
        for page in images.chunks(PAGE) {
            page_stage.copy_page(table, page).unwrap();
        }
    }
    let page_elapsed = started.elapsed();
    let started = Stopwatch::start();
    let mut copy = batch_stage.copy_batch().unwrap();
    for (table, images) in tables {
        for page in images.chunks(PAGE) {
            copy.copy_page(table, page).unwrap();
        }
    }
    copy.commit().unwrap();
    let batch_elapsed = started.elapsed();
    for (table, images) in tables {
        let count = u32::try_from(images.len()).unwrap();
        assert_eq!(page_stage.count(table).unwrap(), count);
        assert_eq!(batch_stage.count(table).unwrap(), count);
    }
    eprintln!("normal stage copy_page: {CARDS} cards, {REVIEWS} revlog rows: {page_elapsed:?}");
    eprintln!("normal stage copy_batch: {CARDS} cards, {REVIEWS} revlog rows: {batch_elapsed:?}");
}

#[test]
fn synthetic_sent_reviews_unsent_check() {
    const REVIEWS: i64 = 20_000;
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    let mut rows: Vec<RowImage> = (1..=REVIEWS)
        .map(|id| [id, 1, -1, 3, 7, 3, 2500, 1000, 1].into_iter().map(Cell::Integer).collect())
        .collect();
    let mut copy = stage.copy_batch().unwrap();
    for page in rows.chunks(PAGE) {
        copy.copy_page(Table::Revlog, page).unwrap();
    }
    copy.commit().unwrap();
    let last = rows.pop().unwrap();
    let mut sent = stage.sent_batch();
    for row in &rows {
        sent.store(Table::Revlog, row).unwrap();
    }
    sent.commit().unwrap();
    assert!(stage.pending_unsent().unwrap(), "the last review was not sent");
    let mut sent = stage.sent_batch();
    sent.store(Table::Revlog, &last).unwrap();
    sent.commit().unwrap();
    let started = Stopwatch::start();
    assert!(!stage.pending_unsent().unwrap());
    eprintln!("normal stage unsent check: {REVIEWS} sent reviews: {:?}", started.elapsed());
}
