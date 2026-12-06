mod common;

use common::{Harness, note};
use meguri_engine::media::{MediaJobKind, MediaService};
use meguri_engine::{EngineError, EventKind, OpSource, OpSpec};
use std::{fs, sync::Arc};

type RecoveryHook = Box<dyn FnOnce() + Send>;
static RECOVERY_HOOK: std::sync::Mutex<Option<RecoveryHook>> = std::sync::Mutex::new(None);
fn commit_before_recovery_candidates() {
    let hook = RECOVERY_HOOK.lock().unwrap().take().unwrap();
    hook();
}

#[test]
fn media_recovery_snapshot_includes_every_selected_manifest_commit() {
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let mut stage = media.begin_staging().unwrap();
    stage.add("racing.png", b"committed attachment").unwrap();
    let collection = h.collection.clone();
    *RECOVERY_HOOK.lock().unwrap() = Some(Box::new(move || {
        meguri_model::faultpoint::arm(
            "media.stage.before_publish",
            meguri_model::faultpoint::Fault::IoError(std::io::ErrorKind::Other),
        );
        let committed = collection.run(OpSpec::named("racing_media", OpSource::UserNonUndoable), move |ctx| {
            let id = ctx.scope().add_note(&note(&["<img src='racing.png'>"]))?;
            ctx.commit_media(stage, &[id])
        });
        meguri_model::faultpoint::disarm("media.stage.before_publish");
        assert!(matches!(committed, Err(EngineError::MediaCommitPending { .. })));
    }));
    meguri_model::faultpoint::arm(
        "media.recover.before_candidates",
        meguri_model::faultpoint::Fault::Callback(commit_before_recovery_candidates),
    );
    let recovered = media.recover();
    meguri_model::faultpoint::disarm_all();
    let report = recovered.unwrap();
    assert_eq!(report.published, 1);
    assert_eq!(report.trashed, 0);
    assert_eq!(
        fs::read(media.store().media_dir().join("racing.png")).unwrap(),
        b"committed attachment"
    );
    assert_eq!(media.store().trash_summary().unwrap().entries, 0);
}

#[derive(Default)]
struct FileObserver {
    root: std::sync::Mutex<std::path::PathBuf>,
    seen: std::sync::Mutex<Vec<bool>>,
}
impl meguri_engine::ChangeObserver for FileObserver {
    fn name(&self) -> &str {
        "media-file-observer"
    }
    fn observe(&self, commit: &meguri_engine::ObservedCommit<'_>) -> Result<(), EngineError> {
        for name in &commit.changes.media_added {
            self.seen
                .lock()
                .unwrap()
                .push(fs::read(self.root.lock().unwrap().join(name)).is_ok());
        }
        Ok(())
    }
}

#[test]
fn media_op_files_are_available_inside_the_commit_observer() {
    let observer = Arc::new(FileObserver::default());
    let h = Harness::open_with(meguri_engine::Ports::default().observer(observer.clone()));
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    *observer.root.lock().unwrap() = media.store().media_dir().to_path_buf();
    let mut stage = media.begin_staging().unwrap();
    stage.add("visible.png", b"observer").unwrap();
    h.collection
        .run(OpSpec::named("media_note", OpSource::UserNonUndoable), move |ctx| {
            let id = ctx.scope().add_note(&note(&["<img src='visible.png'>"]))?;
            ctx.commit_media(stage, &[id])
        })
        .unwrap();
    assert_eq!(*observer.seen.lock().unwrap(), [true]);
}

#[test]
fn media_occupied_hash_destinations_refuse_the_note_before_commit() {
    for symlink in [false, true] {
        let h = Harness::open();
        let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
        media.add("image.png", b"original").unwrap();
        let hashed = media.add("image.png", b"attachment").unwrap();
        media.store().trash(&["image.png".into(), hashed.clone()]).unwrap();
        fs::create_dir(media.store().media_dir().join("image.png")).unwrap();
        let target = media.store().media_dir().join(&hashed);
        if symlink {
            std::os::unix::fs::symlink(media.store().trash_dir(), &target).unwrap();
        } else {
            fs::create_dir(&target).unwrap();
        }
        let initial_notes = common::query_int(&h.collection, "SELECT count(*) FROM notes");
        let mut stage = media.begin_staging().unwrap();
        let result = h
            .collection
            .run(OpSpec::named("blocked_media", OpSource::UserNonUndoable), move |ctx| {
                let id = ctx.scope().add_note(&note(&[&format!("<img src='{hashed}'>")]))?;
                stage.add("image.png", b"attachment").map_err(EngineError::Media)?;
                ctx.commit_media(stage, &[id])
            });
        assert!(matches!(
            result,
            Err(EngineError::Media(meguri_storage::media::MediaError::NameTaken))
        ));
        assert_eq!(
            common::query_int(&h.collection, "SELECT count(*) FROM notes"),
            initial_notes
        );
        assert_eq!(fs::read_dir(media.store().staging_dir()).unwrap().count(), 0);
        assert_eq!(media.store().trash_summary().unwrap().entries, 2);
        assert!(target.symlink_metadata().is_ok());
    }
}

#[test]
fn media_recovery_uses_final_stored_note_rows_after_all_op_steps() {
    use meguri_storage::ReadRows;
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let mut stage = media.begin_staging().unwrap();
    stage.add("final.png", b"final").unwrap();
    meguri_model::faultpoint::arm(
        "media.stage.before_publish",
        meguri_model::faultpoint::Fault::IoError(std::io::ErrorKind::Other),
    );
    let result = h
        .collection
        .run(OpSpec::named("media_note", OpSource::UserNonUndoable), move |ctx| {
            let id = ctx.scope().add_note(&note(&["initial"]))?;
            ctx.commit_media(stage, &[id])?;
            let mut row = ctx.scope().note(id)?.unwrap();
            row.fields = "final <img src='final.png'>".into();
            ctx.scope().put(&row)?;
            Ok(id)
        });
    meguri_model::faultpoint::disarm_all();
    assert!(matches!(result, Err(EngineError::MediaCommitPending { .. })));
    assert_eq!(media.recover().unwrap().published, 1);
    assert_eq!(fs::read(media.store().media_dir().join("final.png")).unwrap(), b"final");
}

#[test]
fn media_op_publication_continues_after_an_earlier_stage_fails() {
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let mut first = media.begin_staging().unwrap();
    first.add("first.png", b"first").unwrap();
    let mut second = media.begin_staging().unwrap();
    second.add("second.png", b"second").unwrap();
    fs::write(media.store().media_dir().join("first.png"), b"outside").unwrap();
    let result = h
        .collection
        .run(OpSpec::named("media_note", OpSource::UserNonUndoable), move |ctx| {
            let id = ctx
                .scope()
                .add_note(&note(&["<img src='first.png'><img src='second.png'>"]))?;
            ctx.commit_media(first, &[id])?;
            ctx.commit_media(second, &[id])
        });
    assert!(matches!(result, Err(EngineError::MediaCommitPending { .. })));
    assert_eq!(
        fs::read(media.store().media_dir().join("first.png")).unwrap(),
        b"outside"
    );
    assert_eq!(
        fs::read(media.store().media_dir().join("second.png")).unwrap(),
        b"second"
    );
    assert_eq!(fs::read_dir(media.store().staging_dir()).unwrap().count(), 1);
}

