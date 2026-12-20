//! MP4/MP6.3: reuse only this service's verified, active export evidence.
use super::*;

/// Private capability: an independent package inode, verified against the
/// active operation before cancellation can remove its published server copy.
pub(super) struct RetainedServerCopy {
    directory: tempfile::TempDir,
    operation: Operation,
}
impl RetainedServerCopy {
    fn package(&self) -> PathBuf {
        self.directory.path().join("server.colpkg")
    }
    pub(super) fn matches(&self, access: &TransferAccess, job: &Job, remote: &RemoteFacts) -> bool {
        self.operation.account == access.account
            && self.operation.configured_endpoint == access.configured.as_str()
            && self.operation.target_endpoint == job.base().as_str()
            && self.operation.remote.as_ref() == Some(remote)
    }
    pub(super) fn stage(&self, service: &ManualTransfers, stage: &ReplacementStage, cancel: &CancelToken) -> Result<()> {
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
        let inspected = meguri_package::inspect_collection_package(&self.package(), &context).map_err(|error| {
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
    /// Switch the exact active collection-and-media export preview to a normal
    /// import preview. No caller path or caller-issued integrity proof is used.
    /// Copying runs on the transfer worker while Flight and the lifecycle slot
    /// exclude discard/replacement. `discarded` runs after policy cancellation,
    /// with the independent snapshot still owned here.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_setup_import_identified(
        &self,
        slot: &SlotGuard,
        access: TransferAccess,
        export: Preview,
        progress: &ProgressSink,
        identify: impl FnOnce(&OperationId),
        discarded: impl FnOnce(&Operation),
    ) -> Result<Preview> {
        let _flight = Flight::acquire()?;
        let op = &export.operation;
        self.eligibility(slot, Direction::Import)?;
        self.check_layout()?;
        self.access(op, &access)?;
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
        let cancel = &access.options.cancel;
        cancel.check()?;
        self.same_local(op, self.inputs.engine.collection().ok().as_ref())?;
        let retained = match &op.server_copy {
            Some(copy) if copy.kind == CopyKind::VerifiedPackage
                && copy.served_facts.as_ref().zip(op.remote.as_ref())
                    .is_some_and(|(served, remote)| same_served(served, remote).is_ok()) => {
                if !files::valid_name(&copy.artifact.name) {
                    return Err(TransferError::Artifact);
                }
                self.preflight(Direction::Import, Some(copy.artifact.identity.length))?;
                let directory = meguri_storage::leftovers::staging_directory(&self.inputs.paths.directory)?;
                let retained = RetainedServerCopy { directory, operation: op.clone() };
                files::snapshot(
                    &self.inputs.paths.backups.join(&copy.artifact.name),
                    &retained.package(),
                    &copy.artifact.identity,
                    cancel,
                )?;
                Some(retained)
            }
            // Legacy packages have no served facts. Raw/unverified copies and
            // missing evidence follow the existing Download integrity path.
            _ => None,
        };
        cancel.check()?;
        self.same_local(op, self.inputs.engine.collection().ok().as_ref())?;
        if self.policy.active()?.as_ref() != Some(op) {
            return Err(TransferError::Stale(Boundary::LocalChanged));
        }
        let cancelled = self.cancel_prepared_inner(&op.id, false)?;
        discarded(&cancelled);
        self.prepare_identified_inner(
            slot, access, Direction::Import, Scope::CollectionAndMedia, progress, identify, retained,
        )
    }
}
