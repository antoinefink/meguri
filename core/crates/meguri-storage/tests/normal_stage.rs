//! Scratch snapshot page atomicity and single-row save compatibility (H4, H12).
use meguri_model::clock::{FixedClock, UtcOffset};
use meguri_storage::normal_stage::{Namespace, NormalStage, PAGE};
use meguri_storage::{Cell, RowImage, RowKey, StorageError, Table};

fn config(key: &str, value: u8) -> RowImage {
    vec![Cell::text(key), Cell::Integer(-1), Cell::Integer(42), Cell::Blob(vec![0, value, 255])]
}

fn view(stage: &NormalStage) -> Vec<RowImage> {
    stage.page(Namespace::View, Table::Config, None, false).unwrap()
}

#[test]
fn copies_a_whole_page_without_changing_images() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    let images: Vec<_> = (0..PAGE).map(|i| config(&format!("key-{i:03}"), 7)).collect();
    stage.copy_page(Table::Config, &images).unwrap();
    assert_eq!(view(&stage), images);
    assert_eq!(stage.count(Table::Config).unwrap(), u32::try_from(PAGE).unwrap());
    assert!(stage.page(Namespace::Incoming, Table::Config, None, false).unwrap().is_empty());
    assert!(stage.page(Namespace::Sent, Table::Config, None, false).unwrap().is_empty());
}

#[test]
fn duplicate_keys_replace_prior_contents_and_last_occurrence_wins() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    stage.copy_page(Table::Config, &[config("same", 1)]).unwrap();
    let last = config("same", 3);
    stage
        .copy_page(Table::Config, &[config("same", 2), last.clone()])
        .unwrap();
    assert_eq!(view(&stage), [last]);

    // Composite keys and collation-sensitive keys retain REPLACE semantics too.
    let grave = vec![Cell::Integer(9), Cell::Integer(1), Cell::Integer(5)];
    stage
        .copy_page(
            Table::Graves,
            &[vec![Cell::Integer(9), Cell::Integer(1), Cell::Integer(-1)], grave.clone()],
        )
        .unwrap();
    assert_eq!(
        stage.get(Namespace::View, Table::Graves, &RowKey::Pair(9, 1)).unwrap(),
        Some(grave)
    );
    let tag = vec![Cell::text("WORD"), Cell::Integer(3), Cell::Integer(0), Cell::Null];
    stage
        .copy_page(
            Table::Tags,
            &[vec![Cell::text("word"), Cell::Integer(-1), Cell::Integer(0), Cell::Null], tag.clone()],
        )
        .unwrap();
    assert_eq!(stage.page(Namespace::View, Table::Tags, None, false).unwrap(), [tag]);
}

#[test]
fn malformed_rows_roll_back_inserts_and_replacements_and_allow_reuse() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    let original = vec![config("existing", 1), config("untouched", 2)];
    stage.copy_page(Table::Config, &original).unwrap();
    for extra_column in [false, true] {
        let mut malformed = config("malformed", 3);
        if extra_column {
            malformed.push(Cell::Null);
        } else {
            malformed.pop();
        }
        for later in [false, true] {
            let mut page = if later {
                vec![config("existing", 4), config("inserted", 5)]
            } else {
                Vec::new()
            };
            page.push(malformed.clone());
            assert_eq!(
                stage.copy_page(Table::Config, &page),
                Err(StorageError::Mode { detail: "stage row width".into() })
            );
            assert_eq!(view(&stage), original);
            stage.copy_page(Table::Config, &original).unwrap();
        }
    }

    let mut invalid = config("invalid", 6);
    invalid[3] = Cell::Null; // Correct width, but violates config.val NOT NULL.
    let expected = stage.store(Namespace::View, Table::Config, &invalid).unwrap_err();
    assert!(matches!(&expected, StorageError::Sqlite { extended_code: 1299, .. }));
    // Preserve received-order errors: do not prevalidate later row widths
    // before executing an earlier row that fails its SQL constraint.
    assert_eq!(
        stage.copy_page(Table::Config, &[invalid.clone(), Vec::new()]),
        Err(expected.clone())
    );
    assert_eq!(
        stage.copy_page(Table::Config, &[config("existing", 7), config("inserted", 8), invalid]),
        Err(expected)
    );
    assert_eq!(view(&stage), original);
    let replacement = config("existing", 9);
    stage.copy_page(Table::Config, std::slice::from_ref(&replacement)).unwrap();
    assert_eq!(
        stage.get(Namespace::View, Table::Config, &RowKey::text("existing")).unwrap(),
        Some(replacement)
    );
}

