mod common;
use meguri_storage::media::MediaStore;
use std::{fs, sync::Arc};

#[test]
fn media_restore_never_discards_bytes_owned_only_by_an_uncommitted_stage() {
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    media.add("a.png", b"recoverable").unwrap();
    media.trash(&["a.png".into()]).unwrap();
    let mut stage = media.begin_staging().unwrap();
    stage.add("a.png", b"recoverable").unwrap();
    media.restore().unwrap();
    drop(stage);
    assert_eq!(fs::read(media.media_dir().join("a.png")).unwrap(), b"recoverable");
}
fn store(dir: &std::path::Path) -> MediaStore {
    MediaStore::open(
        &dir.join("collection.anki2"),
        Arc::new(common::clock()),
        common::media_random(),
    )
    .unwrap()
}
#[test]
fn media_trash_survives_a_deleted_journal_and_restores_newest_numeric_version_first() {
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    for version in 0..12 {
        media.add("a.png", version.to_string().as_bytes()).unwrap();
        media.trash(&["a.png".into()]).unwrap();
    }
    assert_eq!(media.trash_summary().unwrap().entries, 12);
    drop(media);
    fs::remove_file(dir.path().join("meguri-media.db")).unwrap();
    let media = store(dir.path());
    media.restore().unwrap();
    assert_eq!(fs::read(media.media_dir().join("a.png")).unwrap(), b"11");
    assert_eq!(media.trash_summary().unwrap().entries, 0);
    assert_eq!(fs::read_dir(media.media_dir()).unwrap().count(), 12);
}
#[test]
fn media_restore_hash_collision_preserves_the_prior_hash_named_file_in_trash() {
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    media.add("a.png", b"new").unwrap();
    media.trash(&["a.png".into()]).unwrap();
    media.add("a.png", b"old").unwrap();
    let hash_name = media.add("a.png", b"new").unwrap();
    fs::write(media.media_dir().join(&hash_name), b"outside").unwrap();
    media.register_full(|_, _| true).unwrap();
    media.restore().unwrap();
    assert_eq!(fs::read(media.media_dir().join(&hash_name)).unwrap(), b"new");
    assert_eq!(fs::read(media.media_dir().join("a.png")).unwrap(), b"old");
    assert_eq!(media.trash_summary().unwrap().entries, 1);
}

#[test]
fn media_trash_preserves_a_255_byte_name_even_without_the_journal() {
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    let name = format!("{}.png", "x".repeat(251));
    fs::write(media.media_dir().join(&name), b"long outside name").unwrap();
    media.trash(std::slice::from_ref(&name)).unwrap();
    assert_eq!(media.trash_summary().unwrap().entries, 1);
    drop(media);
    fs::remove_file(dir.path().join("meguri-media.db")).unwrap();
    let media = store(dir.path());
    assert_eq!(media.trash_entries().unwrap()[0].name, name);
    media.restore().unwrap();
    assert_eq!(fs::read(media.media_dir().join(&name)).unwrap(), b"long outside name");
    assert_eq!(media.trash_summary().unwrap().entries, 0);
}

#[test]
fn media_recovery_still_restores_the_earlier_flat_trash_layout() {
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    fs::write(media.trash_dir().join("17-1--earlier.png"), b"earlier version").unwrap();
    drop(media);
    let media = store(dir.path());
    assert_eq!(media.trash_summary().unwrap().entries, 1);
    media.restore().unwrap();
    assert_eq!(
        fs::read(media.media_dir().join("earlier.png")).unwrap(),
        b"earlier version"
    );
    assert_eq!(media.trash_summary().unwrap().entries, 0);
}

