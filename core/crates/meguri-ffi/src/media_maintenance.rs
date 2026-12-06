//! Report-first local media tools. All filesystem work runs on the existing job pool.
use crate::{CoreError, JobHandle, callback, jobs, runtime};
use meguri_engine::media::{MediaReferenceReport, MediaTrashSkip, MediaTrashSkipReason};
use meguri_storage::media::LocalMediaHold;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MediaHoldReason { Unsupported, Ambiguous, Pending, Changed, Gone, Referenced, Static, Latex, Dynamic, Attachment }
#[derive(Clone, Debug, uniffi::Record)]
pub struct MediaHeldFile { pub name: String, pub reason: MediaHoldReason }
impl From<&MediaTrashSkip> for MediaHeldFile {
    fn from(value: &MediaTrashSkip) -> Self {
        use MediaHoldReason as R;
        let reason = match value.reason {
            MediaTrashSkipReason::Store(hold) => match hold {
                LocalMediaHold::Unsupported => R::Unsupported, LocalMediaHold::Ambiguous => R::Ambiguous,
                LocalMediaHold::Pending => R::Pending, LocalMediaHold::Changed => R::Changed, LocalMediaHold::Gone => R::Gone,
            },
            MediaTrashSkipReason::Referenced => R::Referenced, MediaTrashSkipReason::Static => R::Static,
            MediaTrashSkipReason::Latex => R::Latex, MediaTrashSkipReason::Dynamic => R::Dynamic,
            MediaTrashSkipReason::Attachment => R::Attachment,
        };
        Self { name: value.name.clone(), reason }
    }
}
/// No constructor: native callers cannot create authority from filenames.
#[derive(Debug, uniffi::Object)]
pub struct MediaReportEvidence { report: Arc<MediaReferenceReport> }
#[derive(Clone, Debug, uniffi::Record)]
pub struct MediaCheckReport {
    pub generation: u64, pub snapshot_seq: u64,
    pub missing: Vec<String>, pub unused: Vec<String>, pub held: Vec<MediaHeldFile>,
    pub uncertain_templates: bool, pub evidence: Arc<MediaReportEvidence>,
}
impl From<Arc<MediaReferenceReport>> for MediaCheckReport {
    fn from(report: Arc<MediaReferenceReport>) -> Self {
        Self { generation: report.generation, snapshot_seq: report.snapshot_seq, missing: report.missing.clone(),
            unused: report.unused.clone(), held: report.held.iter().map(Into::into).collect(),
            uncertain_templates: report.uncertain_templates, evidence: Arc::new(MediaReportEvidence { report }) }
    }
}
#[derive(Clone, Debug, uniffi::Record)]
pub struct MediaTrashSummary { pub entries: u64, pub bytes: u64 }
impl From<meguri_storage::media::TrashSummary> for MediaTrashSummary {
    fn from(value: meguri_storage::media::TrashSummary) -> Self { Self { entries: value.entries as u64, bytes: value.bytes } }
}
#[derive(Clone, Debug, uniffi::Enum)]
pub enum MediaMaintenanceValue {
    Inspected { report: MediaCheckReport },
    Trashed { names: Vec<String>, skipped: Vec<MediaHeldFile>, backup: Option<String>, cancelled: bool, failure: Option<CoreError>, summary: Option<MediaTrashSummary>, status_failure: Option<CoreError> },
    TrashStatus { summary: MediaTrashSummary },
    Restored { summary: MediaTrashSummary },
}
#[derive(uniffi::Object)]
pub struct MediaMaintenanceResult { value: Mutex<Option<Result<MediaMaintenanceValue, CoreError>>> }
#[uniffi::export]
impl MediaMaintenanceResult {
    pub fn outcome(&self) -> Result<Option<MediaMaintenanceValue>, CoreError> {
        callback::enter("MediaMaintenanceResult.outcome");
        self.value.lock().unwrap_or_else(PoisonError::into_inner).clone().transpose()
    }
}
#[derive(Clone, uniffi::Record)]
pub struct MediaMaintenanceJob { pub job: JobHandle, pub result: Arc<MediaMaintenanceResult> }
fn start(expected: u64, name: &str,
    work: impl FnOnce(&meguri_engine::media::MediaService, &jobs::JobContext) -> Result<MediaMaintenanceValue, CoreError> + Send + 'static,
) -> Result<MediaMaintenanceJob, CoreError> {
    // Capture this host now: a queued worker must never resolve a replacement host.
    let host = runtime::host()?;
    if runtime::engine()?.generation().0 != expected { return Err(CoreError::InvalidArgument { message: "stale media collection; check media again".into() }); }
    let result = Arc::new(MediaMaintenanceResult { value: Mutex::new(None) });
    let cell = result.clone();
    let job = jobs::start(name, expected, move |ctx| {
        let outcome = (|| {
            ctx.cancel.check()?;
            if runtime::engine()?.generation().0 != expected { return Err(CoreError::InvalidArgument { message: "stale media collection; check media again".into() }); }
            let media = host.media_for_generation(meguri_engine::Generation(expected))?;
            media.check_generation(expected)?;
            work(&media, ctx)
        })();
        let terminal = outcome.as_ref().map(|_| ()).map_err(Clone::clone);
        *cell.value.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
        terminal
    })?;
    Ok(MediaMaintenanceJob { job, result })
}
#[uniffi::export]
pub fn start_check_media(expected_generation: u64) -> Result<MediaMaintenanceJob, CoreError> {
    callback::enter("start_check_media");
    start(expected_generation, "check media", |media, ctx| Ok(MediaMaintenanceValue::Inspected {
        report: media.inspect_references(ctx.cancel.engine_token())?.into(),
    }))
}
#[uniffi::export]
pub fn start_trash_unused_media(expected_generation: u64, evidence: Arc<MediaReportEvidence>) -> Result<MediaMaintenanceJob, CoreError> {
    callback::enter("start_trash_unused_media");
    if evidence.report.generation != expected_generation { return Err(CoreError::InvalidArgument { message: "stale media report; check media again".into() }); }
    start(expected_generation, "trash unused media", move |media, ctx| {
        let value = media.trash_unused(&evidence.report, ctx.cancel.engine_token().clone())?;
        // Even a cancelled/partial move needs authoritative recoverable status.
        let (summary, status_failure) = match media.media_trash_status() {
            Ok(summary) => (Some(summary.into()), None),
            Err(error) => (None, Some(error.into())),
        };
        Ok(MediaMaintenanceValue::Trashed { names: value.trashed, skipped: value.skipped.iter().map(Into::into).collect(),
            backup: value.backup, cancelled: value.cancelled, failure: value.failure.map(Into::into), summary, status_failure })
    })
}
#[uniffi::export]
pub fn start_media_trash_status(expected_generation: u64) -> Result<MediaMaintenanceJob, CoreError> {
    callback::enter("start_media_trash_status");
    start(expected_generation, "media trash status", |media, _| Ok(MediaMaintenanceValue::TrashStatus { summary: media.media_trash_status()?.into() }))
}
#[uniffi::export]
pub fn start_restore_media_trash(expected_generation: u64) -> Result<MediaMaintenanceJob, CoreError> {
    callback::enter("start_restore_media_trash");
    start(expected_generation, "restore media trash", |media, _| Ok(MediaMaintenanceValue::Restored { summary: media.restore_media_trash()?.into() }))
}
