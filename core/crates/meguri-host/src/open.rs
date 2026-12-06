use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use meguri_engine::{
    Collection, DerivedHost, Engine, EngineConfig, EngineError, OpenConfig, Ports,
    jobs::registry::{OriginalHostLiveness, OriginalHostState},
    media::MediaService,
    ports::BackupService,
};
use meguri_model::clock::Clock;
use meguri_storage::paths::CollectionPaths;

use crate::{
    HostConfig,
    wiring::{self, MediaPort},
};

/// Process-owned providers. Engine configuration is fixed at construction;
/// opening supplies only the ordinary HostConfig platform inputs.
#[derive(Clone)]
pub struct ProcessCore {
    engine: Engine,
    queues: Arc<meguri_engine::sched::queue::QueueProvider>,
    review: Arc<meguri_engine::session::ReviewService>,
    names: Arc<meguri_engine::browse::NameIndexProvider>,
    counts: Arc<meguri_engine::browse::FilterCounts>,
    job_workers: usize,
    opened: Arc<Mutex<bool>>,
}

impl ProcessCore {
    /// V13 discovery owns the existing process/providers without opening or
    /// bootstrapping a collection. A file that appears must use ordinary open.
    pub fn prepare_cloud_connection(&self, config: HostConfig) -> Result<CoreHost, EngineError> {
        match config.collection_directory.join("collection.anki2").symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(meguri_storage::StorageError::from(error).into()),
            Ok(_) => {
                return Err(EngineError::Busy {
                    running_op: "existing collection requires open".into(),
                });
            }
        }
        self.prepare_host(config, false, true)
    }

    /// Explicit local creation prepares the same providers but never recovers
    /// a remote adoption before the creation boundary has checked its evidence.
    pub fn prepare_empty_collection(&self, config: HostConfig) -> Result<CoreHost, EngineError> {
        self.prepare_host(config, false, false)
    }

    pub fn new(config: EngineConfig) -> Result<Self, EngineError> {
        let job_workers = config.job_workers;
        let engine = Engine::new(config)?;
        let queues = Arc::new(meguri_engine::sched::queue::QueueProvider::default());
        let review = meguri_engine::session::ReviewService::new(&engine, queues.clone())?;
        Ok(Self {
            engine,
            queues,
            review,
            names: Arc::new(meguri_engine::browse::NameIndexProvider::new()),
            counts: Arc::new(meguri_engine::browse::FilterCounts::new()),
            job_workers,
            opened: Arc::new(Mutex::new(false)),
        })
    }
    /// Explicit recovery/import entry. Returns a live provider host even if
    /// opening the existing file failed; callers show engine.state(). No request
    /// is made here. Initial activation reuses these providers exactly once.
    pub fn open_for_manual_import(&self, config: HostConfig) -> Result<CoreHost, EngineError> {
        self.prepare_host(config, true, false)
    }
    fn prepare_host(&self, config: HostConfig, open_existing: bool, recover_initial: bool) -> Result<CoreHost, EngineError> {
        {
            let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
            if *opened || config.engine.job_workers != self.job_workers {
                return Err(EngineError::Busy {
                    running_op: "process collection".into(),
                });
            }
            *opened = true;
        }
        struct Reset<'a>(&'a ProcessCore, bool);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                if !self.1 {
                    *self.0.opened.lock().unwrap_or_else(PoisonError::into_inner) = false;
                }
            }
        }
        let mut reset = Reset(self, false);
        let (mut host, paths, options) = CoreHost::compose_on(self, config, open_existing || recover_initial)?;
        // Composition transfers the reservation to CoreHost, including its
        // failure cleanup. Once close releases it, Reset must not clear a
        // reservation already acquired by another caller.
        reset.1 = true;
        if options.retire_icloud_publication {
            let absence = match paths.collection().symlink_metadata() {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound =>
                    host.engine.reconcile_retired_icloud_absence_raw(&paths.collection(), &options),
                Err(error) => Err(meguri_storage::StorageError::from(error).into()),
                Ok(_) => Ok(()), // Existing files use ordinary locked open.
            };
            if let Err(error) = absence {
                host.close()?;
                return Err(error);
            }
        }
        // Active means host-owned lifecycle, including NoCollection/Failed.
        host.set_close_state(CloseState::Active);
        if !open_existing && let Some(runtime) = &host.cloud {
            let live = Arc::new(Mutex::new(true));
            runtime.attach_no_collection_identity_owner(
                Arc::downgrade(&live),
                host.engine.downgrade(),
                host.engine.generation(),
            );
            host.no_collection_identity_owner = Some(live);
            if recover_initial && let Err(error) = runtime.recover_initial_cloud_adoption(&host.engine, &host.initial_open) {
                host.close()?;
                return Err(EngineError::CollectionUnavailable {
                    reason: error.to_string(),
                });
            }
        }
        if open_existing && paths.collection().symlink_metadata().is_ok() {
            let _ = host.engine.open_raw(&paths.collection(), options);
        }
        Ok(host)
    }
    pub fn engine(&self) -> &Engine {
        &self.engine
    }
    pub fn review(&self) -> &meguri_engine::session::ReviewService {
        &self.review
    }
    pub fn open(&self, config: HostConfig) -> Result<CoreHost, EngineError> {
        let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        if *opened {
            return Err(EngineError::CollectionUnavailable {
                reason: "process collection is already open".into(),
            });
        }
        if config.engine.job_workers != self.job_workers {
            return Err(EngineError::InvalidArgument {
                message: "process engine configuration is fixed at construction".into(),
            });
        }
        *opened = true;
        drop(opened); // Host inputs can call Swift; never keep the ownership lock.
        struct Reservation<'a> {
            process: &'a ProcessCore,
            committed: bool,
        }
        impl Drop for Reservation<'_> {
            fn drop(&mut self) {
                if !self.committed {
                    *self.process.opened.lock().unwrap_or_else(PoisonError::into_inner) = false;
                }
            }
        }
        let mut reservation = Reservation {
            process: self,
            committed: false,
        };
        let host = CoreHost::open_on(self, config)?;
        reservation.committed = true;
        Ok(host)
    }
}