#[test]
fn oversized_pages_are_rejected_before_width_checks_and_remain_reusable() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    let original = config("existing", 1);
    stage.copy_page(Table::Config, std::slice::from_ref(&original)).unwrap();
    assert_eq!(
        stage.copy_page(Table::Config, &vec![Vec::new(); PAGE + 1]),
        Err(StorageError::Mode { detail: "snapshot page size".into() })
    );
    assert_eq!(view(&stage), [original]);
    stage.copy_page(Table::Config, &[config("next", 2)]).unwrap();
    assert_eq!(stage.count(Table::Config).unwrap(), 2);
}

#[test]
fn empty_pages_keep_transaction_behavior_and_single_saves_keep_namespaces() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    stage.copy_page(Table::Config, &[]).unwrap();
    assert!(view(&stage).is_empty());
    let clock = FixedClock::new(42_000, UtcOffset::UTC);
    stage
        .write::<_, StorageError>(&clock, |_| {
            // Even an empty page must attempt BEGIN, rather than silently succeed
            // inside an existing transaction. Failure must not roll that scope back.
            assert!(matches!(
                stage.copy_page(Table::Config, &[]),
                Err(StorageError::Sqlite { .. })
            ));
            assert_eq!(
                stage.copy_page(Table::Config, &vec![Vec::new(); PAGE + 1]),
                Err(StorageError::Mode { detail: "snapshot page size".into() })
            );
            stage.store(Namespace::View, Table::Config, &config("committed", 1))?;
            Ok(())
        })
        .unwrap();
    assert_eq!(view(&stage), [config("committed", 1)]);
    stage.copy_page(Table::Config, &[]).unwrap();
    for ns in [Namespace::View, Namespace::Incoming, Namespace::Sent] {
        assert_eq!(
            stage.store(ns, Table::Config, &[]),
            Err(StorageError::Mode { detail: "stage row width".into() })
        );
        stage.store(ns, Table::Config, &config("same", 2)).unwrap();
        let last = config("same", 3);
        stage.store(ns, Table::Config, &last).unwrap();
        assert_eq!(stage.get(ns, Table::Config, &RowKey::text("same")).unwrap(), Some(last));
    }
}

#[test]
fn sent_batch_rolls_back_partial_writes_and_allows_reuse() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    let original = config("existing", 1);
    stage.store(Namespace::Sent, Table::Config, &original).unwrap();
    let grave = vec![Cell::Integer(9), Cell::Integer(1), Cell::Integer(-1)];
    // Both width and SQLite failures happen after a replacement and an insert.
    for malformed in [Vec::new(), vec![Cell::Null, Cell::Integer(1), Cell::Integer(-1)]] {
        let result = (|| {
            let mut sent = stage.sent_batch();
            sent.store(Table::Config, &config("existing", 2))?;
            sent.store(Table::Graves, &grave)?;
            sent.store(Table::Graves, &malformed)?;
            sent.commit()
        })();
        assert!(result.is_err());
        assert_eq!(
            stage.page(Namespace::Sent, Table::Config, None, false).unwrap(),
            std::slice::from_ref(&original)
        );
        assert!(stage.page(Namespace::Sent, Table::Graves, None, false).unwrap().is_empty());
    }
    let replacement = config("existing", 3);
    let mut sent = stage.sent_batch();
    sent.store(Table::Config, &replacement).unwrap();
    sent.store(Table::Graves, &grave).unwrap();
    sent.commit().unwrap();
    assert_eq!(stage.page(Namespace::Sent, Table::Config, None, false).unwrap(), [replacement]);
    assert_eq!(stage.page(Namespace::Sent, Table::Graves, None, false).unwrap(), [grave]);
    assert!(view(&stage).is_empty());
    assert!(stage.page(Namespace::Incoming, Table::Config, None, false).unwrap().is_empty());
}

#[test]
fn sent_batch_drop_rolls_back_and_empty_batch_opens_no_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    {
        let mut sent = stage.sent_batch();
        sent.store(Table::Config, &config("discarded", 1)).unwrap();
        // An empty batch can finish inside an active batch without attempting BEGIN.
        stage.sent_batch().commit().unwrap();
        let mut nested = stage.sent_batch();
        assert!(nested.store(Table::Config, &config("nested", 2)).is_err());
    }
    assert!(stage.page(Namespace::Sent, Table::Config, None, false).unwrap().is_empty());
    let images = [
        config("blob", 3),
        vec![Cell::text("text"), Cell::Integer(-1), Cell::Integer(42), Cell::text("{ \"n\": 1 }")],
    ];
    let mut sent = stage.sent_batch();
    for image in &images {
        stage.store(Namespace::View, Table::Config, image).unwrap();
        sent.store(Table::Config, image).unwrap();
    }
    sent.commit().unwrap();
    assert_eq!(stage.page(Namespace::Sent, Table::Config, None, false).unwrap(), view(&stage));
}