#[test]
fn media_restore_readds_an_occupied_untracked_hash_name() {
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    media.add("readme", b"first").unwrap();
    let name = media.add("readme", b"second").unwrap();
    assert!(name.ends_with('.'));
    media.trash(std::slice::from_ref(&name)).unwrap();
    fs::write(media.media_dir().join(&name), b"outside").unwrap();
    media.restore().unwrap();
    assert_eq!(fs::read(media.media_dir().join(&name)).unwrap(), b"outside");
    let restored = fs::read_dir(media.media_dir())
        .unwrap()
        .filter_map(|e| {
            let p = e.unwrap().path();
            (fs::read(&p).unwrap() == b"second").then_some(p)
        })
        .collect::<Vec<_>>();
    assert_eq!(restored.len(), 1);
    assert_eq!(media.trash_summary().unwrap().entries, 0);
}

fn settled_local_file(media: &MediaStore, name: &str) {
    media.add(name, name.as_bytes()).unwrap();
    let entry = media.entries().unwrap().into_iter().find(|e| e.name == name).unwrap();
    media.acknowledge(name, entry.change_counter).unwrap();
}

#[test]
fn local_inspection_neither_registers_nor_repairs_files_and_holds_ambiguous_entries() {
    use meguri_storage::media::LocalMediaHold;
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    settled_local_file(&media, "eligible.png");
    settled_local_file(&media, "case.png");
    media.add("pending.png", b"pending").unwrap();
    fs::write(media.media_dir().join("Case.png"), b"case variant").unwrap();
    fs::write(media.media_dir().join("e\u{301}.png"), b"non NFC").unwrap();
    fs::write(media.media_dir().join("unknown.png"), b"unregistered").unwrap();
    fs::write(media.media_dir().join("empty.png"), b"").unwrap();
    fs::create_dir(media.media_dir().join("directory.png")).unwrap();
    std::os::unix::fs::symlink("eligible.png", media.media_dir().join("link.png")).unwrap();
    fs::hard_link(media.media_dir().join("eligible.png"), media.media_dir().join("hardlink.png")).unwrap();
    let before = media.media_feed_snapshot().unwrap();
    let entries = media.entries().unwrap();
    let marker = media.change_marker().unwrap();
    let report = media.inspect_local_media(&mut || true).unwrap();
    assert!(report.files.is_empty());
    assert!(report.held.contains(&("case.png".into(), LocalMediaHold::Ambiguous)));
    assert!(report.held.contains(&("unknown.png".into(), LocalMediaHold::Pending)));
    assert!(report.held.contains(&("pending.png".into(), LocalMediaHold::Pending)));
    assert!(report.held.contains(&("eligible.png".into(), LocalMediaHold::Unsupported)));
    assert_eq!(media.entries().unwrap(), entries);
    assert_eq!(media.media_feed_snapshot().unwrap(), before);
    assert_eq!(media.change_marker().unwrap(), marker);
    assert!(media.media_dir().join("e\u{301}.png").is_file());
    assert_eq!(media.trash_summary().unwrap().entries, 0);
}

#[test]
fn local_trash_rejects_replaced_inodes_even_with_identical_bytes_and_mtime() {
    use std::fs::{File, FileTimes};
    use meguri_storage::media::LocalMediaHold;
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    settled_local_file(&media, "same.png");
    let report = media.inspect_local_media(&mut || true).unwrap();
    let file = &report.files[0];
    let path = media.media_dir().join("same.png");
    let original = File::open(&path).unwrap(); // Keeps the original inode alive.
    let modified = original.metadata().unwrap().modified().unwrap();
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"same.png").unwrap();
    File::options().write(true).open(&path).unwrap().set_times(FileTimes::new().set_modified(modified)).unwrap();
    let mut guard = media.prepare_local_media_moves().unwrap();
    assert_eq!(media.trash_local_media(file, &mut guard).unwrap(), Some(LocalMediaHold::Changed));
    assert_eq!(fs::read(path).unwrap(), b"same.png");
    assert_eq!(media.trash_summary().unwrap().entries, 0);
}