#[test]
fn media_op_publishes_before_the_changes_event_and_rolls_back_failed_steps() {
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let events = h.engine.stream().subscribe();
    let mut stage = media.begin_staging().unwrap();
    let name = stage.add("Photo.PNG", b"committed").unwrap();
    assert!(!media.store().media_dir().join(&name).exists());
    let name_for_op = name.clone();
    let store = media.store().clone();
    let result = h
        .collection
        .run(OpSpec::named("media_note", OpSource::UserNonUndoable), move |ctx| {
            let step: Result<(), EngineError> = ctx.step(|ctx| {
                let mut discarded = store.begin_staging().unwrap();
                discarded.add("discarded.png", b"rollback").unwrap();
                let id = ctx.scope().add_note(&note(&["discarded"]))?;
                ctx.commit_media(discarded, &[id])?;
                Err(EngineError::Cancelled)
            });
            assert!(matches!(step, Err(EngineError::Cancelled)));
            let id = ctx.scope().add_note(&note(&[&format!("<img src='{name_for_op}'>")]))?;
            ctx.commit_media(stage, &[id])?;
            Ok(id)
        })
        .unwrap();
    assert_eq!(fs::read(media.store().media_dir().join(&name)).unwrap(), b"committed");
    assert!(!media.store().media_dir().join("discarded.png").exists());
    assert_eq!(fs::read_dir(media.store().staging_dir()).unwrap().count(), 0);
    let changes = events.try_recv().unwrap();
    assert_eq!(changes.seq, result.seq);
    assert!(matches!(&changes.kind, EventKind::Changes(c) if c.media_added == [name]));
}

#[test]
fn media_op_publication_failure_reports_a_committed_state_and_recovers_from_rows() {
    let h = Harness::open();
    let initial_notes = common::query_int(&h.collection, "SELECT count(*) FROM notes");
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let mut stage = media.begin_staging().unwrap();
    stage.add("recover.png", b"durable").unwrap();
    meguri_model::faultpoint::arm(
        "media.stage.before_publish",
        meguri_model::faultpoint::Fault::IoError(std::io::ErrorKind::Other),
    );
    let result = h
        .collection
        .run(OpSpec::named("media_note", OpSource::UserNonUndoable), move |ctx| {
            let id = ctx.scope().add_note(&note(&["<img src='recover.png'>"]))?;
            ctx.commit_media(stage, &[id])?;
            Ok(id)
        });
    meguri_model::faultpoint::disarm_all();
    assert!(matches!(result, Err(EngineError::MediaCommitPending { .. })));
    assert_eq!(
        common::query_int(&h.collection, "SELECT count(*) FROM notes"),
        initial_notes + 1
    );
    assert!(!media.store().media_dir().join("recover.png").exists());
    assert_eq!(media.recover().unwrap().published, 1);
    assert_eq!(
        fs::read(media.store().media_dir().join("recover.png")).unwrap(),
        b"durable"
    );
    assert_eq!(media.recover().unwrap().published, 0);
}

#[test]
fn media_job_lease_excludes_other_jobs_but_allows_adds() {
    let h = Harness::open();
    let media = Arc::new(MediaService::open(&h.collection, h.clock.clone()).unwrap());
    let lease = media.try_job(MediaJobKind::Sync).unwrap();
    assert!(matches!(
        media.try_job(MediaJobKind::CheckMedia),
        Err(EngineError::Busy { .. })
    ));
    assert_eq!(media.add("available.png", b"add").unwrap(), "available.png");
    drop(lease);
    assert!(media.try_job(MediaJobKind::CheckMedia).is_ok());
}

#[test]
fn media_arrived_is_published_only_after_files_are_available() {
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    media.add("download.png", b"downloaded").unwrap();
    let events = h.engine.stream().subscribe();
    media.media_arrived(vec!["download.png".into()]).unwrap();
    let event = events.try_recv().unwrap();
    let EventKind::Extension(extension) = &event.kind else {
        panic!("expected media arrival");
    };
    assert_eq!(
        extension
            .as_any()
            .downcast_ref::<meguri_engine::media::MediaArrived>()
            .unwrap()
            .names,
        ["download.png"]
    );
    assert!(media.media_arrived(vec!["missing.png".into()]).is_err());
    media.media_arrived(Vec::new()).unwrap();
    assert!(events.try_recv().is_none());
}

#[test]
fn media_services_for_the_same_collection_share_job_admission() {
    let h = Harness::open();
    let first = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let second = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let _lease = first.try_job(MediaJobKind::Sync).unwrap();
    assert!(matches!(
        second.try_job(MediaJobKind::CheckMedia),
        Err(EngineError::Busy { .. })
    ));
}

#[test]
fn media_staging_requires_a_changed_note_witness() {
    let h = Harness::open();
    let id = common::add_notes(&h.collection, 1, "<img src='witness.png'>")[0];
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let mut stage = media.begin_staging().unwrap();
    stage.add("witness.png", b"not committed by a row write").unwrap();
    let result = h
        .collection
        .run(OpSpec::named("media_noop", OpSource::UserNonUndoable), move |ctx| {
            ctx.commit_media(stage, &[id])
        });
    assert!(matches!(result, Err(EngineError::InvalidArgument { .. })));
    assert!(!media.store().media_dir().join("witness.png").exists());
    assert_eq!(fs::read_dir(media.store().staging_dir()).unwrap().count(), 0);
}

#[test]
fn media_collection_keeps_the_same_journal_while_a_stage_outlives_a_service_handle() {
    let h = Harness::open();
    let first = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let mut stage = first.begin_staging().unwrap();
    stage.add("held.png", b"held").unwrap();
    let before = first.store().diagnostics();
    drop(first);
    let second = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    assert_eq!(second.store().diagnostics(), before);
    second.store().check_changes().unwrap();
    let after = second.store().diagnostics();
    assert_eq!(after.scans, before.scans);
    drop(stage);
}

#[test]
fn media_crash_worker() {
    let Some(path) = std::env::var_os("MEGURI_MEDIA_CRASH_PATH") else {
        return;
    };
    let point = std::env::var("MEGURI_MEDIA_CRASH_POINT").unwrap();
    let path = std::path::PathBuf::from(path);
    let clock = Arc::new(meguri_model::clock::StepClock::new(
        common::NOW_MS,
        meguri_model::clock::UtcOffset::UTC,
        "UTC",
    ));
    let engine = meguri_engine::Engine::new(meguri_engine::EngineConfig::default()).unwrap();
    let collection = engine.open_raw(&path, common::open_config(&clock)).unwrap();
    let media = MediaService::open(&collection, clock).unwrap();
    let mut stage = media.begin_staging().unwrap();
    stage.add("crash.png", b"survive process loss").unwrap();
    meguri_model::faultpoint::arm(&point, meguri_model::faultpoint::Fault::Abort);
    let _ = collection.run(OpSpec::named("media_crash", OpSource::UserNonUndoable), move |ctx| {
        let id = ctx.scope().add_note(&note(&["<img src='crash.png'>"]))?;
        ctx.commit_media(stage, &[id])
    });
    panic!("crash boundary was not reached");
}