/// Preactivation failure returns Err. After activation, providers and ownership
/// travel with the typed outcome even when reopening/recovery reported failure.
pub struct InitialImportCompletion {
    pub host: CoreHost,
    pub outcome: Result<meguri_package::entry::Activation, meguri_package::entry::EntryError>,
}
impl ProcessCore {
    pub fn import_initial(
        &self,
        config: HostConfig,
        inspection: meguri_package::entry::EntryInspection,
        slot: &meguri_engine::SlotGuard,
        cancel: &Arc<meguri_engine::CancelToken>,
        progress: &meguri_engine::ProgressSink,
    ) -> Result<InitialImportCompletion, meguri_package::entry::EntryError> {
        use meguri_package::entry::EntryError;
        // Reserve without retaining a mutex across provider or platform work.
        {
            let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
            if *opened {
                return Err(EngineError::Busy {
                    running_op: "collection open".into(),
                }
                .into());
            }
            if config.engine.job_workers != self.job_workers {
                return Err(EngineError::InvalidArgument {
                    message: "process engine configuration is fixed at construction".into(),
                }
                .into());
            }
            *opened = true;
        }
        struct Reset<'a>(&'a ProcessCore, bool);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                if !self.1 {
                    *self.0.opened.lock().unwrap_or_else(PoisonError::into_inner) = false;
                }
            }
        }
        let mut reset = Reset(self, false);
        let paths = CollectionPaths::new(&config.collection_directory, &config.backups_directory)?;
        if paths.collection() != inspection.facts().destination {
            return Err(EntryError::StaleConfirmation);
        }
        let (host, _, options) = CoreHost::compose_on(self, config, true)?;
        let outcome = inspection.activate_initial(slot, options, cancel, progress);
        let activated = outcome.is_ok() || outcome.as_ref().is_err_and(|e| e.candidate_active());
        if !activated {
            // Prepared host cleanup never closes/waits for its own import job.
            host.close()?;
            return Err(outcome.expect_err("preactivation failure"));
        }
        host.set_close_state(CloseState::Active);
        reset.1 = true;
        Ok(InitialImportCompletion { host, outcome })
    }
}

#[derive(Clone, Copy)]
enum CloseState {
    Prepared,
    Active,
    Closing,
    Closed,
}

impl CloseState {
    fn compact(self) -> OriginalHostState {
        match self {
            Self::Prepared => OriginalHostState::Prepared,
            Self::Active => OriginalHostState::Active,
            Self::Closing => OriginalHostState::Closing,
            Self::Closed => OriginalHostState::Closed,
        }
    }
}

// Restores the canonical state and its same-Host mirror together on error or unwind.
struct RestoreCloseState<'a>(&'a CoreHost, bool);
impl Drop for RestoreCloseState<'_> {
    fn drop(&mut self) {
        let mut state = self.0.closed.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*state, CloseState::Closing) {
            self.0.set_close_state_locked(
                &mut state,
                if self.1 {
                    CloseState::Prepared
                } else {
                    CloseState::Active
                },
            );
        }
    }
}

#[path = "cloud_adoption.rs"]
mod cloud_adoption;

pub struct CoreHost {
    #[cfg(feature = "test-hooks")]
    pub(crate) fixture_transport: crate::provider::FixtureTransportCell,
    pub(crate) provider: Arc<meguri_sync::provider::Authority>,
    pub(crate) meguri_rounds: crate::provider_normal::RoundRegistry,
    pub(crate) cloud_policy: Option<meguri_sync::cloud::policy::Driver>,
    cloud: Option<Arc<meguri_sync::cloud::runtime::Runtime>>,
    pub(crate) manual_transfers: meguri_sync::oneway::ManualTransfers,
    pub(crate) manual_transfer_directory: PathBuf,
    pub(crate) setup_retest: Arc<crate::provider_setup::SetupRetest>,
    pub(crate) export: crate::collection_export::ExportInputs,
    process: ProcessCore,
    closed: Mutex<CloseState>,
    original_liveness: OriginalHostLiveness,
    no_collection_identity_owner: Option<Arc<Mutex<bool>>>,
    engine: Engine,
    derived: DerivedHost,
    /// The Stats graph engine: its column caches are a derived component.
    stats: Arc<meguri_stats::graphs::StatsCaches>,
    media: Arc<MediaPort>,
    clock: Arc<dyn Clock>,
    backup: Arc<dyn BackupService>,
    pub(crate) backup_inputs: meguri_package::entry::EntryInputs,
    // The same composition-time authority used by ordinary engine open.
    // Metadata publication must not resolve the caller's directory again.
    pub(crate) provider_collection_path: PathBuf,
    initial_open: OpenConfig,
    queues: Arc<meguri_engine::sched::queue::QueueProvider>,
    review: Arc<meguri_engine::session::ReviewService>,
    names: Arc<meguri_engine::browse::NameIndexProvider>,
    counts: Arc<meguri_engine::browse::FilterCounts>,
}

