//! MP4/MP6.3: reuse only this service's verified, active export evidence.
use super::*;

/// Single-use source opened from the exact active preview. No caller path or
/// integrity proof enters this capability; the worker verifies copied bytes.
pub(super) struct RetainedServerCopy {
    source: fs::File,
    operation: Operation,
}
impl RetainedServerCopy {
    pub(super) fn matches(&self, access: &TransferAccess, job: &Job, remote: &RemoteFacts) -> bool {
        self.operation.account == access.account
            && self.operation.configured_endpoint == access.configured.as_str()
            && self.operation.target_endpoint == job.base().as_str()
            && self.operation.remote.as_ref() == Some(remote)
    }
    pub(super) fn stage(&mut self, service: &ManualTransfers, stage: &ReplacementStage, cancel: &CancelToken) -> Result<()> {
        let expected = &self.operation.server_copy.as_ref().ok_or(TransferError::Artifact)?.artifact.identity;
        service.preflight(Direction::Import, Some(expected.length))?;
        let directory = meguri_storage::leftovers::staging_directory(&service.inputs.paths.directory)?;
        let package = directory.path().join("server.colpkg");
        files::snapshot_open(&mut self.source, &package, expected, cancel)?;
        let cancelled = || cancel.is_cancelled();
        let context = meguri_package::CollectionPackageInspectContext {
            collection_directory: &service.inputs.paths.directory,
            live_collection_size: file_size(&service.live())?,
            reserved_space_bytes: 0,
            clock: service.inputs.clock.as_ref(),
            random: service.inputs.random.as_ref(),
            space: service.inputs.space.as_ref(),
            is_cancelled: &cancelled,
        };
        let inspected = meguri_package::inspect_collection_package(&package, &context).map_err(|error| {
            use meguri_package::CollectionPackageInspectError as Error;
            match error {
                Error::Cancelled => TransferError::Cancelled,
                Error::DiskFull => TransferError::DiskFull { needed: None, available: None },
                Error::InsufficientSpace { needed, available } => TransferError::DiskFull {
                    needed: Some(needed), available: Some(available),
                },
                _ => TransferError::Artifact,
            }
        })?;
        // This is a collection-only server package. No package media is applied.
        if inspected.media_count() != 0 {
            return Err(TransferError::Artifact);
        }
        let source = inspected.collection_path();
        let expected = files::identity(&source)?;
        service.preflight(Direction::Import, Some(expected.length))?;
        files::snapshot(&source, &stage.path(), &expected, cancel)?;
        fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o600))?;
        Ok(())
    }
}
impl ManualTransfers {
    /// Attach reuse evidence only from this service's exact active setup export.
    /// Offline: opens the published package without copying or hashing it. The
    /// ordinary import worker owns all expensive work after host discard gates.
    pub fn retain_setup_server_copy(&self, access: &mut TransferAccess, export: &Preview) -> Result<()> {
        let _flight = Flight::acquire()?;
        let op = &export.operation;
        self.check_layout()?;
        self.access(op, access)?;
        if self.policy.active()?.as_ref() != Some(op)
            || op.phase != Phase::Preview
            || op.direction != Direction::Export
            || op.scope != Scope::CollectionAndMedia
            || op.acceptance != Acceptance::NotSent
            || export.confirmation.id != op.id
            || export.confirmation.revision != op.revision
            || export.confirmation.recovery
        {
            return Err(TransferError::Stale(Boundary::LocalChanged));
        }
        access.options.cancel.check()?;
        let source = match &op.server_copy {
            Some(copy) if copy.kind == CopyKind::VerifiedPackage
                && copy.served_facts.as_ref().zip(op.remote.as_ref())
                    .is_some_and(|(served, remote)| same_served(served, remote).is_ok()) => {
                if !files::valid_name(&copy.artifact.name) {
                    return Err(TransferError::Artifact);
                }
                Some(RetainedServerCopy {
                    source: files::open_source(&self.inputs.paths.backups.join(&copy.artifact.name), &copy.artifact.identity)?,
                    operation: op.clone(),
                })
            }
            // Legacy/raw packages follow the ordinary Download integrity path.
            _ => None,
        };
        access.setup_export = Some(op.clone());
        access.retained = source;
        Ok(())
    }
}
