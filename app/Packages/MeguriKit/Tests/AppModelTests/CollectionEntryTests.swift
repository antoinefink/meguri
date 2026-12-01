import CardRendering
import Foundation
import Synchronization
import Testing
@testable import CoreBridge
@testable import AppModel

// These tests share the production host with the existing serialized startup
// suite. No launch hook creates the destination; it is absent at start().
extension ReviewCollectionStartupTests {
    @Test(.timeLimit(.minutes(1))) func deliveredCollectionCopyIsReleasedAfterRealHostCompletion() async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        try files.createDirectory(at: root, withIntermediateDirectories: true)
        let fixture = try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg"))
        let original = root.appending(path: "original.colpkg")
        let delivered = root.appending(path: "delivered.colpkg")
        try files.copyItem(at: fixture, to: original)
        try files.copyItem(at: original, to: delivered)
        let bytes = try Data(contentsOf: original)
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: root.appending(path: "Collection"))
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
            providerDirectory: root.appending(path: "synthetic-installation"))
        defer { owner.startupStep = nil }
        await owner.start()
        do {
            try #require(owner.state == .noFile)
            let entry = owner.entry
            var releases = 0, dismissals = 0
            // Capture and deliver the sheet change during awaited host setup,
            // as RootView does. This does not exercise a physical Files delivery.
            owner.startupStep = { step in
                guard step == "recordLoaded" else { return }
                dismissals += 1
                #expect(owner.navigation.sheet == nil && entry.stage == .applyingPackage)
                #expect(releases == 0 && entry.selectedFileName == delivered.lastPathComponent)
                #expect((try? Data(contentsOf: delivered)) == bytes)
                entry.presentationChanged()
                #expect(releases == 0)
                #expect((try? Data(contentsOf: delivered)) == bytes)
            }
            owner.intake.receive([delivered], release: {
                releases += 1
                do { try files.removeItem(at: delivered) }
                catch { Issue.record(error) }
            })
            let deadline = ContinuousClock.now + .seconds(5)
            while entry.preview == nil && entry.stage != .refused && owner.intake.message == nil,
                  ContinuousClock.now < deadline { await Task.yield() }
            try #require(entry.preview != nil, "\(entry.message ?? String(describing: owner.intake.message))")
            #expect(owner.navigation.sheet == .collectionEntry && releases == 0)
            #expect(try Data(contentsOf: delivered) == bytes)
            entry.confirm(); await entry.waitForCompletion()
            try #require(owner.state == .ready && entry.lastActivation != nil)
            #expect(dismissals == 1 && releases == 1)
            #expect(entry.stage == .awaitingFile && entry.selectedFileName == nil)
            #expect(owner.navigation.sheet == nil)
            #expect(!files.fileExists(atPath: delivered.path))
            #expect(try Data(contentsOf: original) == bytes)
            entry.presentationChanged()
            #expect(releases == 1)
            #expect(try Data(contentsOf: original) == bytes)
            #expect(await owner.close())
        } catch {
            await owner.entry.cancelAndDrain()
            _ = await owner.close()
            throw error
        }
    }

    @Test(arguments: EntrySyncOutcome.allCases)
    func entryDrainsOldSyncBeforeActivationAndRestoresRetainedHost(outcome: EntrySyncOutcome) async throws {
        let files = FileManager.default
        let scratchContainer = files.temporaryDirectory.appending(path: UUID().uuidString)
        let root = scratchContainer.appending(path: "Collection", directoryHint: .isDirectory)
        defer { try? files.removeItem(at: scratchContainer) }
        try files.createDirectory(at: root, withIntermediateDirectories: true)
        try files.copyItem(at: #require(Bundle.module.url(forResource: "schema-18", withExtension: "anki2")),
                           to: root.appending(path: "collection.anki2"))
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: root)
        let original = SyncOwnerFake(), successor = SyncOwnerFake()
        let drain = SyncOwnerGate(), activation = SyncOwnerGate()
        defer { drain.release(); activation.release() }
        var activationOperation: CollectionEntryOperation?
        var activationReturned = false, factories = 0, bootstraps = 0
        var appliedSettings: SyncDeviceSettings?
        successor.onAttached = { settings in appliedSettings = settings }
        let service = EntryGatedActivationService(before: { operation in
            #expect(original.closed && original.closeCount == 1 && factories == 1)
            activationOperation = operation
            await activation.hold()
        }, after: { activationReturned = true })
        let sync = SyncCoordinator(bootstrap: { bootstraps += 1 }, makeBackend: {
            factories += 1
            if factories == 1 { return original }
            #expect(factories == 2 && original.closed && activationReturned)
            return successor
        }, defaults: nil)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), entryService: service, sync: sync,
            providerDirectory: scratchContainer.appending(path: "synthetic-installation"))
        await owner.start()
        do {
            try #require(owner.state == .ready)
            await sync.waitForInputs()
            let generation = owner.generation
            original.onQuiesce = {
                #expect(activationOperation == nil)
                #expect(try await CoreCollectionService().lifecycle() == .ready(generation: generation))
                await drain.hold()
                if outcome == .drainFailure { throw BridgeError.internal("Synthetic native drain failure") }
            }
            original.onClose = {
                #expect(activationOperation == nil)
                do {
                    #expect(try await CoreCollectionService().lifecycle() == .ready(generation: generation))
                } catch {
                    Issue.record(error)
                }
            }
            let source = try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg"))
            owner.entry.inspect(source); await owner.entry.waitForCompletion()
            try #require(owner.entry.preview != nil)
            if outcome == .stale { _ = try await CoreDeckService().addDeck(name: "Kept after refused activation") }
            owner.entry.confirm()
            await drain.waitUntilHeld()
            #expect(owner.entry.busy && !owner.canStudy && activationOperation == nil)
            let oldEvents = original.events
            await sync.foregroundAfterLocalResume()
            await sync.waitForInputs()
            #expect(original.events == oldEvents && factories == 1)
            drain.release()
            if outcome == .drainFailure {
                await owner.entry.waitForCompletion()
                #expect(activationOperation == nil && factories == 1 && !original.closed)
                #expect(owner.generation == generation && sync.operationFailed && !owner.canStudy)
                #expect(try await CoreCollectionService().lifecycle() == .ready(generation: generation))
                await sync.foregroundAfterLocalResume(); await sync.waitForInputs()
                #expect(original.events == oldEvents)
                original.onQuiesce = nil
                #expect(await owner.close())
                return
            }
            await activation.waitUntilHeld()
            #expect(owner.generation == generation && factories == 1)
            await sync.foregroundAfterLocalResume()
            sync.setDeviceSettings(paused: true, automatic: false)
            await sync.preparePlatform(); await sync.waitForInputs()
            #expect(factories == 1 && bootstraps == 1 && successor.events.isEmpty)
            if outcome == .cancelled { await activationOperation?.cancel() }
            activation.release()
            await owner.entry.waitForCompletion()
            await sync.waitForInputs(); await sync.waitForReplacement()
            #expect(owner.state == .ready && owner.error == nil && owner.entry.preview == nil)
            #expect(factories == 2 && bootstraps == 1 && successor.attachmentCount == 1)
            #expect(sync.generation == owner.generation && sync.setupState == .attached && !sync.operationFailed)
            #expect(appliedSettings == sync.settings)
            switch outcome {
            case .replace: #expect(owner.generation > generation && owner.entry.lastActivation != nil)
            case .stale:
                #expect(owner.generation == generation && owner.entry.failure?.issue == .staleConfirmation)
                let tree = try await CoreDeckService().treeWithCounts()
                #expect(tree.nodes.contains { $0.name == "Kept after refused activation" })
            case .cancelled: #expect(owner.generation == generation && owner.entry.failure?.issue == .cancelled)
            case .drainFailure: Issue.record("Drain failure must not reach activation")
            }
            await sync.foregroundAfterLocalResume(); await sync.waitForInputs()
            #expect(successor.events.contains("foreground"))
            #expect(await owner.close())
        } catch {
            drain.release(); activation.release()
            _ = await owner.close()
            throw error
        }
    }

    @Test func missingDirectoryImportRetainsHostReviewsSavesAndReopens() async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        let directory = root.appending(path: "Application Support/Collection")
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: directory)
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        configuration.timeZone = TimeZone(secondsFromGMT: 0)
        let source = try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg"))
        let original = try Data(contentsOf: source)
        let cloud = SyncOwnerFake()
        var configured = false
        var retained = false
        let sync = SyncCoordinator(bootstrap: { configured = true }, makeBackend: {
            #expect(configured)
            let phase = try await CoreCollectionService().lifecycle()
            #expect(phase != .noCollection)
            retained = true
            return cloud
        }, defaults: nil)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), sync: sync,
            providerDirectory: root.appending(path: "synthetic-installation"))
        let display = EntryReviewDisplay()
        owner.makeReviewSurface = { _ in display }
        #expect(!files.fileExists(atPath: directory.path))
        await owner.start()
        try #require(owner.state == .noFile)
        #expect(configured && !retained)
        #expect(files.fileExists(atPath: directory.path))
        #expect(!files.fileExists(atPath: configuration.collectionLocation.backupsDirectory.path))
        let entry = owner.entry
        entry.present(); entry.inspect(source)
        await entry.waitForCompletion()
        let facts = try #require(entry.preview?.facts, "\(entry.message ?? "No preview")")
        #expect(facts.sourceSchema == 18 && facts.notes == 6 && facts.cards == 11 && facts.reviews == 6)
        #expect(!facts.replacingExisting)
        #expect(facts.mediaCount == 0 && facts.mediaDecodedBytes == 0)
        // Changing the shell layout retains this pending inspection and its owner.
        let preview = entry.preview
        owner.navigation.adoptLaunchLayout(.compact)
        owner.navigation.adoptLaunchLayout(.sidebar)
        #expect(owner.entry === entry && entry.preview === preview)
        do {
            entry.confirm(); await entry.waitForCompletion()
            try #require(owner.state == .ready, "\(owner.error ?? entry.message ?? "Host not ready")")
            #expect(retained && owner.sync === sync)
            #expect(owner.error == nil)
            #expect(entry.lastActivation?.media == .init(incoming: 0, decodedBytes: 0, reused: 0, added: 0, trashed: 0))
            #expect(entry.lastActivation?.backup == nil)
            #expect(!owner.decks.isEmpty && entry.preview == nil)
            let phase: CollectionLifecycle = try await CoreCollectionService().lifecycle()
            #expect(phase == .ready(generation: owner.generation))
            if owner.policy != .ok { await owner.enableFsrs() }
            func flattened(_ nodes: [CountedDeckNode]) -> [CountedDeckNode] { nodes.flatMap { [$0] + flattened($0.children) } }
            let deck = try #require(flattened(owner.decks).first { !$0.filtered && ($0.counts.new + $0.counts.review + $0.counts.learning) > 0 })
            await owner.startStudy(deckID: deck.id)
            let review = try #require(owner.review, "\(owner.error ?? "No real review")")
            try #require(review.phase == .question, "\(review.notice ?? String(describing: review.phase))")
            let current = try #require(review.item)
            let rendered = try #require(display.rendered.first { $0.cardID == current.cardId })
            #expect(rendered.mode == .review && rendered.outcome == .rendered)
            #expect(rendered.question?.isEmpty == false && rendered.answer?.isEmpty == false)
            #expect(display.presented.last == current.cardId)
            #expect(!entry.canPresent)
            review.reveal(); await review.settled()
            try #require(review.phase == .answer)
            #expect(display.revealed == [current.cardId])
            review.rate(.easy); await review.settled()
            try #require(review.record.answers.count == 1)
            let answered = try #require(review.record.answers.first?.cardID)
            owner.setForeground(false); await owner.waitForLifecycle()
            owner.setForeground(true); await owner.waitForLifecycle()
            await owner.finishReview()
            #expect(owner.previousRecord?.answers.map(\.cardID) == [answered])
            #expect(await owner.close())
            let restarted = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
                providerDirectory: root.appending(path: "synthetic-installation"))
            await restarted.start()
            try #require(restarted.state == .ready, "\(restarted.error ?? "Reopen failed")")
            #expect(restarted.previousRecord?.answers.map(\.cardID) == [answered])
            #expect(restarted.previousRecord?.answers.allSatisfy(\.durable) == true)
            #expect(restarted.error == nil)
            // Replace the reviewed collection through the same real service.
            // The actual safety package must retain the committed answer.
            restarted.entry.inspect(source); await restarted.entry.waitForCompletion()
            try #require(restarted.entry.preview?.facts.replacingExisting == true)
            restarted.entry.confirm(); await restarted.entry.waitForCompletion()
            try #require(restarted.state == .ready)
            #expect(restarted.previousRecord == nil)
            let receipt = try #require(restarted.entry.lastActivation?.backup)
            let backup = configuration.collectionLocation.backupsDirectory.appending(path: receipt.name)
            #expect(files.fileExists(atPath: backup.path))
            let location = CoreBridge.CollectionLocation(collectionDirectory: directory,
                backupsDirectory: configuration.collectionLocation.backupsDirectory,
                appGroupSnapshot: directory.appending(path: "meguri-widget-unavailable.json"),
                manualTransferDirectory: root.appending(path: "synthetic-installation"))
            let protected = try await CoreCollectionEntryService().inspect(source: backup, location: location,
                operation: CollectionEntryOperation(), progress: { _ in })
            #expect(protected.facts.reviews == 7, "The pre-import backup must include the one newly committed answer")
            try await protected.discard()
            #expect(await restarted.close())
            #expect(try Data(contentsOf: source) == original)
        } catch { _ = await owner.close(); try? await CoreCollectionService().close(); throw error }
    }

    @Test func cancelledMalformedAndStaleEntriesKeepRealOldCollection() async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        let directory = root.appending(path: "Collection")
        try files.createDirectory(at: directory, withIntermediateDirectories: true)
        try files.copyItem(at: #require(Bundle.module.url(forResource: "schema-18", withExtension: "anki2")),
                           to: directory.appending(path: "collection.anki2"))
        let source = try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg"))
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: directory)
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
            providerDirectory: root.appending(path: "synthetic-installation"))
        await owner.start()
        try #require(owner.state == .ready)
        let generation = owner.generation
        do {
            let bad = root.appending(path: "malformed.colpkg")
            try Data("public malformed package".utf8).write(to: bad)
            owner.entry.inspect(bad); await owner.entry.waitForCompletion()
            #expect(owner.entry.stage == .refused && owner.entry.preview == nil)
            #expect(owner.state == .ready && owner.generation == generation)
            owner.entry.inspect(source); await owner.entry.waitForCompletion()
            #expect(owner.entry.preview?.facts.replacingExisting == true)
            await owner.entry.dismiss()
            #expect(owner.entry.preview == nil && owner.generation == generation)
            owner.entry.inspect(source); await owner.entry.waitForCompletion()
            try #require(owner.entry.preview != nil)
            _ = try await CoreDeckService().addDeck(name: "Committed after preview")
            owner.entry.confirm(); await owner.entry.waitForCompletion(); await owner.studyPreparation.waitForJob()
            #expect(owner.entry.failure?.issue == .staleConfirmation)
            #expect(owner.entry.preview == nil && owner.entry.needsReinspection)
            #expect(owner.state == .ready && owner.generation == generation)
            let tree = try await CoreDeckService().treeWithCounts()
            #expect(tree.nodes.contains { $0.name == "Committed after preview" })
            if owner.policy != .ok { await owner.enableFsrs() }
            let deck = try #require(tree.nodes.first)
            // Start a real backend session without populating the UI advisory
            // owner, so the exclusive-entry guard itself must refuse import.
            guard case .started(let session, _, _, _) = try await Core.startSession(deckID: deck.id) else {
                Issue.record("Expected a real session for authoritative refusal"); _ = await owner.close(); return
            }
            owner.entry.inspect(source); await owner.entry.waitForCompletion()
            try #require(owner.entry.preview != nil)
            owner.entry.confirm(); await owner.entry.waitForCompletion(); await owner.studyPreparation.waitForJob()
            #expect(owner.entry.failure?.issue == .core(.sessionActive))
            #expect(owner.generation == generation)
            try await Core.endSession(sessionID: session)
            #expect(await owner.close())
        } catch { _ = await owner.close(); throw error }
    }
    @Test(arguments: [false, true]) func recoveryEvidenceStaysOnRealOwnerAndCannotRestartImport(afterActivation: Bool) async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        let directory = root.appending(path: "Collection")
        try files.createDirectory(at: directory, withIntermediateDirectories: true)
        try files.copyItem(at: #require(Bundle.module.url(forResource: "schema-18", withExtension: "anki2")),
                           to: directory.appending(path: "collection.anki2"))
        var configuration = LaunchConfiguration()
        var observations: [FieldDiagnosticObservation] = []
        configuration.recordDiagnostic = { observations.append($0) }
        configuration.collectionLocation = AppModel.CollectionLocation(directory: directory)
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        let service = EntryTerminalFailureService(afterActivation: afterActivation)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), entryService: service,
            providerDirectory: root.appending(path: "synthetic-installation"))
        defer { owner.startupStep = nil }
        await owner.start()
        do {
            try #require(owner.state == .ready)
            let source = try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg"))
            let entry = owner.entry
            var releases = 0, dismissals = 0
            entry.adoptRelease { releases += 1 }
            entry.present(); entry.inspect(source); await entry.waitForCompletion()
            try #require(entry.preview != nil)
            entry.confirm(); await entry.waitForCompletion()
            let failure = try #require(entry.failure)
            #expect(releases == 0)
            #expect(entry.requiresRecovery && !entry.canChoose && !owner.canStudy)
            #expect(failure.media == .init(incoming: 0, decodedBytes: 0, reused: 0, added: 0, trashed: 0))
            #expect(failure.candidateActive == afterActivation)
            #expect(observations.contains { $0.component == .collectionImport && $0.operation == .inspect && $0.outcome == .succeeded })
            #expect(observations.filter { $0.component == .collectionImport && $0.operation == .activate && $0.outcome == .succeeded }.count == (afterActivation ? 1 : 0))
            #expect(observations.contains { $0.component == .collectionImport && $0.operation == .activate && $0.outcome == .failed })
            if afterActivation {
                #expect(failure.generation != nil && failure.backup != nil)
                #expect(entry.canContinueRecovery)
            } else {
                #expect(failure.mediaRecoveryReference == "r6-owner-test" && !entry.canContinueRecovery)
            }
            await entry.dismiss()
            entry.present(); entry.inspect(source)
            #expect(entry.failure == failure && entry.preview == nil)
            #expect(releases == 0)
            // Install only after recovery exists, so the real activation's
            // failure evidence above remains the cause of this continuation.
            owner.startupStep = { step in
                guard step == "recordLoaded" else { return }
                dismissals += 1
                #expect(owner.navigation.sheet == nil && entry.requiresRecovery)
                #expect(releases == 0 && entry.selectedFileName == source.lastPathComponent)
                entry.presentationChanged()
                #expect(releases == 0 && entry.failure == failure)
            }
            await entry.continueAfterActivation()
            if afterActivation {
                #expect(!entry.requiresRecovery && owner.state == .ready)
                // Recovery adopts the retained host. It retains the complete
                // failure evidence and never starts another import.
                #expect(entry.failure == failure)
                #expect(dismissals == 1 && releases == 1)
                #expect(entry.selectedFileName == nil && owner.navigation.sheet == nil)
                let receipt = try #require(entry.failure?.backup)
                #expect(files.fileExists(atPath: configuration.collectionLocation.backupsDirectory.appending(path: receipt.name).path))
            } else {
                #expect(entry.requiresRecovery && !owner.canStudy && entry.failure == failure)
                #expect(dismissals == 0 && releases == 0)
                #expect(entry.selectedFileName == source.lastPathComponent)
            }
            entry.presentationChanged()
            #expect(releases == (afterActivation ? 1 : 0))
            #expect(await owner.close())
        } catch { _ = await owner.close(); try? await CoreCollectionService().close(); throw error }
    }

    @Test(.timeLimit(.minutes(1)), arguments: [false, true])
    func committedImportHostReadFailureContinuesOnceWithoutReactivation(refuseFirstDrain: Bool) async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        let directory = root.appending(path: "Collection")
        try files.createDirectory(at: directory, withIntermediateDirectories: true)
        try files.copyItem(at: #require(Bundle.module.url(forResource: "schema-18", withExtension: "anki2")),
                           to: directory.appending(path: "collection.anki2"))
        let source = root.appending(path: "review.colpkg")
        try files.copyItem(at: #require(Bundle.module.url(forResource: "review", withExtension: "colpkg")), to: source)
        let sourceBytes = try Data(contentsOf: source)
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: directory)
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        var observations: [FieldDiagnosticObservation] = []
        configuration.recordDiagnostic = { observations.append($0) }
        let predecessor = SyncOwnerFake(), attached = SyncOwnerFake(), recovered = SyncOwnerFake()
        var factories = 0, recoveryDrains = 0
        let sync = SyncCoordinator(bootstrap: {}, makeBackend: {
            factories += 1
            switch factories {
            case 1: return predecessor
            case 2: return attached
            default:
                #expect(factories == 3 && attached.closed && recoveryDrains == (refuseFirstDrain ? 2 : 1))
                return recovered
            }
        }, defaults: nil)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), sync: sync,
            providerDirectory: root.appending(path: "synthetic-installation"))
        let loadDeckTree = owner.loadDeckTree
        let recoveryDrain = BackupRaceGate()
        var firstContinue: Task<Void, Never>?, secondContinue: Task<Void, Never>?
        defer { owner.startupStep = nil; owner.loadDeckTree = loadDeckTree }
        do {
            await owner.start()
            try #require(owner.state == .ready && owner.error == nil)
            await sync.waitForInputs()
            let previousGeneration = owner.generation
            let entry = owner.entry
            var releases = 0, hostStarts = 0, hostAttachments = 0, failedReads = 0, recoverySetups = 0
            var earlyTreeRead = false
            entry.adoptRelease { releases += 1 }
            entry.present(); entry.inspect(source); await entry.waitForCompletion()
            try #require(entry.preview != nil)
            owner.startupStep = { step in
                if step == "ready" {
                    hostStarts += 1
                    #expect(releases == 0)
                }
                if step == "recordLoaded", hostStarts == 2 {
                    entry.presentationChanged()
                    #expect(releases == 0 && entry.selectedFileName == source.lastPathComponent)
                }
                if step == "studyPrepared", hostStarts > 1 { recoverySetups += 1 }
                if step == "treeRead", hostAttachments == 0 {
                    earlyTreeRead = owner.error == nil && owner.generation > previousGeneration
                }
                guard step == "syncAttached" else { return }
                hostAttachments += 1
                guard hostAttachments == 1 else { return }
                #expect(earlyTreeRead && attached.attachmentCount == 1)
                // Force the owning final read even though its early tree read
                // succeeded and its newly activated provider already attached.
                owner.loadDeckTree = {
                    if failedReads == 0 {
                        failedReads += 1
                        throw BridgeError.unavailable(reason: "Synthetic transient host read")
                    }
                    return try await loadDeckTree()
                }
                owner.refreshCounts()
            }
            entry.confirm(); await entry.waitForCompletion()
            await sync.waitForInputs(); await sync.waitForReplacement()
            let activation = try #require(entry.lastActivation)
            let failure = try #require(entry.failure)
            let backup = try #require(activation.backup)
            let safetyURL = configuration.collectionLocation.backupsDirectory.appending(path: backup.name)
            let safetyBytes = try Data(contentsOf: safetyURL)
            try #require(!safetyBytes.isEmpty && activation.generation > previousGeneration)
            try #require(try await CoreCollectionService().lifecycle() == .ready(generation: activation.generation))
            try #require(owner.generation == activation.generation && owner.lifecycle == .ready(generation: activation.generation))
            try #require(failure.candidateActive && failure.completedActivation == activation && failure.backup == backup)
            try #require(entry.requiresRecovery && entry.canContinueRecovery && owner.navigation.sheet == .collectionEntry)
            try #require(hostStarts == 1)
            try #require(hostAttachments == 1)
            try #require(failedReads == 1)
            try #require(owner.error != nil)
            #expect(factories == 2 && predecessor.closeCount == 1 && attached.attachmentCount == 1)
            #expect(!owner.canStudy && releases == 0 && entry.selectedFileName == source.lastPathComponent)
            #expect(try Data(contentsOf: source) == sourceBytes)
            let preparedMedia = entry.preparedMedia
            let recoveryState = owner.state, recoveryError = owner.error
            let recoveryIntent = owner.navigation.intentRevision

            // These are normal provider inputs, with no hold gate or second
            // import call. Recovery must keep the attached backend fenced.
            let heldEvents = attached.events
            await sync.foregroundAfterLocalResume(); await sync.preparePlatform(); await sync.waitForInputs()
            #expect(attached.events == heldEvents && attached.closeCount == 0 && factories == 2)
            attached.onQuiesce = {
                recoveryDrains += 1
                #expect(hostStarts == 1 && releases == 0)
                let lifecycle = try await CoreCollectionService().lifecycle()
                #expect(lifecycle == .ready(generation: activation.generation))
                if recoveryDrains == 1 {
                    await recoveryDrain.hold()
                    if refuseFirstDrain { throw BridgeError.internal("Synthetic recovery drain refusal") }
                }
            }
            owner.loadDeckTree = loadDeckTree
            firstContinue = Task { @MainActor in await entry.continueAfterActivation() }
            try await recoveryDrain.waitUntilHeld()
            #expect(entry.canContinueRecovery && entry.requiresRecovery && owner.navigation.sheet == .collectionEntry)
            #expect(owner.state == recoveryState && owner.error == recoveryError && !owner.canStudy)
            #expect(hostStarts == 1 && hostAttachments == 1 && recoverySetups == 0 && releases == 0)
            #expect(owner.navigation.intentRevision == recoveryIntent)
            // Signal at entry to the second ordinary button task, immediately
            // before its actor-isolated call, while the first drain is held.
            await withCheckedContinuation { (started: CheckedContinuation<Void, Never>) in
                secondContinue = Task { @MainActor in
                    started.resume()
                    await entry.continueAfterActivation()
                }
            }
            recoveryDrain.release()
            await firstContinue?.value
            await secondContinue?.value
            await sync.waitForInputs(); await sync.waitForReplacement()

            if refuseFirstDrain {
                try #require(hostStarts == 1 && hostAttachments == 1 && recoverySetups == 0)
                #expect(owner.navigation.intentRevision == recoveryIntent)
                #expect(recoveryDrains == 1 && !attached.closed && attached.closeCount == 0 && factories == 2)
                #expect(sync.operationFailed)
                #expect(owner.state == recoveryState && owner.error == recoveryError && !owner.canStudy)
                #expect(owner.generation == activation.generation && owner.lifecycle == .ready(generation: activation.generation))
                #expect(try await CoreCollectionService().lifecycle() == .ready(generation: activation.generation))
                #expect(entry.requiresRecovery && entry.canContinueRecovery && owner.navigation.sheet == .collectionEntry)
                #expect(entry.stage == .refused && entry.selectedFileName == source.lastPathComponent && releases == 0)
                #expect(entry.lastActivation == activation && entry.failure == failure && entry.preparedMedia == preparedMedia)
                #expect(try Data(contentsOf: safetyURL) == safetyBytes)
                #expect(try Data(contentsOf: source) == sourceBytes)
                // Refusal must release admission for a legitimate later action.
                await entry.continueAfterActivation()
                await sync.waitForInputs(); await sync.waitForReplacement()
            }

            // Every host reset increments this before setup, even if a racing
            // second completion is refused before reaching startupStep.
            #expect(owner.navigation.intentRevision == recoveryIntent &+ 1)
            try #require(hostStarts == 2 && hostAttachments == 2 && recoverySetups == 1)
            try #require(recoveryDrains == (refuseFirstDrain ? 2 : 1) && attached.closeCount == 1 && factories == 3 && recovered.attachmentCount == 1)
            try #require(owner.state == .ready && owner.error == nil)
            #expect(sync.operationFailed == refuseFirstDrain)
            #expect(sync.generation == activation.generation && sync.setupState == .attached)
            #expect(owner.generation == activation.generation && owner.lifecycle == .ready(generation: activation.generation))
            #expect(try await CoreCollectionService().lifecycle() == .ready(generation: activation.generation))
            #expect(!entry.requiresRecovery && !entry.canContinueRecovery && owner.navigation.sheet == nil)
            #expect(entry.stage == .awaitingFile && entry.selectedFileName == nil && releases == 1)
            #expect(entry.lastActivation == activation && entry.failure == failure && failure.completedActivation == activation)
            #expect(entry.preparedMedia == preparedMedia && failedReads == 1)
            #expect(try Data(contentsOf: safetyURL) == safetyBytes)
            #expect(try Data(contentsOf: source) == sourceBytes)
            #expect(observations.filter { $0.component == .collectionImport && $0.operation == .activate && $0.outcome == .succeeded }.count == 1)
            #expect(observations.filter { $0.component == .collectionImport && $0.operation == .activate && $0.stage == .activation }.count == 1)
            entry.presentationChanged()
            #expect(releases == 1)
            await sync.foregroundAfterLocalResume(); await sync.waitForInputs()
            #expect(recovered.events.contains("foreground"))
            #expect(await owner.close())
        } catch {
            recoveryDrain.release()
            await firstContinue?.value
            await secondContinue?.value
            attached.onQuiesce = nil
            owner.startupStep = nil; owner.loadDeckTree = loadDeckTree
            await owner.entry.cancelAndDrain()
            _ = await owner.close()
            throw error
        }
    }

    @Test func activatedImportHostFailureDoesNotInventRecoveryAttempt() async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        var configuration = LaunchConfiguration()
        var observations: [FieldDiagnosticObservation] = []
        configuration.recordDiagnostic = { observations.append($0) }
        configuration.collectionLocation = AppModel.CollectionLocation(directory: root.appending(path: "Collection"))
        let service = EntryGatedActivationService(before: { _ in }, after: {
            // Close the genuinely activated retained host before native setup.
            do { try await CoreCollectionService().close() }
            catch { Issue.record("Could not close the activated fixture host") }
        })
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), entryService: service,
            providerDirectory: root.appending(path: "synthetic-installation"))
        await owner.start()
        do {
            try #require(owner.state == .noFile)
            let entry = owner.entry
            let source = try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg"))
            entry.inspect(source); await entry.waitForCompletion()
            try #require(entry.preview != nil)
            entry.confirm(); await entry.waitForCompletion()
            #expect(entry.lastActivation != nil && entry.failure?.candidateActive == true)
            #expect(entry.requiresRecovery && !owner.canStudy)
            let imported = observations.filter { $0.component == .collectionImport }
            #expect(imported.filter { $0.stage == .activation && $0.outcome == .succeeded }.count == 1)
            #expect(imported.contains { $0.operation == .activate && $0.stage == .presentation && $0.outcome == .failed })
            #expect(!imported.contains { $0.operation == .recover })
            #expect(await owner.close())
        } catch { _ = await owner.close(); throw error }
    }

    @Test func zeroCapacityRefusesCopyAndDoesNotCreateBackupParents() async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: root.appending(path: "Collection"))
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
            entryService: CoreCollectionEntryService(diskSpace: EntryZeroCapacity()),
            providerDirectory: root.appending(path: "synthetic-installation"))
        await owner.start()
        try #require(owner.state == .noFile)
        let source = try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg"))
        owner.entry.inspect(source); await owner.entry.waitForCompletion()
        guard let failure = owner.entry.failure, case .package(.insufficientSpace) = failure.issue else {
            Issue.record("Expected typed combined-preflight refusal: \(owner.entry.message ?? "missing error")")
            _ = await owner.close(); return
        }
        #expect(owner.state == .noFile && owner.entry.preview == nil)
        #expect(!files.fileExists(atPath: configuration.collectionLocation.collectionFile.path))
        #expect(!files.fileExists(atPath: configuration.collectionLocation.backupsDirectory.path))
        #expect(try files.contentsOfDirectory(atPath: configuration.collectionLocation.directory.path).isEmpty)
        #expect(await owner.close())
    }

    @Test(arguments: [false, true])
    func unavailableOutcomeAfterRealCommitKeepsSameOwnerFenced(pending: Bool) async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        let directory = root.appending(path: "Collection")
        try files.createDirectory(at: directory, withIntermediateDirectories: true)
        try files.copyItem(at: #require(Bundle.module.url(forResource: "schema-18", withExtension: "anki2")),
                           to: directory.appending(path: "collection.anki2"))
        var configuration = LaunchConfiguration()
        var observations: [FieldDiagnosticObservation] = []
        configuration.recordDiagnostic = { observations.append($0) }
        configuration.collectionLocation = AppModel.CollectionLocation(directory: directory)
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        // Keep the real committed receipt outside the service's delivered
        // outcome. Neither injection replaces inspection, activation or drain.
        let receipts = Mutex<[CollectionActivation]>([])
        let core = CoreCollectionEntryService(activationOutcomeReader: { read in
            let actual = try read()
            guard case .activated(let activation) = actual else { return actual }
            receipts.withLock { $0.append(activation) }
            if pending { return .pending }
            throw BridgeError.internal("synthetic outcome read failure")
        })
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), entryService: core,
            providerDirectory: root.appending(path: "synthetic-installation"))
        await owner.start()
        do {
            try #require(owner.state == .ready)
            if owner.policy != .ok { await owner.enableFsrs() }
            let previousGeneration = owner.generation
            let source = try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg"))
            let entry = owner.entry
            entry.present(); entry.inspect(source); await entry.waitForCompletion()
            try #require(entry.preview != nil)
            entry.confirm(); await entry.waitForCompletion()
            let actual = try #require(receipts.withLock { $0.first }, "The injection must follow a REAL successful activation")
            #expect(actual.generation == previousGeneration + 1 && actual.backup != nil)
            #expect(actual.media == .init(incoming: 0, decodedBytes: 0, reused: 0, added: 0, trashed: 0))
            let phase: CollectionLifecycle = try await CoreCollectionService().lifecycle()
            #expect(phase == .ready(generation: actual.generation))
            let failure = try #require(entry.failure)
            #expect(failure.issue == .nativeActivationUncertain(pending
                ? .outcomePending : .outcomeReadFailed(.internal("synthetic outcome read failure"))))
            #expect(!failure.candidateActive && failure.generation == nil && failure.backup == nil)
            #expect(failure.media == nil && failure.mediaRecoveryReference == nil && failure.completedActivation == nil)
            let imported = observations.filter { $0.component == .collectionImport }
            #expect(imported.filter { $0.operation == .activate && $0.stage == .activation }.map(\.outcome) == [.unknown])
            #expect(!imported.contains { $0.operation == .recover || $0.operation == .activate && $0.outcome == .succeeded })
            #expect(entry.lastActivation == nil && entry.requiresRecovery && failure.requiresReopenRecovery)
            #expect(!entry.canChoose && !entry.canCancel && !entry.canContinueRecovery)
            #expect(!owner.entryAllowed && !owner.manualAllowed && !owner.canStudy)
            let retainedGeneration = owner.generation
            await entry.cancelAndDrain()
            await entry.dismiss()
            entry.chooseFile(); entry.inspect(source); entry.reinspect(); entry.confirm()
            await entry.waitForCompletion()
            await entry.continueAfterActivation() // Host setup alone cannot verify this outcome.
            // Observe the committed collection without refreshing the fenced owner's decks.
            let committedTree = try await CoreDeckService().treeWithCounts()
            try #require(committedTree.generation == actual.generation)
            func flatten(_ nodes: [CountedDeckNode]) -> [CountedDeckNode] {
                nodes.flatMap { [$0] + flatten($0.children) }
            }
            let importedDecks = flatten(committedTree.nodes).filter { !$0.filtered }
            let deck = try #require(importedDecks.first(where: {
                $0.counts.new > 0 || $0.counts.learning > 0 || $0.counts.review > 0
            }) ?? importedDecks.first)
            await owner.startStudy(deckID: deck.id)
            #expect(owner.review == nil && !owner.canStudy && !owner.entryAllowed)
            #expect(owner.entry === entry && entry.failure == failure && entry.preview == nil)
            #expect(entry.requiresRecovery && !entry.pickerPresented && owner.generation == retainedGeneration)
            #expect(owner.navigation.sheet == .collectionEntry && receipts.withLock { $0.count } == 1)
            let message = try #require(entry.message)
            #expect(message.contains("reopen") && message.contains("verification"))
            #expect(!message.contains("previous collection") && !message.contains("cancelled"))
            #expect(!message.contains("new collection remains active"))
            #expect(await owner.close())
        } catch { _ = await owner.close(); try? await CoreCollectionService().close(); throw error }
    }

}

