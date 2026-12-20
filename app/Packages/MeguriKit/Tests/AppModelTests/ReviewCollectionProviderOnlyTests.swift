@testable import CoreBridge
import Instrumentation
import Synchronization
import Foundation
import HeatmapKit
import Testing
@testable import AppModel

/// Off and Meguri Sync use the local provider owner in every build.
extension ReviewCollectionStartupTests {
    private actor ProviderOnlyCredentials: MeguriProviderCredentialStore {
        private var value: MeguriProviderCredentials?
        private(set) var savedCount = 0
        private(set) var loadedCount = 0
        func load(connection: MeguriProviderConnection) -> MeguriProviderCredentials? {
            loadedCount += 1
            return value
        }
        func save(_ credentials: MeguriProviderCredentials) { value = credentials; savedCount += 1 }
        func delete(connection: MeguriProviderConnection) throws { value = nil }
    }
    @MainActor private final class ProviderOnlyApp {
        let owner: ReviewCollection
        var sync: SyncCoordinator { owner.sync }
        init(root: URL, suite: String, store: any MeguriProviderCredentialStore) {
            var configuration = LaunchConfiguration()
            configuration.collectionLocation = AppModel.CollectionLocation(directory: root)
            configuration.timeZone = TimeZone(secondsFromGMT: 0)
            let sync = SyncCoordinator(directory: root,
                defaults: UserDefaults(suiteName: suite), meguriCredentialStore: store)
            owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), sync: sync,
                providerDirectory: root.appending(path: "synthetic-installation", directoryHint: .isDirectory))
            owner.makeReviewSurface = { _ in ReviewCoordinatorTests.Surface() }
            owner.studyPreparation.runsUnprompted = false
        }
    }
    private func withProviderOnlyInstallation(_ body: @MainActor (URL, String, ProviderOnlyCredentials) async throws -> Void) async throws {
        let files = FileManager.default
        let temporary = try #require(realpath(files.temporaryDirectory.path, nil))
        defer { free(temporary) }
        let root = URL(filePath: String(cString: temporary)).appending(path: "synthetic-provider-only-\(UUID().uuidString)")
        try files.createDirectory(at: root.appending(path: "synthetic-installation"), withIntermediateDirectories: true)
        defer { try? files.removeItem(at: root) }
        let suite = "synthetic-provider-only-\(UUID().uuidString)"
        defer { UserDefaults.standard.removePersistentDomain(forName: suite) }
        try await body(root, suite, ProviderOnlyCredentials())
    }

    private nonisolated struct StructureSignal: Sendable {
        private let events = AsyncStream<Void>.makeStream()
        func signal() { events.continuation.yield(()) }
        func wait() async { for await _ in events.stream { return } }
    }

    private nonisolated final class StructureMediaGate: Sendable {
        let entered = StructureSignal()
        private let released = StructureSignal()
        private let cancellation = Mutex(false)
        var cancelled: Bool { cancellation.withLock { $0 } }
        func release() { released.signal() }
        func hold() async -> Bool {
            await withTaskCancellationHandler {
                entered.signal()
                await released.wait()
                return !Task.isCancelled
            } onCancel: {
                self.cancellation.withLock { $0 = true }
                self.release()
            }
        }
    }

    /// Script only MP7's native result. Register the work on the real retained
    /// round so retiring the connection really cancels these media phases.
    private actor ReplacementStructureJobs: MeguriStructureJobService {
        let preparation = StructureMediaGate(), media = StructureMediaGate()
        let round: CoreMeguriRoundService
        let publish: @MainActor @Sendable () -> Void
        private(set) var pending: Bool
        private(set) var pendingReads = 0
        private(set) var removals: [NotetypeRemoval] = []
        private(set) var uploads = 0
        private(set) var mediaComplete = false
        init(round: CoreMeguriRoundService, pending: Bool = false, publish: @escaping @MainActor @Sendable () -> Void) {
            self.round = round; self.pending = pending; self.publish = publish
        }
        func saveNotetypeStructure(_ draft: NotetypeStructureDraft, reachable: Bool,
                                   onStage: @escaping @Sendable (MeguriStructureStage, AsyncStream<CoreProgress>?) -> Void)
            async throws -> MeguriStructureOutcome { .refused(.notReady) }
        func removeNotetypeStructure(_ request: NotetypeRemoval, reachable: Bool,
                                     onStage: @escaping @Sendable (MeguriStructureStage, AsyncStream<CoreProgress>?) -> Void)
            async throws -> MeguriStructureOutcome {
            removals.append(request)
            return try await perform(onStage)
        }
        func uploadNotetypeStructure(onStage: @escaping @Sendable (MeguriStructureStage, AsyncStream<CoreProgress>?) -> Void)
            async throws -> MeguriStructureOutcome {
            uploads += 1
            return try await perform(onStage)
        }
        private func perform(_ onStage: @escaping @Sendable (MeguriStructureStage, AsyncStream<CoreProgress>?) -> Void)
            async throws -> MeguriStructureOutcome {
            let preparation = preparation, media = media, publish = publish
            let drains = await round.drains
            let outcome: MeguriStructureOutcome = try await round.owned(since: drains, busy: .refused(.busy)) {
                // Accepted collection upload: replacement precedes both media phases.
                await publish()
                onStage(.mediaPrepare, nil)
                guard await preparation.hold() else { return .saved(.uploaded(mediaComplete: false)) }
                onStage(.media, nil)
                return .saved(.uploaded(mediaComplete: await media.hold()))
            }
            pending = false
            if case .saved(.uploaded(let complete)) = outcome { mediaComplete = complete }
            return outcome
        }
        func structureUploadPending() async throws -> Bool { pendingReads += 1; return pending }
    }

    private func withStructureReplacementOwner(_ body: @MainActor (ProviderOnlyApp, ProviderOnlyCredentials,
        MeguriProviderConnectionOwner, CoreMeguriRoundService) async throws -> Void) async throws {
        try await withProviderOnlyInstallation { root, suite, store in
            let app = ProviderOnlyApp(root: root, suite: suite, store: store)
            do {
                await app.owner.start(); await app.owner.startEmpty()
                try #require(app.owner.state == .ready)
                try #require(await app.owner.changeSyncService(to: .meguri, from: app.sync.providerState?.selection) == .changed)
                await app.sync.waitForInputs(); await app.sync.waitForMeguriAction()
                let connection = try await app.sync.meguriConnection()
                try await connection.configure(endpoint: "https://structure-replacement.synthetic.example/")
                let configuredMeguri = try await CoreProviderService.attached().configuredMeguri()
                let configured = try #require(configuredMeguri)
                await store.save(.init(connection: configured.connection, username: "synthetic", hostKey: "synthetic"))
                app.sync.loadMeguriConnection(); await app.sync.waitForMeguriAction()
                let round = try await connection.roundService()
                try await body(app, store, connection, round)
                try #require(await app.owner.close())
            } catch { _ = await app.owner.close(); throw error }
        }
    }

    @Test(.timeLimit(.minutes(1)), arguments: [UInt64(0), 2], [false, true])
    func replacementJoinsRemovalMediaThenReloadsOnlyTheLatestSuccessor(notes: UInt64, superseded: Bool) async throws {
        try await withStructureReplacementOwner { (app, store, connection, round) async throws -> Void in
            let sync = app.sync, next = sync.generation + 1, joined = StructureSignal()
            let jobs = ReplacementStructureJobs(round: round) { sync.collectionReplaced(next) }
            sync.stageMeguriStructureForTests(jobs)
            sync.meguriStructureReplacementWillJoin = { joined.signal() }
            defer {
                sync.meguriStructureReplacementWillJoin = nil; sync.meguriStructureJobsOverride = nil
                jobs.preparation.release(); jobs.media.release()
            }
            let loads = await store.loadedCount
            let request = NotetypeRemoval(notetypeId: 7, confirmedNotes: notes, confirmedCards: notes,
                                          expectedGeneration: sync.generation)
            let removal = Task { try await sync.removeNotetypeStructure(request, reachable: true) { _, _, _ in } }
            await joined.wait(); await jobs.preparation.entered.wait()
            #expect(sync.meguriBusy && !jobs.preparation.cancelled)
            let retainedRound = try await connection.roundService()
            #expect(retainedRound === round)
            #expect(await store.loadedCount == loads)
            if superseded { sync.collectionReplaced(next + 1) }
            jobs.preparation.release()
            await jobs.media.entered.wait()
            #expect(sync.meguriBusy && !jobs.media.cancelled)
            #expect(await jobs.pendingReads == 0)
            jobs.media.release()
            let removalOutcome = try await removal.value
            #expect(removalOutcome == .saved(uploaded: true))
            await sync.waitForReplacement(); await sync.waitForMeguriAction()
            #expect(await jobs.mediaComplete)
            #expect(await jobs.removals == [request])
            // Completion must not read the retired provider; only the successor
            // reload reads pending state. No native binding was fabricated here.
            #expect(await jobs.pendingReads == 1)
            // ProviderService.load reads credentials once; this signed-in,
            // unbound owner's pendingPreparation checks them a second time.
            #expect(await store.loadedCount == loads + 2)
            let successorConnection = try await sync.meguriConnection()
            #expect(successorConnection !== connection)
            #expect(sync.generation == next + (superseded ? 1 : 0))
            #expect(sync.meguriEndpoint == "https://structure-replacement.synthetic.example/")
            #expect(!sync.meguriBusy && sync.meguriStructureStage == nil && sync.noteTypeSyncState != .busy)
            #expect(sync.meguriLastError == nil && !sync.operationFailed)
        }
    }

    nonisolated enum StructureReplacementStop: CaseIterable, Sendable { case background, drain, close, quit }

    @Test(.timeLimit(.minutes(1)), arguments: StructureReplacementStop.allCases, [false, true])
    func leavingCancelsMP7BeforeJoiningReplacement(stop: StructureReplacementStop, transferringMedia: Bool) async throws {
        try await withStructureReplacementOwner { (app, store, connection, round) async throws -> Void in
            let sync = app.sync, next = sync.generation + 1, joined = StructureSignal()
            let standalone = stop == .close || stop == .quit
            let jobs = ReplacementStructureJobs(round: round, pending: standalone) {
                if standalone {
                    // This creates the production activation-completion join
                    // that close must pass even without a Note Types owner.
                    app.owner.receive(CoreEvent(seq: 1, generation: next, kind: .collectionReplaced(generation: next)))
                } else { sync.collectionReplaced(next) }
            }
            sync.stageMeguriStructureForTests(jobs)
            await sync.refreshMeguriStructurePending()
            sync.meguriStructureReplacementWillJoin = { joined.signal() }
            defer {
                sync.meguriStructureReplacementWillJoin = nil; sync.meguriStructureJobsOverride = nil
                jobs.preparation.release(); jobs.media.release()
            }
            let loads = await store.loadedCount, pendingReads = await jobs.pendingReads
            let operation: Task<Void, Never>
            if standalone { operation = try #require(sync.uploadNotetypeStructure()) }
            else {
                operation = Task {
                    _ = try? await sync.removeNotetypeStructure(.init(notetypeId: 7, confirmedNotes: 0, confirmedCards: 0,
                        expectedGeneration: next - 1), reachable: true) { _, _, _ in }
                }
            }
            await joined.wait(); await jobs.preparation.entered.wait()
            if transferringMedia {
                jobs.preparation.release()
                await jobs.media.entered.wait()
            }
            let stopped: Bool
            switch stop {
            case .background: stopped = await sync.backgroundAfterLocalFlush(deadlineMilliseconds: 0)
            case .drain: stopped = await sync.cancelAndDrain()
            case .close: stopped = await app.owner.close()
            case .quit: stopped = await app.owner.closeForQuit()
            }
            #expect(stopped)
            await operation.value
            await sync.waitForReplacement(); await sync.waitForMeguriAction()
            #expect(transferringMedia ? jobs.media.cancelled : jobs.preparation.cancelled)
            #expect(!(await jobs.mediaComplete))
            #expect(await jobs.uploads == (standalone ? 1 : 0))
            #expect(!sync.meguriBusy && sync.meguriStructureStage == nil)
            if stop == .background {
                // Background joins replacement before suspending. The offline
                // load must publish readiness before that suspension, and a
                // foreground return must retain the rehydrated successor.
                // ProviderService.load and unbound pendingPreparation each
                // read credentials once; foreground must add no further reads.
                #expect(await store.loadedCount == loads + 2)
                #expect(await jobs.pendingReads == pendingReads + 1)
                await sync.foregroundAfterLocalResume()
                await sync.waitForMeguriAction()
                let successorConnection = try await sync.meguriConnection()
                #expect(successorConnection !== connection)
                #expect(await store.loadedCount == loads + 2)
                #expect(await jobs.pendingReads == pendingReads + 1)
                #expect(sync.meguriEndpoint == "https://structure-replacement.synthetic.example/")
                #expect(sync.generation == next && sync.meguriLastError == nil && !sync.operationFailed)
            }
        }
    }

    @Test(.timeLimit(.minutes(2))) func firstLaunchSelectsMeguriSyncAndReachesSignIn() async throws {
        try await withProviderOnlyInstallation { root, suite, store in
            let app = ProviderOnlyApp(root: root, suite: suite, store: store)
            do {
                let calls = Mutex<[BridgeCall]>([])
                try await MaintenanceCallObservation.$capture.withValue({ value in calls.withLock { $0.append(value) } }) {
                    // First launch ever: no collection file, nothing selected.
                    await app.owner.start()
                    try #require(app.owner.state == .noFile && app.owner.lifecycle == .noCollection)
                    try #require((app.sync.providerState?.selection ?? .localOnly) == .localOnly)
                    #expect(app.sync.setupState == .prepared && !app.sync.operationFailed)
                    // The Service control: Off to Meguri Sync.
                    let chosen = await app.owner.changeSyncService(to: .meguri, from: app.sync.providerState?.selection)
                    #expect(chosen == .changed, "\(String(describing: app.sync.serviceChangeFailure))")
                    await app.sync.waitForInputs(); await app.sync.waitForMeguriAction()
                    let sync = app.sync
                    try #require(sync.providerState?.selection == .meguri && sync.providerState?.phase == .setupRequired)
                    #expect(sync.serviceChangeFailure == nil && sync.meguriSignInAttached && !sync.operationFailed)
                    #expect(sync.setupState == .attached)

                    #expect(try await CoreProviderService.attached().refresh().selection == .meguri)
                    // Sign In reaches the real configured login. A username the
                    // core refuses before any request keeps the test off the network.
                    let endpoint = "https://provider-only.synthetic.example/"
                    app.owner.signInMeguri(endpoint: endpoint, username: "?", password: "synthetic-unused-password")
                    await app.owner.waitForMeguriSignInPreparation()
                    await sync.waitForMeguriAction()
                    #expect(app.sync === sync && !app.owner.meguriSignInPreparing && !sync.meguriBusy)
                    #expect(sync.meguriSignInErrorKey == "sync.meguri.error.credentials")
                    #expect(calls.withLock { $0.filter { $0 == .providerConfigureMeguri }.count } == 1)
                    #expect(calls.withLock { $0.filter { $0 == .providerStartLogin }.count } == 1)
                    #expect(try await CoreProviderService.attached().configuredMeguri()?.connection.endpoint == endpoint)
                    #expect(await store.savedCount == 0)
                    // Selecting a service created no collection, and Start Empty still works.
                    #expect(try await CoreCollectionService().lifecycle() == .noCollection)
                    #expect(!FileManager.default.fileExists(atPath: app.owner.configuration.collectionLocation.collectionFile.path))
                    try #require(app.owner.canStartEmpty)
                    let previousConnection = try await sync.meguriConnection()
                    let previousLoads = await store.loadedCount
                    await app.owner.startEmpty()
                    try #require(app.owner.state == .ready, "\(app.owner.error ?? "Creation did not become ready")")
                    await app.sync.waitForInputs(); await app.sync.waitForReplacement(); await app.sync.waitForMeguriAction()
                    #expect(app.sync.providerState?.selection == .meguri && app.sync.meguriSignInAttached && !app.sync.operationFailed)
                    #expect(app.sync.generation == app.owner.generation)
                    // Collection creation replaces the provider owner. Its
                    // selected connection must reload once after that drain.
                    #expect(app.sync === sync)
                    #expect(try await sync.meguriConnection() !== previousConnection)
                    #expect(await store.loadedCount == previousLoads + 1)
                    #expect(sync.meguriEndpoint == endpoint && !sync.meguriBusy)
                }
                try #require(await app.owner.close())
            } catch { _ = await app.owner.close(); throw error }

            // The next launch: the stored selection, an existing collection.
            let relaunched = ProviderOnlyApp(root: root, suite: suite, store: store)
            do {
                await relaunched.owner.start()
                try #require(relaunched.owner.state == .ready, "\(relaunched.owner.error ?? "Open did not become ready")")
                await relaunched.sync.waitForInputs(); await relaunched.sync.waitForMeguriAction()
                let later = relaunched.sync
                #expect(later.providerState?.selection == .meguri && later.meguriSignInAttached && !later.operationFailed)
                #expect(later.setupState == .attached)
                #expect(later.meguriEndpoint == "https://provider-only.synthetic.example/")
                // A background and foreground cycle leaves the owner attached and quiet.
                relaunched.owner.setForeground(false); await relaunched.owner.waitForLifecycle()
                relaunched.owner.setForeground(true); await relaunched.owner.waitForLifecycle()
                await later.waitForInputs()
                #expect(relaunched.sync === later && later.meguriSignInAttached && !later.operationFailed)
                #expect(relaunched.owner.state == .ready)
                // Back to Off, as the confirmation sheet asks for it.
                #expect(await relaunched.owner.changeSyncService(to: .localOnly, from: .meguri) == .changed)
                #expect(relaunched.sync.providerState?.selection == .localOnly && relaunched.sync.serviceChangeFailure == nil)
                #expect(relaunched.owner.state == .ready && relaunched.owner.error == nil)
                // Quit with a collection open: the provider-only owner must not hold it.
                try #require(await relaunched.owner.closeForQuit())
            } catch { _ = await relaunched.owner.close(); throw error }
        }
    }

    #if os(macOS)
    @Test(.timeLimit(.minutes(1))) func quitWaitsForPendingWidgetPublicationBeforeClosingCollection() async throws {
        try await withBackgroundSuspendOwner { owner, _ in
            let service = WidgetActivityPublisherTests.FakeService()
            let sleeper = WidgetActivityPublisherTests.Sleeper()
            let file = owner.configuration.collectionLocation.directory.appending(path: WidgetActivitySnapshot.fileName)
            var reloads = 0
            let publisher = WidgetActivityPublisher(service: service, file: file, firstWeekday: { 1 },
                sleep: { _ in try await sleeper.sleep() }, reload: { reloads += 1 })
            owner.widgetActivity = publisher
            await publisher.flushNow()
            let before = try Data(contentsOf: file)
            service.set(value: 8)
            service.hold()
            defer { service.release() }
            // Still inside the quiet period when quit starts; only closeForQuit
            // may flush this change, and the synthetic read cannot finish yet.
            publisher.sessionEnded()
            var finished = false
            let quit = Task { let closed = await owner.closeForQuit(); finished = true; return closed }
            await service.reads(atLeast: 2)
            #expect(!finished)
            #expect(try await CoreCollectionService().lifecycle() == .ready(generation: owner.generation))
            #expect(try Data(contentsOf: file) == before)
            #expect(reloads == 1)
            service.release()
            #expect(await quit.value)
            #expect(service.reads == 2 && reloads == 2)
            #expect(WidgetActivitySnapshot.decode(try Data(contentsOf: file))?.counts.first == 8)
            #expect(try await CoreCollectionService().lifecycle() == .noCollection)
        }
    }
    #endif

    @Test(arguments: ["derived-store", "thread registry"], [false, true])
    func finalSuspendDeadlineResumesWithoutReplacingUIError(phase: String, existingError: Bool) async throws {
        try await withBackgroundSuspendOwner { owner, _ in
            if existingError {
                owner.finalBackgroundSuspend = { (_: UInt32) async throws(BridgeError) -> SuspendOutcome in
                    throw .unavailable(reason: "Synthetic unrelated suspend failure")
                }
                owner.setForeground(false); await owner.waitForLifecycle()
                try #require(owner.error?.contains("Synthetic unrelated suspend failure") == true)
                owner.setForeground(true); await owner.waitForLifecycle()
            }
            let previousError = owner.error
            var calls = 0
            owner.finalBackgroundSuspend = { (timeout: UInt32) async throws(BridgeError) -> SuspendOutcome in
                calls += 1
                // Exercise real teardown and recovery; inject only the final diagnostic.
                _ = try await CoreCollectionService().suspend(timeoutMilliseconds: timeout)
                throw .suspendDeadline(phase: phase)
            }
            owner.setForeground(false); await owner.waitForLifecycle()
            #expect(calls == 1)
            #expect(owner.error == previousError)
            owner.setForeground(true); await owner.waitForLifecycle()
            #expect(owner.error == previousError)
            #expect(owner.foreground && !owner.resuming)
            let deck = try await CoreDeckService().addDeck(name: "After deadline \(phase)")
            #expect(deck.id > 0)
        }
    }

    enum BackgroundSuspendBudget: CaseIterable { case unknown, laterEstimate, exhaustedEstimate, remaining, clamped }

    @Test(arguments: BackgroundSuspendBudget.allCases)
    func finalSuspendUsesDefaultOrRemainingWallBudgetAfterFlush(budget: BackgroundSuspendBudget) async throws {
        try await withBackgroundSuspendOwner { owner, backend in
            let deadline: Int64? = switch budget {
            case .unknown, .laterEstimate, .exhaustedEstimate: nil
            case .remaining: Int64(Date().timeIntervalSince1970 * 1_000) + 60_000
            case .clamped: Int64.max
            }
            var flushed = false
            owner.didFlushLocally = { flushed = true; backend.events.append("local-flush") }
            var calls = 0
            var samples = 0
            owner.finalBackgroundSuspend = { (timeout: UInt32) async throws(BridgeError) -> SuspendOutcome in
                calls += 1
                #expect(flushed)
                #expect(backend.events.contains("background"))
                if let deadline {
                    if budget == .clamped { #expect(timeout == UInt32(Int32.max)) }
                    else {
                        let remaining = Double(deadline) - Date().timeIntervalSince1970 * 1_000
                        #expect(timeout > 1_500)
                        #expect(abs(Double(timeout) - remaining) < 250)
                        #expect(timeout <= 60_000)
                    }
                } else if budget == .laterEstimate {
                    #expect(timeout == 30_000)
                } else {
                    #expect(timeout == 1_500)
                }
                return try await CoreCollectionService().suspend(timeoutMilliseconds: timeout)
            }
            let lease = owner.beginBackgroundTask(deadlineMilliseconds: deadline, currentBudgetMilliseconds: {
                samples += 1
                #expect(flushed)
                #expect(backend.events.contains("background"))
                switch budget {
                case .laterEstimate: return 30_000
                case .exhaustedEstimate: return 0
                default: return nil
                }
            })
            try #require(lease != nil)
            await owner.waitForLifecycle()
            #expect(samples == (deadline == nil ? 1 : 0))
            #expect(calls == (budget == .exhaustedEstimate ? 0 : 1) && owner.error == nil)
            owner.setForeground(true); await owner.waitForLifecycle()
            #expect(owner.error == nil && !owner.resuming)
            #expect(try await CoreDeckService().addDeck(name: "After budgeted suspend").id > 0)
        }
    }

    enum BackgroundSuspendSkip: CaseIterable { case past, expired, foreground, superseded }

    @Test(arguments: BackgroundSuspendSkip.allCases)
    func finalSuspendSkipsInvalidLeaseAfterLocalFlush(reason: BackgroundSuspendSkip) async throws {
        try await withBackgroundSuspendOwner { owner, backend in
            var calls = 0
            var flushes = 0
            var token: UInt64?
            let deadline = Int64(Date().timeIntervalSince1970 * 1_000) + 60_000
            owner.finalBackgroundSuspend = { (timeout: UInt32) async throws(BridgeError) -> SuspendOutcome in
                calls += 1
                return try await CoreCollectionService().suspend(timeoutMilliseconds: timeout)
            }
            owner.didFlushLocally = {
                flushes += 1
                // Only the first transition changes activity; its successor has its own flush.
                owner.didFlushLocally = nil
                switch reason {
                case .expired: if let token { owner.backgroundTaskExpired(token) }
                case .foreground: owner.setForeground(true)
                case .superseded:
                    owner.setForeground(true)
                    _ = owner.beginBackgroundTask(deadlineMilliseconds: 1)
                case .past: break
                }
            }
            token = try #require(owner.beginBackgroundTask(deadlineMilliseconds:
                reason == .past ? 1 : deadline))
            // A callback may queue a foreground/successor transition. Join that too.
            await owner.waitForLifecycle(); await owner.waitForLifecycle()
            #expect(flushes == 1)
            #expect(calls == 0 && owner.error == nil)
            #expect(backend.events.contains("background"))
            owner.setForeground(true); await owner.waitForLifecycle()
            #expect(owner.error == nil && !owner.resuming)
            #expect(try await CoreDeckService().addDeck(name: "After skipped suspend").id > 0)
        }
    }

    @Test func directBackgroundAfterUnknownExpiredLeaseUsesDefaultBudget() async throws {
        try await withBackgroundSuspendOwner { owner, backend in
            var timeouts: [UInt32] = []
            var token: UInt64?
            owner.didFlushLocally = {
                owner.didFlushLocally = nil
                if let token { owner.backgroundTaskExpired(token) }
            }
            owner.finalBackgroundSuspend = { (timeout: UInt32) async throws(BridgeError) -> SuspendOutcome in
                timeouts.append(timeout)
                return try await CoreCollectionService().suspend(timeoutMilliseconds: timeout)
            }
            token = try #require(owner.beginBackgroundTask(deadlineMilliseconds: nil))
            await owner.waitForLifecycle()
            #expect(timeouts.isEmpty)
            #expect(backend.events.contains("background"))
            owner.setForeground(true); await owner.waitForLifecycle()
            owner.setForeground(false); await owner.waitForLifecycle()
            #expect(timeouts == [1_500])
            owner.setForeground(true); await owner.waitForLifecycle()
            #expect(owner.error == nil)
            #expect(try await CoreDeckService().addDeck(name: "After direct suspend").id > 0)
        }
    }

    /// These tests extend the serialized real-Core startup suite. Each owner is closed
    /// before its synthetic directory (and sibling backups) are removed, even on failure.
    private func withBackgroundSuspendOwner(
        _ body: (ReviewCollection, SyncOwnerFake) async throws -> Void
    ) async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        let directory = root.appending(path: "collection")
        try files.createDirectory(at: directory, withIntermediateDirectories: true)
        let source = try #require(Bundle.module.url(forResource: "schema-18", withExtension: "anki2"))
        try files.copyItem(at: source, to: directory.appending(path: "collection.anki2"))
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: directory)
        // Deliberately far from wall time: OS budgets must not use the study clock.
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        configuration.timeZone = TimeZone(secondsFromGMT: 0)
        let backend = SyncOwnerFake()
        let sync = SyncCoordinator(bootstrap: {}, makeBackend: { backend }, defaults: nil)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), sync: sync,
            providerDirectory: root.appending(path: "synthetic-installation"))
        do {
            await owner.start()
            try #require(owner.state == .ready)
            await sync.waitForInputs()
            try await body(owner, backend)
            #expect(await owner.close())
        } catch { _ = await owner.close(); throw error }
    }
}