#[test]
fn media_real_process_crashes_preserve_bytes_on_both_sides_of_the_collection_commit() {
    for (point, committed) in [("storage.commit.before", false), ("storage.commit.after", true)] {
        let (dir, path) = common::copy_fixture("schema-18.anki2");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "media_crash_worker", "--nocapture"])
            .env("MEGURI_MEDIA_CRASH_PATH", &path)
            .env("MEGURI_MEDIA_CRASH_POINT", point)
            .output()
            .unwrap();
        assert!(!output.status.success(), "child must crash at {point}");
        assert_eq!(fs::read_dir(dir.path().join("media.staging")).unwrap().count(), 1);
        let h = Harness::open_path(dir, path);
        let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
        let report = media.recover().unwrap();
        if committed {
            assert_eq!(report.published, 1, "{point}");
            assert_eq!(
                fs::read(media.store().media_dir().join("crash.png")).unwrap(),
                b"survive process loss"
            );
        } else {
            assert_eq!(report.trashed, 1, "{point}");
            assert!(!media.store().media_dir().join("crash.png").exists());
            assert_eq!(media.store().trash_summary().unwrap().entries, 1);
            media.store().restore().unwrap();
            assert_eq!(
                fs::read(media.store().media_dir().join("crash.png")).unwrap(),
                b"survive process loss"
            );
        }
    }
}

#[test]
fn media_post_commit_storage_error_never_rolls_back_committed_attachments() {
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    let mut stage = media.begin_staging().unwrap();
    stage.add("after.png", b"committed bytes").unwrap();
    meguri_model::faultpoint::arm(
        "storage.commit.after",
        meguri_model::faultpoint::Fault::IoError(std::io::ErrorKind::Other),
    );
    let result = h
        .collection
        .run(OpSpec::named("media_note", OpSource::UserNonUndoable), move |ctx| {
            let id = ctx.scope().add_note(&note(&["<img src='after.png'>"]))?;
            ctx.commit_media(stage, &[id])
        });
    meguri_model::faultpoint::disarm_all();
    assert!(matches!(result, Err(EngineError::CommitCompleted { .. })));
    media.recover().unwrap();
    assert_eq!(
        fs::read(media.store().media_dir().join("after.png")).unwrap(),
        b"committed bytes"
    );
}

#[test]
fn tracked_names_bind_root_and_generation_and_refuse_inactive_handles() {
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    media.add("bound.png", b"journal snapshot").unwrap();
    let snapshot = media.tracked_names().unwrap();
    assert_eq!(snapshot.generation, h.collection.generation().0);
    assert_eq!(snapshot.root, h.path.parent().unwrap().join("collection.media"));
    assert_eq!(snapshot.names[0].name, "bound.png");
    assert_eq!(snapshot.names[0].case_key, "bound.png");
    h.engine.suspend(std::time::Duration::from_secs(2)).unwrap();
    assert!(media.tracked_names().is_err());
    h.engine.resume().unwrap();
    assert_eq!(media.tracked_names().unwrap(), snapshot);
    let replacement = h.dir.path().join("replacement.anki2");
    fs::copy(common::fixture("schema-18.anki2"), &replacement).unwrap();
    let slot = h.engine.acquire_slot(meguri_engine::LongOp::Restore).unwrap();
    let mut exclusive = slot.enter_exclusive(true).unwrap();
    exclusive
        .replace(move |live| {
            fs::rename(&replacement, live).map_err(|e| EngineError::Internal { message: e.to_string() })
        })
        .unwrap();
    drop(exclusive);
    drop(slot);
    assert!(media.tracked_names().is_err());
    h.engine.close().unwrap();
    assert!(media.tracked_names().is_err());
}

// U4 report-first maintenance. Direct store adds plus acknowledgement model
// already-synced media from an earlier opening, without editor attachment pins.
fn settled_media(media: &MediaService, name: &str) {
    assert_eq!(media.store().add(name, name.as_bytes()).unwrap(), name);
    let entry = media.store().entries().unwrap().into_iter().find(|e| e.name == name).unwrap();
    assert!(media.store().acknowledge(name, entry.change_counter).unwrap());
}

#[test]
fn local_media_report_is_read_only_and_preserves_supported_reference_sources() {
    use meguri_engine::{CancelToken, notetypes, notes};
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    for name in ["live.png", "template.png", "font.woff", "_static.js", "latex-derived.svg", "unused.png", "case.png", "legacy.png"] {
        settled_media(&media, name);
    }
    let mid = notetypes::add(&h.collection, notetypes::NewNotetype {
        name: "Media safety fixture".into(),
        kind: notetypes::NotetypeKind::Standard,
        fields: vec!["Front".into()],
        templates: vec![notetypes::NewTemplate {
            name: "Main".into(), front: "{{Front}}<img src='template.png'>".into(), ..Default::default()
        }],
        css: Some("@font-face { src: url('font.woff') }".into()),
    }).unwrap().value.id;
    notes::add(&h.collection, common::notes::input(mid, &["<img src='LIVE.png'><img src='lega:cy.png'>[sound:missing.mp3]"]), OpSource::UserUndoable).unwrap();
    // These are never renamed, registered or repaired by this report.
    fs::write(media.store().media_dir().join("invalid?.png"), b"kept").unwrap();
    fs::write(media.store().media_dir().join("Case.png"), b"different bytes").unwrap();
    fs::create_dir(media.store().media_dir().join("folder.png")).unwrap();
    std::os::unix::fs::symlink("live.png", media.store().media_dir().join("link.png")).unwrap();
    let before = media.store().media_feed_snapshot().unwrap();
    let entries = media.store().entries().unwrap();
    let marker = media.store().change_marker().unwrap();
    let prior_registration = media.store().last_check_report().unwrap();
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert_eq!(report.unused, ["unused.png"]);
    assert!(report.missing.contains(&"missing.mp3".into()));
    assert!(!report.missing.contains(&"LIVE.png".into()));
    assert!(!report.missing.contains(&"lega:cy.png".into()));
    assert!(!report.uncertain_templates);
    assert_eq!(media.store().media_feed_snapshot().unwrap(), before);
    assert_eq!(media.store().entries().unwrap(), entries);
    assert_eq!(media.store().change_marker().unwrap(), marker);
    assert_eq!(media.store().last_check_report().unwrap(), prior_registration);
    assert!(media.store().media_dir().join("invalid?.png").is_file());
    assert_eq!(media.store().trash_summary().unwrap().entries, 0);
}