@MainActor @Suite struct CollectionEntryExplanationTests {
    @Test(arguments: [ImportIssue.staleConfirmation, .core(.sessionActive), .package(.unsupportedMedia),
                      .package(.corrupt("bad")), .package(.insufficientSpace(needed: 20, available: 1)),
                      .safetyBackup(cause: .core(.unavailable(reason: "provider")), publication: .unpublished)])
    func errorsAreActionableAndActiveFailureNeverPromisesRollback(issue: ImportIssue) {
        let before = CollectionEntryCoordinator.explanation(.init(issue: issue), fallback: "")
        #expect(!before.isEmpty)
        let after = CollectionEntryCoordinator.explanation(.init(issue: issue, candidateActive: true), fallback: "")
        #expect(after.contains("new collection remains active"))
        #expect(after.contains("recovery"))
        #expect(!after.contains("previous collection is still"))
    }
    @Test(arguments: [false, true]) func requiredRecoveryNeverPromisesAvailableOldState(active: Bool) {
        let diagnostic = "private-diagnostic-must-not-be-shown"
        let failure = CollectionEntryFailure(issue: .replacement(.mediaRecoveryRequired(recoveryReference: diagnostic)),
                                             candidateActive: active, mediaRecoveryReference: diagnostic)
        let message = CollectionEntryCoordinator.explanation(failure, fallback: "")
        #expect(message.contains("recovery") && message.contains("reopen"))
        #expect(!message.contains("still available") && !message.contains("unchanged") && !message.contains("cancelled"))
        #expect(!message.contains(diagnostic))
    }
    @Test func customLocationsKeepBackupPathsIsolatedAndProductionUsesPlatformPolicy() {
        let root = URL(filePath: "/tmp/entry-location")
        let custom = AppModel.CollectionLocation(directory: root.appending(path: "Collection"))
        #expect(custom.backupsDirectory == root.appending(path: "Backups", directoryHint: .isDirectory))
        #if os(iOS)
        #expect(AppModel.CollectionLocation.standard.backupsDirectory == URL.documentsDirectory.appending(path: "Backups", directoryHint: .isDirectory))
        #else
        #expect(AppModel.CollectionLocation.standard.backupsDirectory == URL.applicationSupportDirectory.appending(path: "Backups", directoryHint: .isDirectory))
        #endif
    }
}