static LOCAL_MOVE_REPLACEMENT: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
fn replace_before_local_trash() {
    let path = LOCAL_MOVE_REPLACEMENT.lock().unwrap().take().unwrap();
    // Retaining the old inode rules out accidental inode reuse in the check.
    fs::rename(&path, path.with_extension("retained")).unwrap();
    fs::write(path, b"new file bytes").unwrap();
}

#[test]
fn local_trash_final_identity_check_preserves_a_file_replaced_after_preflight() {
    use meguri_storage::media::LocalMediaHold;
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    settled_local_file(&media, "racing.png");
    let report = media.inspect_local_media(&mut || true).unwrap();
    let mut guard = media.prepare_local_media_moves().unwrap();
    let path = media.media_dir().join("racing.png");
    *LOCAL_MOVE_REPLACEMENT.lock().unwrap() = Some(path.clone());
    meguri_model::faultpoint::arm("media.trash.before_move", meguri_model::faultpoint::Fault::Callback(replace_before_local_trash));
    let moved = media.trash_local_media(&report.files[0], &mut guard);
    meguri_model::faultpoint::disarm_all();
    assert_eq!(moved.unwrap(), Some(LocalMediaHold::Changed));
    assert_eq!(fs::read(&path).unwrap(), b"new file bytes");
    assert_eq!(fs::read(path.with_extension("retained")).unwrap(), b"racing.png");
    assert_eq!(media.trash_summary().unwrap().entries, 0);
}

#[test]
fn local_trash_is_recoverable_and_records_an_explicit_removal() {
    use meguri_storage::media::{MediaFileState, MediaAbsenceCause};
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    settled_local_file(&media, "unused.png");
    let report = media.inspect_local_media(&mut || true).unwrap();
    let mut guard = media.prepare_local_media_moves().unwrap();
    assert_eq!(media.trash_local_media(&report.files[0], &mut guard).unwrap(), None);
    assert!(!media.media_dir().join("unused.png").exists());
    assert_eq!(media.trash_summary().unwrap().entries, 1);
    assert!(media.pending().unwrap().iter().any(|e| e.name == "unused.png" && e.sha1.is_none()));
    let feed = media.media_feed_snapshot().unwrap();
    let removed = feed.items.iter().find(|e| e.name == "unused.png").unwrap();
    assert!(matches!(removed.state, MediaFileState::Absent(MediaAbsenceCause::Removed)));
    media.restore().unwrap();
    assert_eq!(fs::read(media.media_dir().join("unused.png")).unwrap(), b"unused.png");
}

#[test]
fn local_media_preserves_present_bytes_with_an_outstanding_download() {
    use meguri_storage::media::{LocalMediaHold, MediaBaselineOwner, MediaPageDecision};
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    media.bind_sync_owner(&MediaBaselineOwner::new("m6:local-check-fixture")).unwrap();
    settled_local_file(&media, "offline.png");
    let entry = media.sync_entry("offline.png").unwrap().unwrap();
    media.commit_media_page(&media.sync_baseline().unwrap(), 1, &[MediaPageDecision::Download {
        name: "offline.png".into(), sha1: entry.sha1.unwrap(), usn: 1, stamp: Some(entry.change_counter),
    }]).unwrap();
    let report = media.inspect_local_media(&mut || true).unwrap();
    assert!(report.files.is_empty());
    assert!(report.held.contains(&("offline.png".into(), LocalMediaHold::Pending)));
    assert_eq!(fs::read(media.media_dir().join("offline.png")).unwrap(), b"offline.png");
    assert_eq!(media.download_intents().unwrap().len(), 1);
}

#[test]
fn local_trash_pre_rename_ctime_check_rejects_mutation_with_restored_mtime() {
    use std::fs::{File, FileTimes};
    use meguri_storage::media::LocalMediaHold;
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    settled_local_file(&media, "same.png");
    let report = media.inspect_local_media(&mut || true).unwrap();
    let path = media.media_dir().join("same.png");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, b"newbytes").unwrap(); // Same length, same inode.
    File::options().write(true).open(&path).unwrap()
        .set_times(FileTimes::new().set_modified(modified)).unwrap();
    let mut guard = media.prepare_local_media_moves().unwrap();
    assert_eq!(media.trash_local_media(&report.files[0], &mut guard).unwrap(), Some(LocalMediaHold::Changed));
    assert_eq!(fs::read(path).unwrap(), b"newbytes");
    assert_eq!(media.trash_summary().unwrap().entries, 0);
}