#[test]
fn local_media_dynamic_templates_hold_candidates_without_repairing_notes() {
    use meguri_engine::CancelToken;
    let h = Harness::open();
    common::notes::kind(&h, false, &["Front"], &["<img src='{{Front}}.png'>"]);
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    settled_media(&media, "computed.png");
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert!(report.uncertain_templates);
    assert!(report.unused.is_empty());
    assert!(report.held.iter().any(|e| e.name == "computed.png"));
}

// Generated 1x1 red RGB PNG, including CRCs; no imported media fixture.
const LOCAL_CHECK_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
    0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 144, 119, 83, 222,
    0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0,
    3, 1, 1, 0, 201, 254, 146, 239, 0, 0, 0, 0, 73, 69, 78, 68,
    174, 66, 96, 130,
];

fn settled_check_png(media: &MediaService, name: &str) {
    assert_eq!(media.store().add(name, LOCAL_CHECK_PNG).unwrap(), name);
    let entry = media.store().entries().unwrap().into_iter().find(|e| e.name == name).unwrap();
    assert!(media.store().acknowledge(name, entry.change_counter).unwrap());
}

#[test]
fn local_media_spaced_dynamic_attributes_keep_the_rendered_image_out_of_trash() {
    use meguri_engine::{CancelToken, media::MediaTrashSkipReason, rendering::{self, Platform, RenderMode}};
    for markup in [
        r#"<img src = "{{Front}}.png">"#,
        "<IMG alt='q>r' SRC\t=\n'{{Front}}.png'>",
        "<img src = {{Front}}.png>",
        "<audio src = '{{Front}}.png'></audio>",
        "<video src = '{{Front}}.png'></video>",
        "<video poster = '{{Front}}.png'></video>",
        "<source src = '{{Front}}.png'>",
        "<object data = '{{Front}}.png'></object>",
        "<img srcset = '{{Front}}.png 1x'>",
        "<picture><source srcset = '{{Front}}.png 1x'></picture>",
        "<svg><image href = '{{Front}}.png'></image></svg>",
    ] {
        let h = Harness::open();
        let mid = common::notes::kind(&h, false, &["Front"], &[markup]);
        let added = common::notes::add(&h, common::notes::input(mid, &["photo"]));
        assert_eq!(added.cards.len(), 1, "{markup}");
        let card = rendering::render_card(&h.collection, added.cards[0], RenderMode::Review, Platform::Mac).unwrap();
        assert!(card.comparable.question.as_deref().unwrap().contains("photo.png"), "{markup}");
        let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
        for name in ["photo.png", "unrelated.png"] { settled_check_png(&media, name); }
        let before = media.store().media_feed_snapshot().unwrap();
        let report = media.inspect_references(&CancelToken::default()).unwrap();
        assert!(report.uncertain_templates, "{markup}");
        assert!(report.unused.is_empty(), "{markup}");
        assert!(report.held.iter().any(|e| e.name == "photo.png" && e.reason == MediaTrashSkipReason::Dynamic), "{markup}");
        assert_eq!(media.store().media_feed_snapshot().unwrap(), before);
        let result = media.trash_unused(&report, CancelToken::new()).unwrap();
        assert!(result.failure.is_none(), "{markup}");
        assert!(result.trashed.is_empty(), "{markup}");
        assert_eq!(fs::read(media.store().media_dir().join("photo.png")).unwrap(), LOCAL_CHECK_PNG);
        assert_eq!(media.store().trash_summary().unwrap().entries, 0);
    }
}

