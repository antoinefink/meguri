use crate::undo::names::DELETE_NOTE;
use crate::{CancelToken, Collection, EngineError, OpResult, Precondition, ProgressSink, SessionId};
use meguri_model::{changes::OpSource, ids::NoteId};
use meguri_storage::{ReadRows, RowKey, StorageError, Table, WriteScope};
use std::{collections::HashSet, path::Path, sync::Arc};

/// `None` means no requested note exists: no op runs and history stays.
pub fn delete(
    collection: &Collection,
    ids: Vec<NoteId>,
    source: OpSource,
) -> Result<Option<OpResult<usize>>, EngineError> {
    delete_controlled(collection, ids, source, CancelToken::new(), ProgressSink::new())
}

pub fn delete_controlled(
    collection: &Collection,
    ids: Vec<NoteId>,
    source: OpSource,
    cancel: Arc<CancelToken>,
    progress: ProgressSink,
) -> Result<Option<OpResult<usize>>, EngineError> {
    delete_for(collection, ids, source, None, Arc::new(|_| Ok(())), cancel, progress)
}

/// What a caller checks in the deleting transaction, before anything is
/// written or logged; an error writes nothing.
pub(crate) type Admit = Arc<dyn Fn(&WriteScope<'_>) -> Result<(), EngineError> + Send + Sync>;

/// `sched/review-session` C13.1: the review's Delete Note names its session,
/// so the step is that session's; the review admits the call
/// (`ReviewService::delete_note`). Other hosts pass none. Only a note row
/// that changed since the plan is planned again: `admit`'s refusal is final.
pub(crate) fn delete_for(
    collection: &Collection,
    ids: Vec<NoteId>,
    source: OpSource,
    session: Option<SessionId>,
    admit: Admit,
    cancel: Arc<CancelToken>,
    progress: ProgressSink,
) -> Result<Option<OpResult<usize>>, EngineError> {
    for attempt in 0..=crate::executor::plan_commit::REPLANS {
        cancel.check()?;
        progress.set_phase(crate::ProgressPhase::Planning);
        let candidate = {
            let reader = collection.reader(meguri_storage::ReaderRole::Query)?;
            let mut candidate = None;
            for &id in &ids {
                cancel.check()?;
                if let Some(digest) = reader.row_digest(Table::Notes, &RowKey::Id(id.0))? {
                    candidate = Some((id, digest));
                    break;
                }
            }
            candidate
        };
        cancel.check()?;
        let Some((id, digest)) = candidate else { return Ok(None) };
        // A concurrent deletion must not turn this into a committed no-op
        // that clears redo (record-ops W3). Retry before any history effect.
        let mut spec = super::op_spec(DELETE_NOTE, source, ids.len())
            .cancel(cancel.clone())
            .progress(progress.clone())
            .precondition(Precondition::RowDigest {
                table: Table::Notes,
                key: RowKey::Id(id.0),
                digest: Some(digest),
            });
        if let Some(id) = session {
            spec = spec.session(id);
        }
        let path = collection.path().to_owned();
        let requested = ids.clone();
        let admit = Arc::clone(&admit);
        let run = move |context: &mut crate::OpContext<'_, '_>| {
            admit(context.scope())?;
            delete_in(context.scope(), &path, &requested)
        };
        match collection.run(spec, run) {
            Err(EngineError::Stale { table: Table::Notes, .. }) if attempt < crate::executor::plan_commit::REPLANS => continue,
            result => return result.map(Some),
        }
    }
    unreachable!("the final attempt returns its result")
}

pub fn delete_in(scope: &mut WriteScope<'_>, collection: &Path, ids: &[NoteId]) -> Result<usize, EngineError> {
    let mut seen = HashSet::new();
    let mut notes = Vec::new();
    for &id in ids {
        if seen.insert(id)
            && let Some(note) = scope.note(id)?
        {
            notes.push(note);
        }
    }
    super::deleted_log::append(collection, &notes)
        .map_err(|e| EngineError::Storage(StorageError::Io { detail: e.to_string() }))?;
    for note in &notes {
        scope.remove_note_and_cards(note.id)?;
    }
    Ok(notes.len())
}