impl CoreHost {
    /// Runs only on the process job pool. Keep this exact Host, its providers,
    /// credentials and binding fences; no close/recompose or transfer occurs.
    pub fn create_empty(&self, job: &meguri_engine::JobContext) -> Result<(), EngineError> {
        fn lease<T>(lock: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, EngineError> {
            match lock.try_lock() {
                Ok(guard) => Ok(guard),
                Err(std::sync::TryLockError::Poisoned(error)) => Ok(error.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => Err(EngineError::Busy {
                    running_op: "new collection original host".into(),
                }),
            }
        }
        let identity = self.no_collection_identity_owner.as_ref().map(|owner| lease(owner)).transpose()?;
        let closed = lease(&self.closed)?;
        if !matches!(*closed, CloseState::Active) || identity.as_ref().is_some_and(|owner| !**owner) {
            return Err(EngineError::CollectionUnavailable { reason: "new collection host is closed".into() });
        }
        self.engine.create_empty_raw(&self.provider_collection_path, self.initial_open.clone(), || {
            job.cancel.check()?;
            // Missing collection SQL alone does not make old media/tracking
            // disposable. Reject these owners before ordinary open can touch them,
            // including builds with no configured cloud runtime.
            for name in ["collection.media", "collection.media.db", "meguri-media.db", "media.trash", "media.staging",
                meguri_sync::cloud::TRACKING_FILE] {
                for suffix in ["", "-wal", "-shm", "-journal"] {
                    match self.provider_collection_path.parent().expect("composed collection directory")
                        .join(format!("{name}{suffix}")).symlink_metadata() {
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => return Err(meguri_storage::StorageError::from(error).into()),
                        Ok(_) => return Err(EngineError::Busy { running_op: "new collection retained media or tracking".into() }),
                    }
                }
            }
            self.require_meguri_round_join()?;
            if self.review.active_session().is_some() {
                return Err(EngineError::SessionActive);
            }
            let provider = self.provider.snapshot()?;
            if provider.handoff.is_some() || provider.binding.is_some() || provider.legacy_binding_pending
                || provider.meguri_binding.is_some() || provider.meguri_bootstrap.is_some()
                || !self.manual_transfer_history().active().is_ok_and(|active| active.is_none())
                || self.engine.jobs().running().iter().any(|running| running.id != job.id)
            {
                return Err(EngineError::Busy { running_op: "new collection retained provider work".into() });
            }
            if let Some(runtime) = &self.cloud {
                runtime.require_empty_collection_creation()
                    .map_err(|_| EngineError::Busy { running_op: "iCloud original owner or recovery".into() })?;
            }
            Ok(())
        })?;
        Ok(())
    }

    fn set_close_state_locked(&self, state: &mut CloseState, next: CloseState) {
        *state = next;
        self.original_liveness.publish(next.compact());
    }

    fn set_close_state(&self, next: CloseState) {
        let mut state = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
        self.set_close_state_locked(&mut state, next);
    }

    /// Internal Rust authority for a capability already retaining this Host and
    /// its original collection. No current/successor Host is resolved at start.
    pub fn original_resource_authority(
        &self,
        collection: &Collection,
    ) -> meguri_engine::jobs::registry::OriginalResourceAuthority {
        self.engine
            .original_resource_authority(collection, self.original_liveness.clone())
    }

    #[cfg(feature = "test-hooks")]
    pub fn with_close_state_held_for_testing<T>(&self, body: impl FnOnce() -> T) -> T {
        let _state = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
        body()
    }

    /// Only local provider metadata runs under these original-owner gates.
    /// Match close's identity-owner -> close-state order, then try the engine
    /// lane; never wait for lifecycle cleanup while retaining Host ownership.
    /// The body must not reenter Host/engine controls or invoke host callbacks.
    pub(crate) fn publish_provider_metadata<T>(
        &self,
        generation: meguri_engine::Generation,
        publish: impl FnOnce(Option<meguri_engine::device_state::Publication>) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        fn lease<T>(lock: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, EngineError> {
            match lock.try_lock() {
                Ok(guard) => Ok(guard),
                Err(std::sync::TryLockError::Poisoned(error)) => Ok(error.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => Err(EngineError::Busy {
                    running_op: "provider metadata original host owner".into(),
                }),
            }
        }
        let identity_owner = self.no_collection_identity_owner.as_ref().map(|live| lease(live)).transpose()?;
        let closed = lease(&self.closed)?;
        if !matches!(*closed, CloseState::Active) || identity_owner.as_ref().is_some_and(|live| !**live) {
            return Err(EngineError::CollectionUnavailable { reason: "provider metadata original host closed".into() });
        }
        self.engine.with_provider_metadata_publication(generation, |open_path| {
            let path = &self.provider_collection_path;
            if let Some(open_path) = open_path {
                if open_path != path {
                    return Err(EngineError::CollectionUnavailable { reason: "provider metadata collection owner changed".into() });
                }
            } else {
                // NoCollection is not permission to bootstrap or ignore a file
                // that appeared after preparation. Ordinary open owns it.
                match path.symlink_metadata() {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(meguri_storage::StorageError::from(error).into()),
                    Ok(_) => return Err(EngineError::CollectionUnavailable { reason: "existing collection requires open".into() }),
                }
            }
            let publication = meguri_engine::device_state::DeviceState::for_collection(path).settled_publication()?;
            publish(publication)
        })
    }

    /// Local provider metadata under the caller's own current `OneWaySync`
    /// guard, retaining the original identity-owner and close-state leases.
    /// No callbacks, collection operations, network work or lifecycle re-entry
    /// may run inside `publish`.
    #[allow(dead_code)]
    pub(crate) fn publish_provider_metadata_for_slot<T>(
        &self,
        slot: &meguri_engine::SlotGuard,
        generation: meguri_engine::Generation,
        publish: impl FnOnce(Option<meguri_engine::device_state::Publication>) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        fn lease<T>(lock: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, EngineError> {
            match lock.try_lock() {
                Ok(guard) => Ok(guard),
                Err(std::sync::TryLockError::Poisoned(error)) => Ok(error.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => Err(EngineError::Busy {
                    running_op: "provider metadata original host owner".into(),
                }),
            }
        }
        let identity_owner = self.no_collection_identity_owner.as_ref().map(|live| lease(live)).transpose()?;
        let closed = lease(&self.closed)?;
        if !matches!(*closed, CloseState::Active) || identity_owner.as_ref().is_some_and(|live| !**live) {
            return Err(EngineError::CollectionUnavailable { reason: "provider metadata original host closed".into() });
        }
        self.engine.with_provider_metadata_publication_for_slot(slot, generation, |open_path| {
            let path = &self.provider_collection_path;
            if let Some(open_path) = open_path {
                if open_path != path {
                    return Err(EngineError::CollectionUnavailable { reason: "provider metadata collection owner changed".into() });
                }
            } else {
                // NoCollection is not permission to bootstrap or ignore a file
                // that appeared after preparation. Ordinary open owns it.
                match path.symlink_metadata() {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(meguri_storage::StorageError::from(error).into()),
                    Ok(_) => return Err(EngineError::CollectionUnavailable { reason: "existing collection requires open".into() }),
                }
            }
            let publication = meguri_engine::device_state::DeviceState::for_collection(path).settled_publication()?;
            publish(publication)
        })
    }

    /// Only the live confirmed no-file adoption may borrow its actual slot for
    /// Pause/Resume. Absence of that owner leaves the ordinary path in charge;
    /// a failed owner check never falls back to another publication authority.
    pub(crate) fn save_initial_adoption_pause(
        &self, generation: meguri_engine::Generation, settings: meguri_sync::provider::LegacySettings,
    ) -> Result<bool, EngineError> {
        let (Some(live), Some(runtime)) = (&self.no_collection_identity_owner, &self.cloud) else { return Ok(false); };
        fn lease<T>(lock: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, EngineError> {
            match lock.try_lock() {
                Ok(guard) => Ok(guard),
                Err(std::sync::TryLockError::Poisoned(error)) => Ok(error.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => Err(EngineError::Busy {
                    running_op: "initial adoption settings original host owner".into(),
                }),
            }
        }
        let identity = lease(live)?;
        let closed = lease(&self.closed)?;
        if !*identity || !matches!(*closed, CloseState::Active) {
            return Err(EngineError::CollectionUnavailable { reason: "initial adoption settings host closed".into() });
        }
        // identity -> close -> provider publication -> adoption/task -> State
        // (released) -> Engine control/state -> local sidecars/provider cache.
        // Engine control acquisition is nonblocking. Never reenter Runtime here.
        runtime.save_initial_adoption_pause(&self.engine, generation, live, &self.provider, settings, |slot, write| {
            self.engine.with_initial_adoption_metadata_publication(slot, generation, || {
                match self.provider_collection_path.symlink_metadata() {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(meguri_storage::StorageError::from(error).into()),
                    Ok(_) => return Err(EngineError::CollectionUnavailable { reason: "existing collection requires open".into() }),
                }
                let device = meguri_engine::device_state::DeviceState::for_collection(&self.provider_collection_path);
                if device.settled_publication()?.is_some() || device.publication_decision()?.is_some() {
                    return Err(EngineError::CollectionUnavailable { reason: "initial adoption publication changed".into() });
                }
                write()
            })
        })
    }

    pub(crate) fn media_space_provider(&self) -> &dyn meguri_storage::space::SpaceProvider {
        self.backup_inputs.space.as_ref()
    }
    pub(crate) fn provider_random(&self) -> &dyn meguri_model::rng::RandomSource {
        self.backup_inputs.random.as_ref()
    }

    pub fn open(config: HostConfig) -> Result<Self, EngineError> {
        ProcessCore::new(config.engine.clone())?.open(config)
    }

    fn open_on(process: &ProcessCore, config: HostConfig) -> Result<Self, EngineError> {
        let (host, paths, options) = Self::compose_on(process, config, true)?;
        let result = host.engine.open_raw(&paths.collection(), options);
        if let Err(error) = result {
            if let Err(cleanup) = host.close() {
                return Err(EngineError::Internal {
                    message: format!("open failed: {error}; provider cleanup failed: {cleanup}"),
                });
            }
            return Err(error);
        }
        host.set_close_state(CloseState::Active);
        host.refresh_provider_admission();
        // MP7: a structure save that a kill stopped before its commit left
        // its record with `scm <= ls`; nothing is pending for it.
        let _ = host.settle_meguri_structure_upload();
        Ok(host)
    }

    fn compose_on(
        process: &ProcessCore,
        mut config: HostConfig,
        read_startup_identity: bool,
    ) -> Result<(Self, CollectionPaths, OpenConfig), EngineError> {
        if config.application_scope && (config.cloud.is_some() || config.cloud_key_bytes.is_some()) {
            return Err(EngineError::InvalidArgument {
                message: "application host cannot supply retired cloud inputs".into(),
            });
        }
        wiring::validate()?;
        let paths = CollectionPaths::new(&config.collection_directory, &config.backups_directory)?;
        // A failed migration/load is retained as blocked network admission. It
        // must not prevent local collection open or repair.
        let retire_icloud = config.application_scope;
        let migration = if retire_icloud {
            Self::migrate_application_provider_configuration(
                &config.manual_transfer_directory, meguri_sync::provider::LegacyInput::Absent,
            )
        } else {
            // Internal callers may open offline before restoring cloud inputs.
            meguri_sync::provider::Authority::migrate(&config.manual_transfer_directory, None)
        };
        let provider = if retire_icloud {
            meguri_sync::provider::Authority::load_application(&config.manual_transfer_directory)
        } else {
            meguri_sync::provider::Authority::load(&config.manual_transfer_directory)
        };
        if migration.is_err() { provider.close_admission(); }
        if !meguri_sync::policy::TransferPolicy::new(&config.manual_transfer_directory)
            .active().is_ok_and(|active| active.is_none()) {
            provider.close_admission();
        }
        if let Some(inputs) = config.cloud.as_mut() {
            inputs.identity = Arc::new(crate::provider::AdmittedIdentity {
                original: inputs.identity.clone(), authority: provider.clone(),
            });
        }
        let engine = process.engine.clone();
        let cloud = config.cloud.clone().map(|inputs| {
            Arc::new(meguri_sync::cloud::runtime::Runtime::new(
                paths.directory.clone(),
                inputs,
            ))
        });
        let stats = Arc::new(meguri_stats::graphs::StatsCaches::new());
        let derived = DerivedHost::builder(&engine)
            .component(stats.component())
            .component(stats.history_component())
            .start()?;
        let media = Arc::new(MediaPort::new(config.clock.clone()));
        let queues = process.queues.clone();
        let review = process.review.clone();
        let names = process.names.clone();
        let counts = process.counts.clone();
        if let Some(cloud) = &cloud {
            cloud.attach_provider_authority(provider.clone());
            cloud.attach_sources(config.random.clone(), Arc::downgrade(&review));
            cloud.attach_adapter_clock(config.clock.clone());
            if let Some(keys) = &config.cloud_key_bytes {
                cloud.attach_key_bytes(keys.clone());
            }
        }
        let mut ports = derived
            .ports(Ports::new())
            .open_step(media.clone())
            .suspend_participant(media.clone())
            .observer(queues.clone())
            .generation_listener(queues.clone())
            .open_step(review.clone())
            .observer(review.clone())
            .generation_listener(review.clone())
            .suspend_participant(review.clone())
            .open_step(names.clone())
            .observer(names.clone())
            .generation_listener(names.clone())
            .open_step(counts.clone())
            .observer(counts.clone())
            .generation_listener(counts.clone());
        if let Some(cloud) = &cloud {
            ports = ports
                .cloud_publication_authority(cloud.clone())
                .open_step(cloud.clone())
                .observer(cloud.clone())
                .generation_listener(cloud.clone())
                .suspend_participant(cloud.clone());
        }
        if let Err(error) = wiring::validate_ports(&ports) {
            let media_cleanup = media.close_until(meguri_engine::monotonic::now() + Duration::from_secs(5));
            let derived_cleanup = derived.close();
            if media_cleanup.is_err() || derived_cleanup.is_err() {
                return Err(EngineError::Internal {
                    message: format!(
                        "port validation failed: {error}; cleanup: {media_cleanup:?}, {derived_cleanup:?}"
                    ),
                });
            }
            return Err(error);
        }
        let backup: Arc<dyn BackupService> = Arc::new(meguri_package::ForcedBackupProvider::new(
            engine.clone(),
            paths.collection(),
            paths.backups.clone(),
            config.clock.clone(),
            config.random.clone(),
            config.disk_space_provider.clone(),
        ));
        let export = crate::collection_export::ExportInputs::new(&config);
        let backup_inputs = config.entry_inputs();
        #[cfg(feature = "test-hooks")]
        let backup = config.test_backup.unwrap_or(backup);
        let mut options = OpenConfig::new(config.clock.clone(), config.random.clone())
            .ports(ports.backup_service(backup.clone()))
            .backups_directory(paths.backups.clone())
            .disk_space_provider(config.disk_space_provider.clone());
        options.publication_binding = config.publication_binding.clone();
        options.retire_icloud_publication = retire_icloud;
        // The platform provider is the sole current-account authority. Read it
        // before ownership/recovery, except for explicit local creation, which
        // requires no account. Runtime/tracking locks never span that read.
        let mut startup_identity_read_failed = false;
        options.startup_publication_binding = config.cloud.as_ref().filter(|_| read_startup_identity).map(|inputs| {
            use meguri_engine::device_state::AccountBinding;
            use meguri_sync::cloud::runtime::IdentityStatus;
            match inputs.identity.read_identity(&inputs.scope) {
                IdentityStatus::Available(account) => match String::from_utf8(account.0) {
                    Ok(account) if !account.is_empty() => AccountBinding::Connected {
                        account,
                        configuration: inputs.scope.container.as_str().to_owned(),
                        environment: match inputs.scope.environment {
                            meguri_sync::cloud::Environment::Development => "development",
                            meguri_sync::cloud::Environment::Production => "production",
                        }
                        .into(),
                    },
                    _ => AccountBinding::Unknown,
                },
                IdentityStatus::ReadFailed | IdentityStatus::TemporarilyUnavailable => {
                    startup_identity_read_failed = true;
                    AccountBinding::Unknown
                }
                _ => AccountBinding::Unknown,
            }
        });
        options.startup_identity_read_failed = startup_identity_read_failed;
        options.backup_entry_times = config.backup_entry_times.clone();
        options.maintenance_status = Some(Arc::new(MaintenanceStatusSource {
            backups: paths.backups.clone(),
        }));
        let setup_retest = Arc::new(crate::provider_setup::SetupRetest::default());
        let manual_transfers = meguri_sync::oneway::ManualTransfers::new(meguri_sync::oneway::TransferInputs {
            engine: engine.clone(),
            paths: paths.clone(),
            collection_directory: config.collection_directory.clone(),
            backups_directory: config.backups_directory.clone(),
            state_directory: config.manual_transfer_directory.clone(),
            clock: config.clock.clone(),
            random: config.random.clone(),
            space: config.disk_space_provider.clone(),
            backup: Arc::new(crate::provider_setup::RetestingBackup::new(backup.clone(), setup_retest.clone())),
            initial_open: options.clone(),
        });
        let cloud_policy = cloud
            .as_ref()
            .map(|runtime| meguri_sync::cloud::policy::Driver::new(runtime.clone(), config.clock.clone()));
        #[cfg(feature = "test-hooks")]
        let original_liveness = OriginalHostLiveness::default();
        let host = Self {
            #[cfg(feature = "test-hooks")]
            fixture_transport: crate::provider::FixtureTransportCell::new(
                paths.collection(), config.manual_transfer_directory.clone(),
                engine.downgrade(), original_liveness.clone(),
            ),
            meguri_rounds: Default::default(),
            provider,
            cloud_policy,
            cloud,
            manual_transfers,
            manual_transfer_directory: config.manual_transfer_directory.clone(),
            setup_retest,
            backup_inputs,
            provider_collection_path: paths.collection(),
            initial_open: options.clone(),
            export,
            process: process.clone(),
            closed: Mutex::new(CloseState::Prepared),
            #[cfg(feature = "test-hooks")]
            original_liveness,
            #[cfg(not(feature = "test-hooks"))]
            original_liveness: OriginalHostLiveness::default(),
            no_collection_identity_owner: None,
            engine,
            derived,
            stats,
            media,
            clock: config.clock,
            backup,
            queues,
            review,
            names,
            counts,
        };
        Ok((host, paths, options))
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }
    pub fn collection(&self) -> Result<Collection, EngineError> {
        self.engine.collection()
    }
    /// Admit a command from an existing UI scope to this Host, never to a
    /// successor collection. Check the live generation after leasing, since a
    /// Collection handle's generation alone is immutable.
    pub fn collection_for_generation(&self, expected: meguri_engine::Generation) -> Result<Collection, EngineError> {
        let collection = self.collection()?;
        let current = collection.generation();
        if current != expected {
            return Err(EngineError::StaleGeneration { planned: expected, current });
        }
        {
            let _lease = collection.reader(meguri_storage::ReaderRole::Query)?;
            let current = self.cloud_connection_generation()?;
            if current != expected {
                return Err(EngineError::StaleGeneration { planned: expected, current });
            }
            if !self.original_resource_authority(&collection).is_live() {
                return Err(EngineError::CollectionUnavailable {
                    reason: "command's original host closed".into(),
                });
            }
        }
        Ok(collection)
    }
    /// The staging directory, clock, randomness and space an import session
    /// of this host's collection uses (`package/apkg-import` I2, I15).
    pub fn deck_package_context(&self) -> meguri_package::apkg::ApkgContext {
        meguri_package::apkg::ApkgContext {
            collection_directory: self.provider_collection_path.parent().expect("composed collection directory").to_owned(),
            clock: self.clock.clone(),
            random: self.initial_open.random.clone(),
            space: self.initial_open.disk_space_provider.clone(),
        }
    }
    pub(crate) fn meguri_round_sources(&self) -> (Arc<dyn Clock>, Arc<dyn meguri_model::rng::RandomSource>) {
        (self.clock.clone(), self.initial_open.random.clone())
    }
    /// Sync remains unavailable until whole-binding reconciliation and the
    /// guarded root/send/ack integration land.
    #[cfg(feature = "test-hooks")]
    pub fn cloud_fixture_sources(&self) -> (Arc<dyn Clock>, Arc<dyn meguri_model::rng::RandomSource>) {
        (self.clock.clone(), self.initial_open.random.clone())
    }

    pub fn cloud_runtime(&self) -> Option<&Arc<meguri_sync::cloud::runtime::Runtime>> {
        self.cloud.as_ref()
    }

    /// Ordinary incoming transport and native callers share the production
    /// Runtime's durable queue and engine operation path.
    pub fn receive_cloud_collection_records(
        &self,
        instance: &str,
        records: &[meguri_sync::cloud::workflow::Saved],
        timeout: Duration,
    ) -> Result<usize, meguri_sync::cloud::runtime::RuntimeError> {
        let runtime = self
            .cloud
            .as_ref()
            .ok_or(meguri_sync::cloud::runtime::RuntimeError::IdentityUnverified)?;
        runtime.receive_collection_records(instance, records)?;
        runtime.drain_incoming(&self.collection()?, timeout)
    }

    pub fn apply_cloud_incoming(&self, timeout: Duration) -> Result<usize, meguri_sync::cloud::runtime::RuntimeError> {
        let runtime = self
            .cloud
            .as_ref()
            .ok_or(meguri_sync::cloud::runtime::RuntimeError::IdentityUnverified)?;
        runtime.require_provider_collection_admission()?;
        runtime.drain_incoming(&self.collection()?, timeout)
    }
    /// Reach one bounded native apply, moving past parked work without receiving again.
    pub fn apply_native_cloud_incoming(
        &self,
        sdk: &str,
        timeout: Duration,
    ) -> Result<meguri_sync::cloud::incoming::IncomingDisposition, meguri_sync::cloud::runtime::RuntimeError> {
        let runtime = self
            .cloud
            .as_ref()
            .ok_or(meguri_sync::cloud::runtime::RuntimeError::IdentityUnverified)?;
        runtime.drain_native_incoming(&self.collection()?, sdk, timeout)
    }
    pub fn derived(&self) -> &DerivedHost {
        &self.derived
    }
    /// The Stats graph engine (`stats/graphs-common`): requests, the
    /// column caches and their release.
    pub fn stats(&self) -> &meguri_stats::graphs::StatsCaches {
        &self.stats
    }
    pub fn media(&self) -> Result<MediaService, EngineError> {
        self.media_for_collection(&self.collection()?)
    }
    /// Keep a queued media job on the original collection, even across a
    /// replacement between admission and opening the media service.
    pub fn media_for_generation(&self, expected: meguri_engine::Generation) -> Result<MediaService, EngineError> {
        self.media_for_collection(&self.collection_for_generation(expected)?)
    }
    fn media_for_collection(&self, collection: &Collection) -> Result<MediaService, EngineError> {
        let media = MediaService::open(collection, self.clock.clone())?;
        if let Some(runtime) = &self.cloud {
            let consumer: Arc<dyn meguri_engine::media::MediaFeedConsumer> = runtime.clone();
            media.set_feed_consumer(Arc::downgrade(&consumer));
        }
        Ok(media)
    }
    pub fn queues(&self) -> &meguri_engine::sched::queue::QueueProvider {
        &self.queues
    }

    /// The name index suggestions read (`search/editing-services` D6.7).
    pub fn names(&self) -> &meguri_engine::browse::NameIndexProvider {
        &self.names
    }

    /// Browse's filter counts and their cache (`search/filter-tokens`
    /// T12.4).
    pub fn filter_counts(&self) -> &meguri_engine::browse::FilterCounts {
        &self.counts
    }

    pub fn review(&self) -> &meguri_engine::session::ReviewService {
        &self.review
    }

    pub fn restore_backup(
        &self,
        name: &str,
        cancel: &Arc<meguri_engine::CancelToken>,
        progress: &meguri_engine::ProgressSink,
    ) -> Result<meguri_package::restore::RestoredBackup, meguri_package::restore::RestoreError> {
        let outcome = meguri_package::restore::restore_backup(
            &self.engine,
            &self.backup_inputs,
            self.initial_open.clone(),
            self.backup.as_ref(),
            name,
            cancel,
            progress,
        );
        // A failed return can still have activated the backup. Retire the old
        // provider admission in that case too; a preactivation refusal keeps it.
        let activated = outcome.is_ok() || outcome.as_ref().is_err_and(|error| error.candidate_active());
        if activated && self.provider.snapshot().is_ok_and(|doc| doc.selection == meguri_sync::provider::Selection::Meguri) {
            self.refresh_provider_admission();
        }
        outcome
    }

    pub fn backup(&self) -> Arc<dyn BackupService> {
        self.backup.clone()
    }

    pub fn close(&self) -> Result<(), EngineError> {
        // Identity provider calls hold no lease. Only begin/result/apply hold
        // this original Host lease, so close never waits for a platform read.
        let identity_owner = self
            .no_collection_identity_owner
            .as_ref()
            .map(|live| live.lock().unwrap_or_else(PoisonError::into_inner));
        let prepared = {
            let mut closed = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
            match *closed {
                CloseState::Closed => return Ok(()),
                CloseState::Closing => {
                    return Err(EngineError::Busy {
                        running_op: "collection close".into(),
                    });
                }
                CloseState::Active => {
                    self.set_close_state_locked(&mut closed, CloseState::Closing);
                    false
                }
                CloseState::Prepared => {
                    self.set_close_state_locked(&mut closed, CloseState::Closing);
                    true
                }
            }
        };
        let _restore = RestoreCloseState(self, prepared);
        // Publish Closing under the original identity lease, then release it:
        // an already running initial-adoption reply needs it to finish. The
        // engine closes registry admission and drains before we reacquire.
        drop(identity_owner);
        let identity_owner = std::cell::RefCell::new(None);
        self.review.try_close_host(
            || {
                if !prepared {
                    self.engine.close_with_host_cleanup(|collection| {
                        *identity_owner.borrow_mut() = self
                            .no_collection_identity_owner
                            .as_ref()
                            .map(|live| live.lock().unwrap_or_else(PoisonError::into_inner));
                        // A retained startup row has no live adoption slot. Keep
                        // that recovery evidence while closing the host normally.
                        if self.engine.slot_holder() == Some(meguri_engine::LongOp::CloudAdopt)
                            && let Some(runtime) = &self.cloud
                            && let Some(op) = runtime.adoption_op_for_host_close(&self.engine).map_err(|_| {
                                EngineError::CollectionUnavailable {
                                    reason: "cloud recovery close failed".into(),
                                }
                            })?
                        {
                            runtime
                                .cancel_cloud_adoption_for_host_close(op.id, &self.engine, collection.as_ref())
                                .map_err(|_| EngineError::Busy {
                                    running_op: "cloud adoption".into(),
                                })?;
                        }
                        Ok(())
                    })?;
                } else {
                    *identity_owner.borrow_mut() = self
                        .no_collection_identity_owner
                        .as_ref()
                        .map(|live| live.lock().unwrap_or_else(PoisonError::into_inner));
                }
                self.media
                    .close_until(meguri_engine::monotonic::now() + Duration::from_secs(5))?;
                self.derived.close()?;
                Ok(())
            },
            || {
                if let Some(live) = identity_owner.borrow_mut().as_mut() {
                    **live = false;
                }
                self.set_close_state(CloseState::Closed);
                *self.process.opened.lock().unwrap_or_else(PoisonError::into_inner) = false;
            },
        )
    }
}

impl Drop for CoreHost {
    fn drop(&mut self) {
        if let Err(error) = self.close() {
            tracing::warn!(%error, "closing the core host");
        }
    }
}

/// Read-only adapters; reuse B7's typed listing without changing backup policy.
struct MaintenanceStatusSource {
    backups: std::path::PathBuf,
}
impl meguri_engine::maintenance::status::StatusProvider for MaintenanceStatusSource {
    fn media_sizes(&self, collection: &std::path::Path) -> Result<(u64, u64), EngineError> {
        meguri_storage::media::recorded_sizes(collection).map_err(Into::into)
    }
    fn restore_available(&self) -> Result<bool, EngineError> {
        use meguri_package::backup::{listing, naming::BackupKind};
        Ok(listing::list(&self.backups)
            .map_err(meguri_storage::StorageError::from)?
            .iter()
            .any(|entry| matches!(entry.kind, BackupKind::Backup | BackupKind::ServerCopy)))
    }
}

#[cfg(test)]
mod resource_liveness_tests {
    use super::*;
    use meguri_engine::jobs::registry::ResourceMode;
    use meguri_model::{
        clock::{StepClock, UtcOffset},
        rng::SeededRandom,
    };
    use std::sync::mpsc;

    fn config_for_prepared(root: &std::path::Path) -> HostConfig {
        let collection = root.join("collection");
        let backups = root.join("backups");
        std::fs::create_dir_all(&collection).unwrap();
        std::fs::create_dir_all(&backups).unwrap();
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../conformance/fixtures/storage/schema-18.anki2"),
            collection.join("collection.anki2"),
        )
        .unwrap();
        HostConfig::new(
            collection,
            backups,
            root.join("widget"),
            Arc::new(StepClock::new(1_894_701_600_000, UtcOffset::UTC, "UTC")),
            Arc::new(SeededRandom::new(37)),
            Arc::new(meguri_storage::space::StatvfsSpace),
        )
    }

    #[test]
    fn failed_application_retirement_stays_closed_across_compose_and_refresh_until_retry() {
        use meguri_model::faultpoint::{self, Fault};
        use meguri_sync::provider::{Authority, LegacyInput, LegacySettings, ProviderDocument, Selection};
        for (selection, destination, remove) in [
            (Selection::ICloud, None, false),
            (Selection::ICloud, Some(Selection::Meguri), false),
            (Selection::ICloud, Some(Selection::Meguri), true),
            (Selection::Meguri, Some(Selection::ICloud), false),
            (Selection::Meguri, Some(Selection::ICloud), true),
        ] {
            let root = tempfile::tempdir().unwrap();
            let mut config = config_for_prepared(root.path()).for_application();
            config.manual_transfer_directory = root.path().join("installation");
            assert!(config.cloud.is_none());
            std::fs::create_dir_all(&config.manual_transfer_directory).unwrap();
            let path = config.manual_transfer_directory.join("provider.json");
            let mut raw = serde_json::to_value(ProviderDocument::migration(LegacySettings {
                enabled: true, paused: false, automatic: false, media: true,
            })).unwrap();
            raw["selection"] = serde_json::json!(selection);
            raw["meguri"] = serde_json::json!({"reference":"synthetic-retained", "revision":1,
                "endpoint":"https://sync.example.test/"});
            raw["future"] = serde_json::json!({"retained":true});
            if let Some(destination) = destination {
                raw["handoff"] = serde_json::json!({"old":selection,"destination":destination,"binding":null,
                    "publication":null,"generation":1,"revision":1,"remove_credentials":remove});
            }
            let bytes = serde_json::to_vec_pretty(&raw).unwrap();
            std::fs::write(&path, &bytes).unwrap();
            let historical = Authority::load(&config.manual_transfer_directory).snapshot().unwrap();
            let process = ProcessCore::new(config.engine.clone()).unwrap();
            // Inject only composition's provider write, then open the local
            // collection normally so collection-sidecar writes can succeed.
            faultpoint::arm("storage.sidecar.before_save", Fault::IoError(std::io::ErrorKind::PermissionDenied));
            let composed = CoreHost::compose_on(&process, config.clone(), true);
            faultpoint::disarm("storage.sidecar.before_save");
            let (host, paths, options) = composed.unwrap();
            let authority = host.provider_authority().clone();
            assert!(authority.network_blocked());
            let failure = authority.snapshot().unwrap_err();
            host.engine.open_raw(&paths.collection(), options).unwrap();
            host.set_close_state(CloseState::Active);
            let generation = host.collection().unwrap().generation();
            for _ in 0..3 {
                host.refresh_provider_admission();
                assert!(authority.network_blocked());
                assert_eq!(authority.snapshot().unwrap_err(), failure);
                assert!(!authority.permits_icloud_account_read());
                assert!(authority.begin_discovery().is_err());
                assert!(host.cloud_runtime().is_none());
                assert!(host.collection().unwrap().reader(meguri_storage::ReaderRole::Query).is_ok());
                assert_eq!(std::fs::read(&path).unwrap(), bytes);
            }
            meguri_engine::decks::add(&host.collection().unwrap(), "Local study during retirement".into()).unwrap();
            // Scope rejection must not let an ordinary metadata write expose
            // the unchanged retired record either.
            assert!(authority.save_settings(historical.settings).is_err());
            host.refresh_provider_admission();
            assert!(authority.network_blocked() && authority.snapshot().is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            CoreHost::migrate_application_provider_configuration(&config.manual_transfer_directory, LegacyInput::Absent).unwrap();
            host.refresh_provider_admission();
            assert!(Arc::ptr_eq(&authority, host.provider_authority()));
            assert!(!authority.network_blocked());
            let document = authority.snapshot().unwrap();
            assert_eq!(document.selection, Selection::LocalOnly);
            assert!(document.handoff.is_none() && document.binding.is_none());
            assert!(!document.settings.enabled && !document.permits_meguri_transfer());
            assert_eq!(document.meguri.is_none(), remove);
            assert!(!authority.permits_icloud_account_read());
            assert_eq!(host.collection().unwrap().generation(), generation);
            let after: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(after["retiredICloud"], raw);
            assert_eq!(after["future"], raw["future"]);
            host.close().unwrap();
        }
    }

    fn sample_locked(host: &CoreHost, collection: &Collection, expected: ResourceMode) {
        let closed = host.closed.lock().unwrap();
        let (sent, result) = mpsc::channel();
        // Hold canonical close state throughout registration and sampling.
        // Unlock before the scoped thread is joined, including on timeout,
        // so this witness can report an unexpected dependency on that lock.
        std::thread::scope(|scope| {
            let start = scope.spawn(|| {
                host.engine.jobs().start_original_resource(
                    "mirror while host locked",
                    host.original_resource_authority(collection),
                    move |_, mut authority| {
                        sent.send(authority.recheck()).unwrap();
                        Ok(())
                    },
                );
            });
            let sampled = result.recv_timeout(Duration::from_secs(5));
            drop(closed);
            start.join().unwrap();
            assert_eq!(sampled.unwrap(), expected);
        });
    }

    #[test]
    fn resource_jobs_no_collection_successor_close_drains_registered_work_and_busy_tail() {
        for busy_tail in [false, true] {
            let first_root = tempfile::tempdir().unwrap();
            let first_config = config_for_prepared(first_root.path());
            let process = ProcessCore::new(first_config.engine.clone()).unwrap();
            let first = process.open(first_config).unwrap();
            first.close().unwrap();
            let next_root = tempfile::tempdir().unwrap();
            let next_config = config_for_prepared(next_root.path());
            std::fs::remove_file(next_config.collection_directory.join("collection.anki2")).unwrap();
            let next = process.prepare_cloud_connection(next_config).unwrap();
            assert!(matches!(
                next.engine.state(),
                meguri_engine::LifecycleState::NoCollection
            ));
            assert!(matches!(*next.closed.lock().unwrap(), CloseState::Active));
            let (entered, ready) = mpsc::channel();
            let (release, wait) = mpsc::channel();
            if busy_tail {
                next.engine.jobs().hold_next_busy_tail_for_testing(entered, wait);
                next.engine
                    .jobs()
                    .start("connection busy tail", next.engine.generation(), None, |_| Ok(()));
            } else {
                next.engine
                    .jobs()
                    .start("ordinary connection work", next.engine.generation(), None, move |_| {
                        entered.send(()).unwrap();
                        let _ = wait.recv_timeout(Duration::from_secs(10));
                        Ok(())
                    });
            }
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(next.engine.jobs().running().is_empty(), busy_tail);
            assert!(!next.engine.threads().busy_threads().is_empty());
            std::thread::scope(|scope| {
                let (sent, closed) = mpsc::channel();
                let host = &next;
                let close = scope.spawn(move || {
                    let result = host.close();
                    sent.send(result).unwrap();
                });
                let early = closed.recv_timeout(Duration::from_millis(40));
                let still_open = !matches!(*next.closed.lock().unwrap(), CloseState::Closed);
                // Release the worker before assertions or the scoped join.
                drop(release);
                close.join().unwrap();
                assert!(matches!(early, Err(mpsc::RecvTimeoutError::Timeout)));
                assert!(still_open);
                closed.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            });
            assert!(matches!(*next.closed.lock().unwrap(), CloseState::Closed));
        }
    }

    #[test]
    fn resource_jobs_reopen_initializer_keeps_old_collection_sealed_during_open_and_failure() {
        let root = tempfile::tempdir().unwrap();
        let config = config_for_prepared(root.path());
        let path = config.collection_directory.join("collection.anki2");
        let process = ProcessCore::new(config.engine.clone()).unwrap();
        let host = process.open(config).unwrap();
        let original = host.engine.collection().unwrap();
        sample_locked(&host, &original, ResourceMode::Full);
        host.engine.close().unwrap();
        assert_eq!(original.generation(), host.engine.generation());
        assert!(matches!(*host.closed.lock().unwrap(), CloseState::Active));
        sample_locked(&host, &original, ResourceMode::DisposalOnly);
        let (entered, ready) = mpsc::channel();
        let (release, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let mut options = host.initial_open.clone();
        options.initializers.register(move |connection| {
            entered.send(()).unwrap();
            let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(10));
            connection.execute_batch("SELECT missing_resource_reopen_initializer()")
        });
        std::thread::scope(|scope| {
            let opening = scope.spawn(|| host.engine.open_raw(&path, options));
            // Keep all assertions after release and join, including barrier failure.
            let reached = ready.recv_timeout(Duration::from_secs(5));
            let state = host.engine.state();
            let generation = host.engine.generation();
            let (sent, mode) = mpsc::channel();
            let job = host.engine.jobs().start_original_resource(
                "old resource during initializer",
                host.original_resource_authority(&original),
                move |_, mut authority| {
                    sent.send(authority.recheck()).unwrap();
                    Ok(())
                },
            );
            let sampled = mode.recv_timeout(Duration::from_secs(5));
            drop(release);
            let failed = opening.join().unwrap();
            reached.unwrap();
            assert!(matches!(state, meguri_engine::LifecycleState::Opening));
            assert_eq!(generation, original.generation());
            assert_eq!(sampled.unwrap(), ResourceMode::DisposalOnly);
            assert!(!job.cancel.is_cancelled());
            assert!(matches!(
                failed,
                Err(EngineError::Open(meguri_storage::OpenError::ConnectionInit { .. }))
            ));
        });
        assert!(matches!(
            host.engine.state(),
            meguri_engine::LifecycleState::Failed { .. }
        ));
        assert_eq!(host.engine.generation(), original.generation());
        sample_locked(&host, &original, ResourceMode::DisposalOnly);
        let current = host.engine.open_raw(&path, host.initial_open.clone()).unwrap();
        sample_locked(&host, &original, ResourceMode::DisposalOnly);
        sample_locked(&host, &current, ResourceMode::Full);
        host.close().unwrap();
    }

    #[test]
    fn resource_jobs_host_mirror_covers_prepared_activation_closing_closed_and_failed_close_restore() {
        let root = tempfile::tempdir().unwrap();
        let config = config_for_prepared(root.path());
        let process = ProcessCore::new(config.engine.clone()).unwrap();
        let (host, paths, options) = CoreHost::compose_on(&process, config, true).unwrap();
        let collection = host.engine.open_raw(&paths.collection(), options).unwrap();
        sample_locked(&host, &collection, ResourceMode::DisposalOnly);
        // Use the same canonical transition helper as all activation paths.
        host.set_close_state(CloseState::Active);
        sample_locked(&host, &collection, ResourceMode::Full);
        // A real close failure restores Active. A handoff slot refuses before
        // engine teardown, so it neither advances generation nor releases stores.
        let slot = host.engine.reserve_collection_export_handoff().unwrap();
        assert!(host.close().is_err());
        sample_locked(&host, &collection, ResourceMode::Full);
        drop(slot);
        host.set_close_state(CloseState::Closing);
        sample_locked(&host, &collection, ResourceMode::DisposalOnly);
        host.set_close_state(CloseState::Active);
        host.close().unwrap();
        sample_locked(&host, &collection, ResourceMode::DisposalOnly);
        // The exact production close guard also restores Prepared on unwind.
        let prepared_root = tempfile::tempdir().unwrap();
        let prepared_config = config_for_prepared(prepared_root.path());
        let prepared_process = ProcessCore::new(prepared_config.engine.clone()).unwrap();
        let (prepared, paths, options) = CoreHost::compose_on(&prepared_process, prepared_config, true).unwrap();
        let prepared_collection = prepared.engine.open_raw(&paths.collection(), options).unwrap();
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _restore = RestoreCloseState(&prepared, true);
            prepared.set_close_state(CloseState::Closing);
            sample_locked(&prepared, &prepared_collection, ResourceMode::DisposalOnly);
            panic!("prepared close unwind");
        }));
        assert!(unwound.is_err());
        assert!(matches!(*prepared.closed.lock().unwrap(), CloseState::Prepared));
        sample_locked(&prepared, &prepared_collection, ResourceMode::DisposalOnly);
        // This fixture deliberately opened through raw engine while Prepared;
        // restore the ordinary ownership boundary before dropping the Host.
        prepared.set_close_state(CloseState::Active);
        prepared.close().unwrap();
    }
}
