mod common;
use meguri_storage::media::{MediaStore, NoteReference};
use std::{fs, sync::Arc};

fn open(dir: &std::path::Path) -> MediaStore {
    MediaStore::open(
        &dir.join("collection.anki2"),
        Arc::new(common::clock()),
        common::media_random(),
    )
    .unwrap()
}
fn reference() -> NoteReference {
    NoteReference {
        note_id: 1,
        mtime: 17,
        fields_sha256: "aa".repeat(32),
    }
}
#[test]
fn media_staging_rollback_removes_only_unpublished_bytes_and_journal_entries() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let before = store.change_counter().unwrap();
    {
        let mut op = store.begin_staging().unwrap();
        assert_eq!(op.add("Photo.JPG", b"a").unwrap(), "photo.jpg");
        assert_eq!(op.add("PHOTO.JPG", b"a").unwrap(), "photo.jpg");
        assert!(op.add("Photo.JPG", b"b").unwrap().starts_with("photo-"));
        assert_eq!(fs::read_dir(store.media_dir()).unwrap().count(), 0);
    }
    assert_eq!(fs::read_dir(store.staging_dir()).unwrap().count(), 0);
    assert_eq!(store.change_counter().unwrap(), before);
    assert!(store.pending().unwrap().is_empty());
}
#[test]
fn media_staging_committed_recovery_publishes_without_a_post_commit_flag() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let mut op = store.begin_staging().unwrap();
    op.add("Photo.JPG", b"committed").unwrap();
    op.set_references(&[reference()]).unwrap();
    std::mem::forget(op); // Simulate abrupt process exit; no destructor ran.
    drop(store);
    let store = open(dir.path());
    let report = store.recover(|r| Ok(r == &reference())).unwrap();
    assert_eq!(report.published, 1);
    assert_eq!(fs::read(store.media_dir().join("photo.jpg")).unwrap(), b"committed");
    assert_eq!(store.recover(|_| Ok(false)).unwrap().published, 0);
    assert_eq!(store.trash_summary().unwrap().entries, 0);
}
#[test]
fn media_staging_uncommitted_recovery_preserves_bytes_in_trash() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let mut op = store.begin_staging().unwrap();
    op.add("Photo.JPG", b"uncommitted").unwrap();
    op.set_references(&[reference()]).unwrap();
    std::mem::forget(op);
    drop(store);
    let store = open(dir.path());
    let report = store.recover(|_| Ok(false)).unwrap();
    assert_eq!(report.trashed, 1);
    assert_eq!(fs::read_dir(store.media_dir()).unwrap().count(), 0);
    assert_eq!(store.trash_summary().unwrap().entries, 1);
    store.restore().unwrap();
    assert_eq!(fs::read(store.media_dir().join("photo.jpg")).unwrap(), b"uncommitted");
}
#[test]
fn media_staging_same_content_in_another_op_survives_the_first_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let mut first = store.begin_staging().unwrap();
    first.add("Photo.JPG", b"shared").unwrap();
    let mut second = store.begin_staging().unwrap();
    assert_eq!(second.add("Photo.JPG", b"shared").unwrap(), "photo.jpg");
    drop(first);
    second.set_references(&[reference()]).unwrap();
    second.publish().unwrap();
    assert_eq!(fs::read(store.media_dir().join("photo.jpg")).unwrap(), b"shared");
}

#[test]
fn media_staging_reuses_a_hash_named_case_variant_without_rewriting() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    store.add("a.png", b"a").unwrap();
    let hash_name = store.add("a.png", b"b").unwrap();
    let upper = hash_name.to_uppercase();
    fs::rename(store.media_dir().join(&hash_name), store.media_dir().join(&upper)).unwrap();
    store.register_full(|_, _| true).unwrap();
    let mut stage = store.begin_staging().unwrap();
    assert_eq!(stage.add("a.png", b"b").unwrap(), upper);
    assert!(stage.names().unwrap().is_empty());
}

#[test]
fn media_staging_preserves_a_conflicting_hash_case_variant_in_trash() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    store.add("a.png", b"a").unwrap();
    let hash_name = store.add("a.png", b"b").unwrap();
    fs::remove_file(store.media_dir().join(&hash_name)).unwrap();
    fs::write(store.media_dir().join(hash_name.to_uppercase()), b"outside").unwrap();
    store.register_full(|_, _| true).unwrap();
    let mut stage = store.begin_staging().unwrap();
    assert_eq!(stage.add("a.png", b"b").unwrap(), hash_name);
    stage.set_references(&[reference()]).unwrap();
    stage.publish().unwrap();
    assert_eq!(store.trash_summary().unwrap().entries, 1);
    assert_eq!(fs::read(store.media_dir().join(&hash_name)).unwrap(), b"b");
    assert!(!store.media_dir().join(hash_name.to_uppercase()).exists());
}

#[test]
fn media_recovery_does_not_consume_a_live_stage() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let mut stage = store.begin_staging().unwrap();
    stage.add("live.png", b"live attachment").unwrap();
    assert_eq!(store.recover(|_| Ok(false)).unwrap().trashed, 0);
    assert_eq!(stage.names().unwrap(), ["live.png"]);
    stage.set_references(&[reference()]).unwrap();
    assert_eq!(stage.publish().unwrap(), 1);
    assert_eq!(
        fs::read(store.media_dir().join("live.png")).unwrap(),
        b"live attachment"
    );
}