/// Controlled terminal delivery at the existing service seam. Inspection and
/// successful activation still use the production service and real host owner.
nonisolated enum EntrySyncOutcome: CaseIterable, Equatable, Sendable { case replace, stale, cancelled, drainFailure }

private nonisolated struct EntryGatedActivationService: CollectionEntryService {
    let before: @MainActor @Sendable (CollectionEntryOperation) async -> Void
    let after: @MainActor @Sendable () async -> Void
    private let core = CoreCollectionEntryService()
    func inspect(source: URL, location: CoreBridge.CollectionLocation, operation: CollectionEntryOperation,
                 progress: @escaping @Sendable (CoreProgress) -> Void) async throws -> InspectedCollection {
        try await core.inspect(source: source, location: location, operation: operation, progress: progress)
    }
    func activate(_ inspection: InspectedCollection, operation: CollectionEntryOperation,
                  progress: @escaping @Sendable (CoreProgress) -> Void) async throws -> CollectionActivation {
        await before(operation)
        do {
            let result = try await core.activate(inspection, operation: operation, progress: progress)
            await after()
            return result
        } catch {
            await after()
            throw error
        }
    }
}

private nonisolated struct EntryTerminalFailureService: CollectionEntryService {
    let afterActivation: Bool
    private let core = CoreCollectionEntryService()
    func inspect(source: URL, location: CoreBridge.CollectionLocation, operation: CollectionEntryOperation,
                 progress: @escaping @Sendable (CoreProgress) -> Void) async throws -> InspectedCollection {
        try await core.inspect(source: source, location: location, operation: operation, progress: progress)
    }
    func activate(_ inspection: InspectedCollection, operation: CollectionEntryOperation,
                  progress: @escaping @Sendable (CoreProgress) -> Void) async throws -> CollectionActivation {
        if afterActivation {
            let activation = try await core.activate(inspection, operation: operation, progress: progress)
            throw CollectionEntryFailure(after: activation, issue: .core(.internal("synthetic tracking failure")))
        }
        try await inspection.discard()
        throw CollectionEntryFailure(issue: .replacement(.mediaRecoveryRequired(recoveryReference: "r6-owner-test")),
            mediaRecoveryReference: "r6-owner-test", media: .init(incoming: 0, decodedBytes: 0, reused: 0, added: 0, trashed: 0))
    }
}