static POST_MOVE_MUTATION: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
fn mutate_after_local_move() {
    let trash = POST_MOVE_MUTATION.lock().unwrap().take().unwrap();
    let payload = fs::read_dir(trash).unwrap().map(|e| e.unwrap().path()).find_map(|parent| {
        fs::read_dir(parent).ok()?.map(|e| e.unwrap().path()).find(|p| p.file_name().unwrap() == "mutated.png")
    }).unwrap();
    fs::write(payload, b"changed after rename").unwrap();
}

#[test]
fn local_trash_post_rename_metadata_check_detects_actual_byte_mutation() {
    use meguri_storage::media::LocalMediaHold;
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    settled_local_file(&media, "mutated.png");
    let report = media.inspect_local_media(&mut || true).unwrap();
    let mut guard = media.prepare_local_media_moves().unwrap();
    *POST_MOVE_MUTATION.lock().unwrap() = Some(media.trash_dir().into());
    meguri_model::faultpoint::arm("media.trash.after_move_before_verify", meguri_model::faultpoint::Fault::Callback(mutate_after_local_move));
    let result = media.trash_local_media(&report.files[0], &mut guard);
    meguri_model::faultpoint::disarm_all();
    assert_eq!(result.unwrap(), Some(LocalMediaHold::Changed));
    // The writer only detects and seals the mismatch. Recovery is an explicit
    // worker step, and receipt replay cannot publish a removal in between.
    assert!(!media.media_dir().join("mutated.png").exists());
    let feed = media.media_feed_snapshot().unwrap();
    assert!(feed.items.iter().all(|e| !matches!(e.state,
        meguri_storage::media::MediaFileState::Absent(meguri_storage::media::MediaAbsenceCause::Removed))));
    media.finish_local_media_move(guard).unwrap();
    assert_eq!(fs::read(media.media_dir().join("mutated.png")).unwrap(), b"changed after rename");
    assert_eq!(media.trash_summary().unwrap().entries, 0);
}

#[test]
fn local_trash_interrupted_mismatch_recovery_keeps_a_durable_unconfirmed_payload() {
    use meguri_storage::media::{LocalMediaHold, MediaAbsenceCause, MediaFileState};
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    settled_local_file(&media, "mutated.png");
    let report = media.inspect_local_media(&mut || true).unwrap();
    let mut guard = media.prepare_local_media_moves().unwrap();
    *POST_MOVE_MUTATION.lock().unwrap() = Some(media.trash_dir().into());
    meguri_model::faultpoint::arm("media.trash.after_move_before_verify", meguri_model::faultpoint::Fault::Callback(mutate_after_local_move));
    assert_eq!(media.trash_local_media(&report.files[0], &mut guard).unwrap(), Some(LocalMediaHold::Changed));
    meguri_model::faultpoint::disarm_all();
    meguri_model::faultpoint::arm("media.local_check.before_mismatch_recovery",
        meguri_model::faultpoint::Fault::IoError(std::io::ErrorKind::Other));
    let recovered = media.finish_local_media_move(guard);
    meguri_model::faultpoint::disarm_all();
    assert!(recovered.is_err());
    drop(media);
    let media = store(dir.path());
    assert_eq!(media.trash_summary().unwrap().entries, 1);
    assert!(media.media_feed_snapshot().unwrap().items.iter()
        .all(|e| !matches!(e.state, MediaFileState::Absent(MediaAbsenceCause::Removed))));
    // The durable marker lets an explicit Restore reconcile the changed hash
    // even though the interrupted worker never updated the trash journal.
    media.restore().unwrap();
    assert_eq!(fs::read(media.media_dir().join("mutated.png")).unwrap(), b"changed after rename");
    assert_eq!(media.trash_summary().unwrap().entries, 0);
}