#[test]
fn local_media_spaced_literals_keep_only_references_and_trash_an_unrelated_control() {
    use meguri_engine::{CancelToken, media::MediaTrashSkipReason};
    for (markup, in_field) in [
        (r#"<img src = "photo.png">"#, false),
        ("<img alt='src=decoy.png >' SRC\t=\n'photo.png'>", false),
        ("<img src = photo.png>", false),
        ("<audio src = 'photo.png'></audio>", false),
        ("<video src = 'photo.png'></video>", false),
        ("<video poster = 'photo.png'></video>", false),
        ("<source src = 'photo.png'>", false),
        (r#"<img src = "photo.png">"#, true),
        ("<img src = 'photo.png'>", true),
        ("<img src = photo.png>", true),
    ] {
        let h = Harness::open();
        // A real field replacement keeps the static template valid.
        let front = if in_field { "{{Front}}".into() } else { format!("{{{{Front}}}}{markup}") };
        let mid = common::notes::kind(&h, false, &["Front"], &[&front]);
        common::notes::add(&h, common::notes::input(mid, &[if in_field { markup } else { "photo" }]));
        let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
        for name in ["photo.png", "unrelated.png"] { settled_check_png(&media, name); }
        let before = media.store().media_feed_snapshot().unwrap();
        let report = media.inspect_references(&CancelToken::default()).unwrap();
        assert!(!report.uncertain_templates, "{markup}");
        assert_eq!(report.unused, ["unrelated.png"], "{markup}");
        assert!(report.held.iter().any(|e| e.name == "photo.png" && e.reason == MediaTrashSkipReason::Referenced), "{markup}");
        assert_eq!(media.store().media_feed_snapshot().unwrap(), before);
        let result = media.trash_unused(&report, CancelToken::new()).unwrap();
        assert!(result.failure.is_none(), "{markup}");
        assert_eq!(result.trashed, ["unrelated.png"], "{markup}");
        assert_eq!(fs::read(media.store().media_dir().join("photo.png")).unwrap(), LOCAL_CHECK_PNG);
        assert!(!media.store().media_dir().join("unrelated.png").exists());
        assert_eq!(media.store().trash_summary().unwrap().entries, 1);
    }
}

#[test]
fn local_media_spaced_dynamic_template_added_after_report_is_rechecked_before_trash() {
    use meguri_engine::{CancelToken, ProgressSink, media::MediaTrashSkipReason, notetypes::structure};
    use meguri_storage::{ReadRows, ReaderRole};
    let h = Harness::open();
    let mid = common::notes::kind(&h, false, &["Front"], &["{{Front}}"]);
    common::notes::add(&h, common::notes::input(mid, &["photo"]));
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    for name in ["photo.png", "unrelated.png"] { settled_check_png(&media, name); }
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert_eq!(report.unused, ["photo.png", "unrelated.png"]);
    let mut draft = {
        let reader = h.collection.reader(ReaderRole::Query).unwrap();
        structure::StructureDraft::of(&reader.notetype(mid).unwrap().unwrap())
    };
    draft.templates[0].front = r#"<img src = "{{Front}}.png">"#.into();
    structure::apply(&h.collection, draft, CancelToken::new(), ProgressSink::new()).unwrap();
    let result = media.trash_unused(&report, CancelToken::new()).unwrap();
    assert!(result.failure.is_none());
    assert!(result.trashed.is_empty());
    assert_eq!(result.skipped.len(), 2);
    assert!(result.skipped.iter().all(|e| e.reason == MediaTrashSkipReason::Dynamic));
    assert_eq!(fs::read(media.store().media_dir().join("photo.png")).unwrap(), LOCAL_CHECK_PNG);
    assert_eq!(media.store().trash_summary().unwrap().entries, 0);
}

static POST_TRASH_CASE_VARIANT: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
fn insert_case_variant_during_local_trash() {
    let path = POST_TRASH_CASE_VARIANT.lock().unwrap().take().unwrap();
    fs::write(path, b"external case variant").unwrap();
    meguri_model::faultpoint::disarm("media.trash.after_move_before_verify");
}

static LOCAL_TRASH_MUTATION: std::sync::Mutex<Option<RecoveryHook>> = std::sync::Mutex::new(None);
static LOCAL_TRASH_RECOVERY: std::sync::Mutex<Option<RecoveryHook>> = std::sync::Mutex::new(None);
fn mutate_during_local_trash() { LOCAL_TRASH_MUTATION.lock().unwrap().take().unwrap()(); }
fn commit_during_local_trash_recovery() { LOCAL_TRASH_RECOVERY.lock().unwrap().take().unwrap()(); }

#[test]
fn local_media_post_rename_mismatch_recovers_off_writer_without_clobbering_new_bytes() {
    use meguri_engine::{CancelToken, media::MediaTrashSkipReason};
    use meguri_storage::media::{LocalMediaHold, MediaAbsenceCause, MediaFileState};
    for occupied in [false, true] {
        let h = Harness::open();
        let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
        settled_media(&media, "racing.png");
        let report = media.inspect_references(&CancelToken::default()).unwrap();
        let original = h.dir.path().join("original-retained.png");
        let retained = original.clone();
        let trash = media.store().trash_dir().to_owned();
        *LOCAL_TRASH_MUTATION.lock().unwrap() = Some(Box::new(move || {
            let payload = fs::read_dir(trash).unwrap().map(|e| e.unwrap().path().join("racing.png"))
                .find(|path| path.is_file()).unwrap();
            fs::rename(&payload, retained).unwrap();
            fs::write(payload, b"unexpectedly changed payload").unwrap();
        }));
        let collection = h.collection.clone();
        let store = media.store().clone();
        *LOCAL_TRASH_RECOVERY.lock().unwrap() = Some(Box::new(move || {
            // A real collection commit must complete before recovery hashes or
            // restores anything. This fails if recovery still runs on writer.
            collection.run(OpSpec::named("reference_during_mismatch_recovery", OpSource::CloudIncoming), |ctx| {
                ctx.scope().add_note(&note(&["<img src='racing.png'>"]))?;
                Ok(())
            }).unwrap();
            assert!(!store.media_dir().join("racing.png").exists());
            if occupied { fs::write(store.media_dir().join("racing.png"), b"new outside bytes").unwrap(); }
            let feed = store.media_feed_snapshot().unwrap();
            assert!(feed.items.iter().all(|e| !matches!(e.state, MediaFileState::Absent(MediaAbsenceCause::Removed))));
        }));
        meguri_model::faultpoint::arm("media.trash.after_move_before_verify", meguri_model::faultpoint::Fault::Callback(mutate_during_local_trash));
        meguri_model::faultpoint::arm("media.local_check.before_mismatch_recovery", meguri_model::faultpoint::Fault::Callback(commit_during_local_trash_recovery));
        let result = media.trash_unused(&report, CancelToken::new());
        meguri_model::faultpoint::disarm_all();
        let result = result.unwrap();
        assert!(LOCAL_TRASH_RECOVERY.lock().unwrap().is_none());
        assert!(result.trashed.is_empty());
        assert_eq!(fs::read(original).unwrap(), b"racing.png");
        if occupied {
            assert!(result.failure.is_some());
            assert_eq!(fs::read(media.store().media_dir().join("racing.png")).unwrap(), b"new outside bytes");
            let entries = media.store().trash_entries().unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].size, b"unexpectedly changed payload".len() as u64);
            // The corrected hash also makes the changed payload restorable.
            media.restore_media_trash().unwrap();
            let payloads = fs::read_dir(media.store().media_dir()).unwrap()
                .map(|e| fs::read(e.unwrap().path()).unwrap()).collect::<Vec<_>>();
            assert!(payloads.iter().any(|bytes| bytes == b"unexpectedly changed payload"));
            assert_eq!(fs::read(media.store().media_dir().join("racing.png")).unwrap(), b"new outside bytes");
        } else {
            assert!(result.failure.is_none());
            assert_eq!(result.skipped.len(), 1);
            assert_eq!(result.skipped[0].reason, MediaTrashSkipReason::Store(LocalMediaHold::Changed));
            assert_eq!(fs::read(media.store().media_dir().join("racing.png")).unwrap(), b"unexpectedly changed payload");
            assert_eq!(media.store().trash_summary().unwrap().entries, 0);
        }
        assert!(media.store().media_feed_snapshot().unwrap().items.iter()
            .all(|e| !matches!(e.state, MediaFileState::Absent(MediaAbsenceCause::Removed))));
    }
}

#[test]
fn local_media_trash_refreshes_case_inventory_between_moves() {
    use meguri_engine::{CancelToken, media::MediaTrashSkipReason};
    use meguri_storage::media::LocalMediaHold;
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    for name in ["a.png", "b.png", "c.png"] { settled_media(&media, name); }
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert_eq!(report.unused, ["a.png", "b.png", "c.png"]);
    *POST_TRASH_CASE_VARIANT.lock().unwrap() = Some(media.store().media_dir().join("B.png"));
    meguri_model::faultpoint::arm("media.trash.after_move_before_verify", meguri_model::faultpoint::Fault::Callback(insert_case_variant_during_local_trash));
    let result = media.trash_unused(&report, CancelToken::new());
    meguri_model::faultpoint::disarm_all();
    let result = result.unwrap();
    assert!(result.failure.is_none());
    assert_eq!(result.trashed, ["a.png", "c.png"]);
    assert_eq!(result.skipped.len(), 1);
    assert_eq!(result.skipped[0].name, "b.png");
    assert_eq!(result.skipped[0].reason, MediaTrashSkipReason::Store(LocalMediaHold::Ambiguous));
    assert_eq!(fs::read(media.store().media_dir().join("b.png")).unwrap(), b"b.png");
    assert_eq!(fs::read(media.store().media_dir().join("B.png")).unwrap(), b"external case variant");
    assert_eq!(media.store().trash_summary().unwrap().entries, 2);
}