#[test]
fn media_stage_rejects_a_missing_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let mut stage = store.begin_staging().unwrap();
    stage.add("lost.png", b"attachment").unwrap();
    let db = rusqlite::Connection::open(dir.path().join("meguri-media.db")).unwrap();
    db.execute("DELETE FROM staged_files", []).unwrap();
    db.execute("DELETE FROM staged_ops", []).unwrap();
    assert!(stage.names().is_err());
    assert!(stage.set_references(&[reference()]).is_err());
    assert!(stage.publish().is_err());
}

#[test]
fn media_staged_add_sees_outside_changes_after_preparation_started() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let mut stage = store.begin_staging().unwrap();
    fs::write(store.media_dir().join("Photo.PNG"), b"outside").unwrap();
    let name = stage.add("photo.png", b"attachment").unwrap();
    assert!(name.starts_with("photo-") && name.ends_with(".png"), "{name}");
    stage.set_references(&[reference()]).unwrap();
    stage.publish().unwrap();
    assert_eq!(fs::read(store.media_dir().join("Photo.PNG")).unwrap(), b"outside");
    assert_eq!(fs::read(store.media_dir().join(name)).unwrap(), b"attachment");
}

#[test]
fn bulk_staging_reads_other_operations_linearly_and_preserves_name_selection() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let mut other = store.begin_staging().unwrap();
    assert_eq!(other.add("Shared.PNG", b"shared").unwrap(), "shared.png");
    let mut op = store.begin_staging().unwrap();
    // Keep a full report as a sentinel: per-file marker hits must not replace it.
    let report = store.register_full_report(|_, _| true).unwrap();
    let before = store.diagnostics().staged_rows_read;
    for i in 0..500 {
        assert_eq!(op.add(&format!("Image-{i:03}.PNG"), b"body").unwrap(), format!("image-{i:03}.png"));
    }
    assert_eq!(store.last_check_report().unwrap().as_ref(), Some(&report));
    assert_eq!(store.diagnostics().staged_rows_read - before, 1_000);
    assert_eq!(op.add("IMAGE-000.PNG", b"body").unwrap(), "image-000.png");
    assert_eq!(op.add("SHARED.PNG", b"shared").unwrap(), "shared.png");
    assert_eq!(op.add("İ.PNG", b"unicode").unwrap(), "i\u{307}.png");
    assert_eq!(op.add("i\u{307}.PNG", b"unicode").unwrap(), "i\u{307}.png");
    let digest = {
        use sha1::{Digest, Sha1};
        format!("{:x}", Sha1::digest(b"conflict"))
    };
    let hashed = format!("image-000-{digest}.png");
    assert_eq!(op.add("Image-000.PNG", b"conflict").unwrap(), hashed);
    assert_eq!(op.add("IMAGE-000.PNG", b"conflict").unwrap(), hashed);
    // Non-staging callers must still see this op's rows and keep their own bytes.
    assert_eq!(store.add("IMAGE-001.PNG", b"body").unwrap(), "image-001.png");
    assert_eq!(store.ensure_static_media("image-002.png", b"body").unwrap(), "image-002.png");
    store.recover(|_| panic!("a live staging operation cannot be recovered")).unwrap();
    assert_eq!(op.add("IMAGE-003.PNG", b"body").unwrap(), "image-003.png");
    other.rollback().unwrap();
    // The other op's rollback cannot discard our independent shared copy.
    op.set_references(&[reference()]).unwrap();
    // Repeated hash fallback retains the existing duplicate manifest row.
    assert_eq!(op.publish().unwrap(), 504);
    assert_eq!(fs::read(store.media_dir().join("shared.png")).unwrap(), b"shared");
    assert_eq!(fs::read(store.media_dir().join(hashed)).unwrap(), b"conflict");
}

#[test]
fn staging_map_reloads_after_external_sql_changes_and_journal_reopen() {
    for suspended in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let mut op = store.begin_staging().unwrap();
        assert_eq!(op.add("Clip.PNG", b"before").unwrap(), "clip.png");
        if suspended {
            assert!(store.try_close().unwrap());
        }
        // Simulate out-of-process removal of the row and its unpublished bytes.
        let db = rusqlite::Connection::open(dir.path().join("meguri-media.db")).unwrap();
        db.execute("DELETE FROM staged_files", []).unwrap();
        drop(db);
        for entry in fs::read_dir(store.staging_dir()).unwrap() {
            fs::remove_file(entry.unwrap().path()).unwrap();
        }
        if suspended {
            store.resume().unwrap();
        }
        assert_eq!(op.add("CLIP.PNG", b"after").unwrap(), "clip.png");
        op.set_references(&[reference()]).unwrap();
        assert_eq!(op.publish().unwrap(), 1);
        assert_eq!(fs::read(store.media_dir().join("clip.png")).unwrap(), b"after");
    }
}