static POST_MOVE_CASE_VARIANT: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
fn insert_case_variant_after_local_move() {
    let path = POST_MOVE_CASE_VARIANT.lock().unwrap().take().unwrap();
    fs::write(path, b"external case variant").unwrap();
    meguri_model::faultpoint::disarm("media.trash.after_move_before_verify");
}

#[test]
fn local_trash_own_move_cannot_bless_a_stale_case_inventory() {
    use meguri_storage::media::LocalMediaHold;
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    for name in ["a.png", "b.png", "c.png"] { settled_local_file(&media, name); }
    let report = media.inspect_local_media(&mut || true).unwrap();
    let mut guard = media.prepare_local_media_moves().unwrap();
    *POST_MOVE_CASE_VARIANT.lock().unwrap() = Some(media.media_dir().join("B.png"));
    meguri_model::faultpoint::arm("media.trash.after_move_before_verify", meguri_model::faultpoint::Fault::Callback(insert_case_variant_after_local_move));
    let moved = media.trash_local_media(&report.files[0], &mut guard);
    meguri_model::faultpoint::disarm_all();
    assert_eq!(moved.unwrap(), None);
    // The guard is consumed even if the filesystem reports the same timestamps.
    assert_eq!(media.trash_local_media(&report.files[1], &mut guard).unwrap(), Some(LocalMediaHold::Changed));
    assert_eq!(media.local_media_preflight(&report.files[1], &guard).unwrap(), Some(LocalMediaHold::Changed));
    // Refresh off the writer. Ambiguity is name-local: the unrelated c.png
    // remains eligible, without rehashing any media or changing inspection.
    let mut fresh = media.prepare_local_media_moves().unwrap();
    assert_eq!(media.trash_local_media(&report.files[1], &mut fresh).unwrap(), Some(LocalMediaHold::Ambiguous));
    assert_eq!(media.trash_local_media(&report.files[2], &mut fresh).unwrap(), None);
    assert_eq!(fs::read(media.media_dir().join("b.png")).unwrap(), b"b.png");
    assert_eq!(fs::read(media.media_dir().join("B.png")).unwrap(), b"external case variant");
    assert!(!media.media_dir().join("a.png").exists());
    assert!(!media.media_dir().join("c.png").exists());
    assert_eq!(media.trash_summary().unwrap().entries, 2);
}

static RESTORE_DIRECTORY_SWAP: std::sync::Mutex<Option<(std::path::PathBuf, std::path::PathBuf)>> = std::sync::Mutex::new(None);
fn substitute_restore_directory() {
    let (media, outside) = RESTORE_DIRECTORY_SWAP.lock().unwrap().take().unwrap();
    fs::rename(&media, media.with_extension("retained")).unwrap();
    std::os::unix::fs::symlink(outside, media).unwrap();
}

#[test]
fn media_restore_refuses_replacement_symlink_and_preserves_trash_without_outside_writes() {
    for boundary in [None, Some("media.restore.before_registration"), Some("media.restore.before_publish"), Some("media.restore.after_binding_check")] {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let media = store(dir.path());
        media.add("restore.png", b"public synthetic trash bytes").unwrap();
        media.trash(&["restore.png".into()]).unwrap();
        // If restoration accidentally registers the symlink's contents, the
        // collision handling could otherwise move/overwrite this sentinel.
        fs::write(outside.path().join("restore.png"), b"outside sentinel").unwrap();
        let trash = media.trash_entries().unwrap();
        *RESTORE_DIRECTORY_SWAP.lock().unwrap() = Some((media.media_dir().into(), outside.path().into()));
        if let Some(point) = boundary {
            meguri_model::faultpoint::arm(point, meguri_model::faultpoint::Fault::Callback(substitute_restore_directory));
        } else { substitute_restore_directory(); }
        let result = media.restore();
        meguri_model::faultpoint::disarm_all();
        assert!(result.is_err(), "{boundary:?}");
        assert_eq!(media.trash_entries().unwrap(), trash, "{boundary:?}");
        assert_eq!(fs::read(outside.path().join("restore.png")).unwrap(), b"outside sentinel", "{boundary:?}");
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1, "{boundary:?}");
        fs::remove_file(media.media_dir()).unwrap();
        fs::rename(media.media_dir().with_extension("retained"), media.media_dir()).unwrap();
        media.restore().unwrap();
        assert_eq!(fs::read(media.media_dir().join("restore.png")).unwrap(), b"public synthetic trash bytes");
        assert_eq!(media.trash_summary().unwrap().entries, 0);
    }
}

