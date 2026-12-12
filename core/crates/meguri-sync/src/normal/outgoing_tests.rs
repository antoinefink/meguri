use super::*;
use meguri_storage::Cell;

#[test]
fn failed_chunk_rolls_back_sent_images() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    // The second row can be stored, but cannot be decoded as a review.
    let first = vec![1, 1, -1, 3, 7, 1, 2500, 100, 1]
        .into_iter().map(Cell::Integer).collect();
    let second = vec![2, 1, -1, 999, 7, 1, 2500, 100, 1]
        .into_iter().map(Cell::Integer).collect();
    stage.copy_page(Table::Revlog, &[first, second]).unwrap();
    assert!(Chunks::new().next(&stage, Usn(5)).is_err());
    assert!(stage.page(Namespace::Sent, Table::Revlog, None, false).unwrap().is_empty());
    let mut sent = stage.sent_batch();
    sent.store(Table::Graves, &[Cell::Integer(1), Cell::Integer(0), Cell::Integer(-1)])
        .unwrap();
    sent.commit().unwrap();
}

#[test]
fn graves_batches_and_metadata_pages_keep_exact_sent_images() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    for kind in 0..3 {
        let rows: Vec<_> = (1..=100)
            .map(|id| vec![Cell::Integer(id), Cell::Integer(kind), Cell::Integer(-1)])
            .collect();
        stage.copy_page(Table::Graves, &rows).unwrap();
    }
    let mut graves = GravesCursor::new();
    let (body, count) = graves.next(&stage).unwrap().unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(count, 250);
    assert_eq!(body["chunk"]["cards"].as_array().unwrap().len(), 100);
    assert_eq!(body["chunk"]["notes"].as_array().unwrap().len(), 100);
    assert_eq!(body["chunk"]["decks"].as_array().unwrap().len(), 50);
    assert!(stage.get(Namespace::Sent, Table::Graves, &RowKey::Pair(51, 2)).unwrap().is_none());
    assert_eq!(graves.next(&stage).unwrap().unwrap().1, 50);
    assert!(graves.next(&stage).unwrap().is_none());
    let mut after = None;
    loop {
        let page = stage.page(Namespace::View, Table::Graves, after.as_ref(), true).unwrap();
        assert_eq!(stage.page(Namespace::Sent, Table::Graves, after.as_ref(), false).unwrap(), page);
        if page.is_empty() {
            break;
        }
        after = page.last().map(|row| NormalStage::row_key(Table::Graves, row));
    }
    // Cross the metadata page boundary without needing a collection fixture.
    for id in 0..251 {
        stage
            .store(Namespace::View, Table::Tags, &[
                Cell::text(format!("tag-{id:03}")), Cell::Integer(-1), Cell::Integer(0), Cell::Null,
            ])
            .unwrap();
    }
    assert_eq!(changes(&stage, false, Usn(5)).unwrap().1, 251);
    let mut after = None;
    loop {
        let page = stage.page(Namespace::View, Table::Tags, after.as_ref(), true).unwrap();
        assert_eq!(stage.page(Namespace::Sent, Table::Tags, after.as_ref(), false).unwrap(), page);
        if page.is_empty() {
            break;
        }
        after = page.last().map(|row| NormalStage::row_key(Table::Tags, row));
    }
}