private nonisolated struct EntryZeroCapacity: DiskSpaceProviding {
    func availableBytes(at directory: URL) throws -> UInt64 { 0 }
}

// Model coverage needs core-rendered content, without an unhosted WebKit page.
// CollectionEntryJourneyTests exercises the actual display in the VM.
private final class EntryReviewDisplay: ReviewCardSurface {
    var pair: CardPagePair? { nil }
    var onAction: ((CardBridgeAction) -> Void)?
    var onRecovery: (() -> Void)?
    var editing: Bool { false }
    private(set) var rendered: [RenderedCard] = []
    private(set) var presented: [Int64] = []
    private(set) var revealed: [Int64] = []
    private var cards: [ReviewRenderKey: RenderedCard] = [:]
    private var visible: RenderedCard?

    func load() async throws {}
    func render(sessionID: UInt64, items: [ReviewHeadItem]) async throws {
        #if os(macOS)
        let platform: CardRenderPlatform = .mac
        #else
        let platform: CardRenderPlatform = .ios
        #endif
        let values = try await Core.renderSessionHead(sessionID: sessionID, keys: items.map(\.renderKey), platform: platform)
        guard values.count == items.count else { throw BridgeError.internal("Entry display received an incomplete render") }
        for (item, card) in zip(items, values) { cards[item.renderKey] = card }
        rendered.append(contentsOf: values)
    }
    func present(item: ReviewHeadItem, inputTime: TimeInterval) async throws {
        guard let card = cards[item.renderKey], card.cardID == item.cardId else {
            throw BridgeError.internal("Entry display has no matching core render")
        }
        visible = card
        presented.append(card.cardID)
    }
    func preload(item: ReviewHeadItem) async throws {}
    func reveal(inputTime: TimeInterval) async throws {
        guard let visible else { throw BridgeError.internal("Entry display has no presented card") }
        revealed.append(visible.cardID)
    }
    func suspend() async {}
    func resume() async {}
    func close() { visible = nil; cards.removeAll() }
}