#[test]
fn copy_batch_commits_multiple_tables_and_pages_before_a_write_scope() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    let configs: Vec<_> = (0..PAGE * 2 + 3).map(|i| config(&format!("key-{i:04}"), 7)).collect();
    let graves: Vec<_> = (0..PAGE + 7)
        .map(|i| vec![Cell::Integer(i64::try_from(i).unwrap()), Cell::Integer(1), Cell::Integer(-1)])
        .collect();
    let mut copy = stage.copy_batch().unwrap();
    for (table, images) in [(Table::Config, &configs), (Table::Graves, &graves)] {
        for page in images.chunks(PAGE) {
            copy.copy_page(table, page).unwrap();
        }
    }
    copy.commit().unwrap();
    for (table, images) in [(Table::Config, &configs), (Table::Graves, &graves)] {
        let mut after = None;
        for expected in images.chunks(PAGE) {
            let actual = stage.page(Namespace::View, table, after.as_ref(), false).unwrap();
            assert_eq!(actual, expected);
            after = actual.last().map(|row| NormalStage::row_key(table, row));
        }
        assert!(stage.page(Namespace::View, table, after.as_ref(), false).unwrap().is_empty());
    }
    let clock = FixedClock::new(42_000, UtcOffset::UTC);
    let replacement = config("key-0000", 8);
    stage.write::<_, StorageError>(&clock, |scope| {
        scope.restore(Table::Config, &RowKey::text("key-0000"), Some(&replacement))
    }).unwrap();
    assert_eq!(stage.get(Namespace::View, Table::Config, &RowKey::text("key-0000")).unwrap(), Some(replacement));
    assert_eq!(stage.count(Table::Graves).unwrap(), u32::try_from(graves.len()).unwrap());
}

#[test]
fn failed_copy_batch_drops_all_prior_pages_and_is_reusable() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    let grave = vec![Cell::Integer(9), Cell::Integer(1), Cell::Integer(-1)];
    let mut invalid = config("invalid", 3);
    invalid[3] = Cell::Null;
    for malformed in [Vec::new(), invalid] {
        {
            let mut copy = stage.copy_batch().unwrap();
            copy.copy_page(Table::Config, &[config("earlier-page", 1)]).unwrap();
            copy.copy_page(Table::Graves, std::slice::from_ref(&grave)).unwrap();
            assert!(copy.copy_page(Table::Config, &[config("partial-page", 2), malformed]).is_err());
            assert!(copy.commit().is_err());
        }
        for table in Table::ALL {
            assert_eq!(stage.count(table).unwrap(), 0, "{table:?}");
        }
    }
    {
        let mut copy = stage.copy_batch().unwrap();
        copy.copy_page(Table::Graves, std::slice::from_ref(&grave)).unwrap();
        assert!(copy.copy_page(Table::Graves, &vec![grave.clone(); 10_000]).is_err());
        assert!(copy.commit().is_err());
        assert_eq!(stage.count(Table::Graves).unwrap(), 0);
    }
    let mut copy = stage.copy_batch().unwrap();
    copy.copy_page(Table::Graves, std::slice::from_ref(&grave)).unwrap();
    copy.commit().unwrap();
    assert_eq!(stage.page(Namespace::View, Table::Graves, None, false).unwrap(), [grave]);
}

#[test]
fn dropping_a_successful_uncommitted_copy_batch_rolls_back_every_table() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NormalStage::create(&dir.path().join("collection.anki2")).unwrap();
    {
        let mut copy = stage.copy_batch().unwrap();
        copy.copy_page(Table::Config, &[config("uncommitted", 1)]).unwrap();
        copy.copy_page(Table::Graves, &[vec![Cell::Integer(9), Cell::Integer(1), Cell::Integer(-1)]]).unwrap();
    }
    for table in Table::ALL {
        assert_eq!(stage.count(table).unwrap(), 0, "{table:?}");
    }
    stage.copy_page(Table::Config, &[config("reused", 2)]).unwrap();
    assert_eq!(view(&stage), [config("reused", 2)]);
}