#[test]
fn local_media_pending_stages_and_transient_reattachments_are_preserved() {
    use meguri_engine::CancelToken;
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    settled_media(&media, "reuse.png");
    let mut stage = media.begin_staging().unwrap();
    // Reusing live bytes creates no staged_files row; the stage lifetime still
    // protects the attachment before its note operation commits.
    stage.add("reuse.png", b"reuse.png").unwrap();
    assert!(media.inspect_references(&CancelToken::default()).unwrap().unused.is_empty());
    drop(stage);
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert_eq!(report.unused, ["reuse.png"]);
    media.add("reuse.png", b"reuse.png").unwrap();
    let result = media.trash_unused(&report, CancelToken::new()).unwrap();
    assert!(result.trashed.is_empty());
    assert!(result.backup.is_none());
    assert_eq!(fs::read(media.store().media_dir().join("reuse.png")).unwrap(), b"reuse.png");
    media.store().add("pending.png", b"not acknowledged").unwrap();
    assert!(media.inspect_references(&CancelToken::default()).unwrap().unused.is_empty());
}

type LocalMediaBackupHook = Box<dyn FnOnce(&meguri_engine::Collection) + Send>;

#[derive(Default)]
struct LocalMediaBackup {
    calls: std::sync::atomic::AtomicUsize,
    fail: bool,
    hook: std::sync::Mutex<Option<LocalMediaBackupHook>>,
}
impl meguri_engine::ports::BackupService for LocalMediaBackup {
    fn before_deck_delete(&self) -> Result<(), EngineError> { unreachable!() }
    fn before_safety_operation(&self, collection: &meguri_engine::Collection, cancel: &meguri_engine::CancelToken)
        -> Result<meguri_engine::ports::GuardedBackup, EngineError> {
        cancel.check()?;
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.fail { return Err(EngineError::Internal { message: "synthetic backup failure".into() }); }
        if let Some(hook) = self.hook.lock().unwrap().take() { hook(collection); }
        Ok(Default::default())
    }
}