#[test]
fn local_media_inspection_holds_pending_downloads_without_disk_entries() {
    use meguri_storage::media::{LocalMediaHold, MediaBaselineOwner, MediaPageDecision};
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    media.bind_sync_owner(&MediaBaselineOwner::new("m6:absent-local-fixture")).unwrap();
    media.commit_media_page(&media.sync_baseline().unwrap(), 1, &[MediaPageDecision::Download {
        name: "offline.png".into(), sha1: "0123456789012345678901234567890123456789".into(), usn: 1, stamp: None,
    }]).unwrap();
    let entries = media.entries().unwrap();
    let report = media.inspect_local_media(&mut || true).unwrap();
    assert!(report.files.is_empty());
    assert_eq!(report.present, ["offline.png"]);
    assert_eq!(report.held, [("offline.png".into(), LocalMediaHold::Pending)]);
    assert_eq!(media.entries().unwrap(), entries);
    assert!(!media.media_dir().join("offline.png").exists());
}

static CANDIDATE_HASH_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn count_candidate_hash() { CANDIDATE_HASH_COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }

#[test]
fn local_inspection_skips_protected_files_without_hashing_them() {
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    settled_local_file(&media, "referenced.png");
    settled_local_file(&media, "unused.png");
    CANDIDATE_HASH_COUNT.store(0, std::sync::atomic::Ordering::SeqCst);
    meguri_model::faultpoint::arm(
        "media.local_check.before_hash",
        meguri_model::faultpoint::Fault::Callback(count_candidate_hash),
    );
    let report = media.inspect_local_media_candidates(&mut || true, &|name| name != "referenced.png");
    meguri_model::faultpoint::disarm_all();
    let report = report.unwrap();
    assert_eq!(CANDIDATE_HASH_COUNT.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(report.skipped, ["referenced.png"]);
    assert_eq!(report.files.len(), 1);
    assert_eq!(report.files[0].name, "unused.png");
    assert_eq!(report.present, ["referenced.png", "unused.png"]);
}

#[test]
fn local_inspection_deduplicates_case_variant_pending_downloads() {
    use meguri_storage::media::{LocalMediaHold, MediaBaselineOwner, MediaPageDecision};
    let dir = tempfile::tempdir().unwrap();
    let media = store(dir.path());
    media.bind_sync_owner(&MediaBaselineOwner::new("m6:pending-case-fixture")).unwrap();
    media.commit_media_page(&media.sync_baseline().unwrap(), 2, &[
        MediaPageDecision::Download {
            name: "Photo.png".into(), sha1: "0123456789012345678901234567890123456789".into(), usn: 1, stamp: None,
        },
        MediaPageDecision::Download {
            name: "photo.png".into(), sha1: "0123456789012345678901234567890123456789".into(), usn: 2, stamp: None,
        },
    ]).unwrap();
    let report = media.inspect_local_media(&mut || true).unwrap();
    assert_eq!(report.present, ["Photo.png"]);
    assert_eq!(report.held, [("Photo.png".into(), LocalMediaHold::Pending)]);
}