#[test]
fn local_media_trash_rechecks_note_commits_during_safety_backup() {
    use meguri_engine::CancelToken;
    let backup = Arc::new(LocalMediaBackup::default());
    let h = Harness::open_with(meguri_engine::Ports::default().backup_service(backup.clone()));
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    settled_media(&media, "reattached.png");
    settled_media(&media, "unused.png");
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    *backup.hook.lock().unwrap() = Some(Box::new(|collection| {
        collection.run(OpSpec::named("reattach_during_backup", OpSource::CloudIncoming), |ctx| {
            ctx.scope().add_note(&note(&["<img src='REATTACHED.png'>"]))?;
            Ok(())
        }).unwrap();
    }));
    let result = media.trash_unused(&report, CancelToken::new()).unwrap();
    assert_eq!(backup.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(result.failure.is_none());
    assert_eq!(result.trashed, ["unused.png"]);
    assert_eq!(result.skipped[0].name, "reattached.png");
    assert!(media.store().media_dir().join("reattached.png").is_file());
    assert!(!media.store().media_dir().join("unused.png").exists());
    // Restoration handles an occupied original name without discarding either
    // version; the original payload is retained through store trash.
    fs::write(media.store().media_dir().join("unused.png"), b"new outside bytes").unwrap();
    assert_eq!(media.restore_media_trash().unwrap().entries, 0);
    let payloads = fs::read_dir(media.store().media_dir()).unwrap()
        .map(|e| fs::read(e.unwrap().path()).unwrap()).collect::<Vec<_>>();
    assert!(payloads.contains(&b"unused.png".to_vec()));
    assert!(payloads.contains(&b"new outside bytes".to_vec()));
}

#[test]
fn local_media_backup_failure_prevents_all_moves() {
    use meguri_engine::CancelToken;
    let backup = Arc::new(LocalMediaBackup { fail: true, ..Default::default() });
    let h = Harness::open_with(meguri_engine::Ports::default().backup_service(backup.clone()));
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    settled_media(&media, "unused.png");
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert!(matches!(media.trash_unused(&report, CancelToken::new()), Err(EngineError::SafetyBackupFailed(_))));
    assert!(media.store().media_dir().join("unused.png").is_file());
    assert_eq!(media.store().trash_summary().unwrap().entries, 0);
}

#[test]
fn local_media_reports_keep_last_success_and_refuse_stale_or_busy_actions() {
    use meguri_engine::CancelToken;
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    settled_media(&media, "unused.png");
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert!(matches!(media.inspect_references(&cancelled), Err(EngineError::Cancelled)));
    assert!(Arc::ptr_eq(&report, &media.latest_reference_report().unwrap().unwrap()));
    let lease = media.try_job(MediaJobKind::Sync).unwrap();
    assert!(matches!(media.inspect_references(&CancelToken::default()), Err(EngineError::Busy { .. })));
    assert!(matches!(media.trash_unused(&report, CancelToken::new()), Err(EngineError::Busy { .. })));
    drop(lease);
    let _new_report = media.inspect_references(&CancelToken::default()).unwrap();
    assert!(media.trash_unused(&report, CancelToken::new()).is_err());
    h.engine.close().unwrap();
    assert!(media.inspect_references(&CancelToken::default()).is_err());
    assert!(media.restore_media_trash().is_err());
}

#[derive(Default)]
struct ReattachBetweenMediaBatches(std::sync::atomic::AtomicBool);
impl meguri_engine::media::MediaFeedConsumer for ReattachBetweenMediaBatches {
    fn committed(&self, collection: &meguri_engine::Collection, _: &MediaService, _: meguri_engine::Generation) {
        if !self.0.swap(true, std::sync::atomic::Ordering::SeqCst) {
            collection.run(OpSpec::named("reattach_between_media_batches", OpSource::UserUndoable), |ctx| {
                ctx.scope().add_note(&note(&["<img src='unused25.png'>"]))?;
                Ok(())
            }).unwrap();
        }
    }
}

#[test]
fn local_media_trash_catches_up_between_writer_batches() {
    use meguri_engine::CancelToken;
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    for index in 0..26 { settled_media(&media, &format!("unused{index:02}.png")); }
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    let hook: Arc<dyn meguri_engine::media::MediaFeedConsumer> = Arc::new(ReattachBetweenMediaBatches::default());
    media.set_feed_consumer(Arc::downgrade(&hook));
    let result = media.trash_unused(&report, CancelToken::new()).unwrap();
    assert!(result.failure.is_none());
    assert_eq!(result.trashed.len(), 25);
    assert_eq!(result.skipped.len(), 1);
    assert_eq!(result.skipped[0].name, "unused25.png");
    assert!(media.store().media_dir().join("unused25.png").is_file());
}

struct CancelAfterMediaBatch(Arc<meguri_engine::CancelToken>);
impl meguri_engine::media::MediaFeedConsumer for CancelAfterMediaBatch {
    fn committed(&self, _: &meguri_engine::Collection, _: &MediaService, _: meguri_engine::Generation) {
        self.0.cancel();
    }
}

#[test]
fn local_media_cancellation_between_batches_keeps_prior_moves_recoverable() {
    use meguri_engine::CancelToken;
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    for index in 0..26 { settled_media(&media, &format!("unused{index:02}.png")); }
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    let cancel = CancelToken::new();
    let hook: Arc<dyn meguri_engine::media::MediaFeedConsumer> = Arc::new(CancelAfterMediaBatch(cancel.clone()));
    media.set_feed_consumer(Arc::downgrade(&hook));
    let result = media.trash_unused(&report, cancel).unwrap();
    assert!(result.cancelled);
    assert!(result.failure.is_none());
    assert_eq!(result.trashed.len(), 25);
    assert!(media.store().media_dir().join("unused25.png").is_file());
    assert_eq!(media.store().trash_summary().unwrap().entries, 25);
    assert_eq!(media.restore_media_trash().unwrap().entries, 0);
    for index in 0..26 {
        let name = format!("unused{index:02}.png");
        assert_eq!(fs::read(media.store().media_dir().join(&name)).unwrap(), name.as_bytes());
    }
}

#[test]
fn local_media_review_extra_protects_literals_and_rechecks_backup_edits() {
    use meguri_engine::CancelToken;
    use meguri_storage::rows::config::ConfigValue;
    let backup = Arc::new(LocalMediaBackup::default());
    let h = Harness::open_with(meguri_engine::Ports::default().backup_service(backup.clone()));
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    for name in ["extra.png", "extra.woff", "later.png", "later.woff", "unused.png"] { settled_media(&media, name); }
    h.collection.run(OpSpec::named("extra_fixture", OpSource::CloudIncoming), |ctx| {
        ctx.scope().set_config("reviewExtra", &ConfigValue::String("<img src='extra.png'><style>@font-face { src: url('extra.woff') }</style>".into()))?;
        Ok(())
    }).unwrap();
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert_eq!(report.unused, ["later.png", "later.woff", "unused.png"]);
    assert!(!report.uncertain_templates);
    *backup.hook.lock().unwrap() = Some(Box::new(|collection| {
        collection.run(OpSpec::named("extra_during_backup", OpSource::CloudIncoming), |ctx| {
            ctx.scope().set_config("reviewExtra", &ConfigValue::String("<img src='later.png'><style>@font-face { src: url('later.woff') }</style>".into()))?;
            Ok(())
        }).unwrap();
    }));
    let result = media.trash_unused(&report, CancelToken::new()).unwrap();
    assert!(result.failure.is_none());
    assert_eq!(result.trashed, ["unused.png"]);
    assert_eq!(result.skipped.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["later.png", "later.woff"]);
}

#[test]
fn local_media_executable_handlers_and_active_urls_hold_dynamic_files() {
    use meguri_engine::CancelToken;
    for markup in [
        "<button onclick=\"document.querySelector('img').src='computed.png'\">Load</button>",
        "<img onload \n\t = \"this.src='computed.png'\">",
        "<div onpointerenter = \"load('computed.png')\"></div>",
        "<a href='java\nscript:load()'>Load</a>",
        "<iframe srcdoc='&lt;img src=computed.png&gt;'></iframe>",
        "<script type='module'>load('computed.png')</script>",
        "<a href='javascript&colon;load()'>Load</a>",
    ] {
        let h = Harness::open();
        common::notes::kind(&h, false, &["Front"], &[&format!("{{{{Front}}}}{markup}")]);
        let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
        settled_media(&media, "computed.png");
        let report = media.inspect_references(&CancelToken::default()).unwrap();
        assert!(report.uncertain_templates, "{markup}");
        assert!(report.unused.is_empty(), "{markup}");
        assert!(report.held.iter().any(|e| e.name == "computed.png"), "{markup}");
    }
}

#[test]
fn local_media_quoted_css_parentheses_protect_the_complete_filename() {
    use meguri_engine::CancelToken;
    let h = Harness::open();
    let mid = common::notes::kind(&h, false, &["Front"], &["{{Front}}"]);
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    for name in ["diagram (final).png", "font)regular.woff", "unused.png"] { settled_media(&media, name); }
    common::notes::add(&h, common::notes::input(mid, &["<span style=\"background: url('diagram (final).png')\">Picture</span><style>@font-face { src: url(\"font)regular.woff\") }</style>"]));
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert!(!report.uncertain_templates);
    assert_eq!(report.unused, ["unused.png"]);
    assert!(report.held.iter().any(|e| e.name == "diagram (final).png"));
    assert!(report.held.iter().any(|e| e.name == "font)regular.woff"));
}

#[test]
fn local_media_bootstrap_stock_occlusion_allows_cleanup_but_template_edits_do_not() {
    use meguri_engine::{CancelToken, ProgressSink, notetypes::{self, structure}};
    use meguri_storage::{ReadRows, ReaderRole};
    let h = common::fresh();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    settled_media(&media, "unused.png");
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert!(!report.uncertain_templates);
    assert_eq!(report.unused, ["unused.png"]);
    let mut draft = {
        let reader = h.collection.reader(ReaderRole::Query).unwrap();
        let id = reader.notetype_names_by_name().unwrap().into_iter()
            .find(|(_, name)| name == notetypes::stock::StockKind::ImageOcclusion.name()).unwrap().0;
        structure::StructureDraft::of(&reader.notetype(id).unwrap().unwrap())
    };
    draft.templates[0].front.push_str("<img src='literal.png'>");
    settled_media(&media, "literal.png");
    structure::apply(&h.collection, draft, CancelToken::new(), ProgressSink::new()).unwrap();
    let edited = media.inspect_references(&CancelToken::default()).unwrap();
    assert!(edited.uncertain_templates);
    assert!(edited.unused.is_empty());
    assert!(edited.held.iter().any(|e| e.name == "literal.png" && e.reason == meguri_engine::media::MediaTrashSkipReason::Referenced));
}

static LOCAL_CHECK_HOOK: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>> = std::sync::Mutex::new(None);
fn edit_during_local_check() { LOCAL_CHECK_HOOK.lock().unwrap().take().unwrap()(); }

#[test]
fn local_media_report_refuses_collection_edits_during_file_scan_and_keeps_last_success() {
    use meguri_engine::CancelToken;
    use meguri_storage::rows::config::ConfigValue;
    for review_extra in [false, true] {
        let h = Harness::open();
        let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
        settled_media(&media, "racing.png");
        let previous = media.inspect_references(&CancelToken::default()).unwrap();
        let collection = h.collection.clone();
        *LOCAL_CHECK_HOOK.lock().unwrap() = Some(Box::new(move || {
            // This completes a real writer op while the off-writer file scan
            // is in progress. Holding the writer during hashing would deadlock.
            collection.run(OpSpec::named("reference_during_scan", OpSource::CloudIncoming), move |ctx| {
                if review_extra {
                    ctx.scope().set_config("reviewExtra", &ConfigValue::String("<img src='racing.png'>".into()))?;
                } else { ctx.scope().add_note(&note(&["<img src='racing.png'>"]))?; }
                Ok(())
            }).unwrap();
        }));
        meguri_model::faultpoint::arm("media.local_check.before_hash", meguri_model::faultpoint::Fault::Callback(edit_during_local_check));
        let result = media.inspect_references(&CancelToken::default());
        meguri_model::faultpoint::disarm_all();
        assert!(matches!(result, Err(EngineError::Stale { .. })));
        assert!(Arc::ptr_eq(&previous, &media.latest_reference_report().unwrap().unwrap()));
        assert!(media.inspect_references(&CancelToken::default()).unwrap().unused.is_empty());
    }
}

#[test]
fn local_media_report_refuses_journal_or_folder_edits_before_publication() {
    use meguri_engine::CancelToken;
    for journal_edit in [false, true] {
        let h = Harness::open();
        let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
        settled_media(&media, "racing.png");
        let previous = media.inspect_references(&CancelToken::default()).unwrap();
        let store = media.store().clone();
        *LOCAL_CHECK_HOOK.lock().unwrap() = Some(Box::new(move || {
            if journal_edit { store.add("racing.png", b"new journal bytes").unwrap(); }
            else { fs::write(store.media_dir().join("arrived.png"), b"new file").unwrap(); }
        }));
        meguri_model::faultpoint::arm("media.local_check.before_publish", meguri_model::faultpoint::Fault::Callback(edit_during_local_check));
        let result = media.inspect_references(&CancelToken::default());
        meguri_model::faultpoint::disarm_all();
        assert!(result.is_err());
        assert!(Arc::ptr_eq(&previous, &media.latest_reference_report().unwrap().unwrap()));
    }
}

#[test]
fn local_media_pending_download_without_local_bytes_is_held_and_never_missing() {
    use meguri_engine::CancelToken;
    use meguri_storage::media::{LocalMediaHold, MediaBaselineOwner, MediaPageDecision};
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    common::add_notes(&h.collection, 1, "<img src='offline.png'>[sound:missing.mp3]");
    media.store().bind_sync_owner(&MediaBaselineOwner::new("m6:pending-public-fixture")).unwrap();
    media.store().commit_media_page(&media.store().sync_baseline().unwrap(), 1, &[MediaPageDecision::Download {
        name: "offline.png".into(), sha1: "0123456789012345678901234567890123456789".into(), usn: 1, stamp: None,
    }]).unwrap();
    let entries = media.store().entries().unwrap();
    let feed = media.store().media_feed_snapshot().unwrap();
    let report = media.inspect_references(&CancelToken::default()).unwrap();
    assert_eq!(report.missing, ["missing.mp3"]);
    assert!(report.unused.is_empty());
    assert!(report.held.iter().any(|e| e.name == "offline.png" && e.reason == meguri_engine::media::MediaTrashSkipReason::Store(LocalMediaHold::Pending)));
    assert!(!media.store().media_dir().join("offline.png").exists());
    assert_eq!(media.store().entries().unwrap(), entries);
    assert_eq!(media.store().media_feed_snapshot().unwrap(), feed);
}

static LOCAL_CHECK_HASH_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn count_local_check_hash() { LOCAL_CHECK_HASH_COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }

#[test]
fn local_media_inspection_skips_hashing_referenced_and_dynamic_files() {
    use meguri_engine::{CancelToken, media::MediaTrashSkipReason};
    use meguri_storage::media::LocalMediaHold;
    let h = Harness::open();
    let mid = common::notes::kind(&h, false, &["Front"], &["{{Front}}"]);
    common::notes::add(&h, common::notes::input(mid, &["<img src='used.png'><img src='broken-dir.png'><img src='broken-link.png'>"]));
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    for name in ["used.png", "_static.js", "latex-eq.svg", "unused.png"] { settled_media(&media, name); }
    fs::create_dir(media.store().media_dir().join("broken-dir.png")).unwrap();
    std::os::unix::fs::symlink("missing-target.png", media.store().media_dir().join("broken-link.png")).unwrap();
    LOCAL_CHECK_HASH_COUNT.store(0, std::sync::atomic::Ordering::SeqCst);
    meguri_model::faultpoint::arm(
        "media.local_check.before_hash",
        meguri_model::faultpoint::Fault::Callback(count_local_check_hash),
    );
    let report = media.inspect_references(&CancelToken::default());
    meguri_model::faultpoint::disarm_all();
    let report = report.unwrap();
    assert_eq!(LOCAL_CHECK_HASH_COUNT.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(report.unused, ["unused.png"]);
    assert!(report.missing.is_empty());
    assert!(report.held.iter().any(|e| e.name == "used.png" && e.reason == MediaTrashSkipReason::Referenced));
    assert!(report.held.iter().any(|e| e.name == "_static.js" && e.reason == MediaTrashSkipReason::Static));
    assert!(report.held.iter().any(|e| e.name == "latex-eq.svg" && e.reason == MediaTrashSkipReason::Latex));
    assert!(report.held.iter().any(|e| e.name == "broken-dir.png" && e.reason == MediaTrashSkipReason::Store(LocalMediaHold::Unsupported)));
    assert!(report.held.iter().any(|e| e.name == "broken-link.png" && e.reason == MediaTrashSkipReason::Store(LocalMediaHold::Unsupported)));
    common::notes::kind(&h, false, &["Front"], &["<img src='{{Front}}.png'>"]);
    LOCAL_CHECK_HASH_COUNT.store(0, std::sync::atomic::Ordering::SeqCst);
    meguri_model::faultpoint::arm(
        "media.local_check.before_hash",
        meguri_model::faultpoint::Fault::Callback(count_local_check_hash),
    );
    let dynamic = media.inspect_references(&CancelToken::default());
    meguri_model::faultpoint::disarm_all();
    let dynamic = dynamic.unwrap();
    assert_eq!(LOCAL_CHECK_HASH_COUNT.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(dynamic.uncertain_templates);
    assert!(dynamic.unused.is_empty());
    assert!(dynamic.held.iter().any(|e| e.name == "unused.png" && e.reason == MediaTrashSkipReason::Dynamic));
}

#[test]
fn local_media_report_refuses_in_place_candidate_edit_before_publication() {
    use meguri_engine::CancelToken;
    let h = Harness::open();
    let media = MediaService::open(&h.collection, h.clock.clone()).unwrap();
    settled_media(&media, "racing.png");
    let previous = media.inspect_references(&CancelToken::default()).unwrap();
    let path = media.store().media_dir().join("racing.png");
    *LOCAL_CHECK_HOOK.lock().unwrap() = Some(Box::new(move || {
        // Rewrite the existing file in place so neither the directory nor the journal changes.
        fs::write(&path, b"in-place edit").unwrap();
    }));
    meguri_model::faultpoint::arm("media.local_check.before_publish", meguri_model::faultpoint::Fault::Callback(edit_during_local_check));
    let result = media.inspect_references(&CancelToken::default());
    meguri_model::faultpoint::disarm_all();
    assert!(result.is_err());
    assert!(Arc::ptr_eq(&previous, &media.latest_reference_report().unwrap().unwrap()));
}
