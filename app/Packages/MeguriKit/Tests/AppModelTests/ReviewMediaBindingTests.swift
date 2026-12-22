import CardRendering
@testable import CoreBridge
import Foundation
import Synchronization
import Testing
@testable import AppModel

@MainActor
@Suite struct ReviewMediaBindingTests {
    @Test func aSecondStudyResolverRequestReusesTheAppliedIndex() async throws {
        let binding = try Binding()
        let snapshot = binding.snapshot([])
        var reads = 0
        binding.owner.loadMediaIndex = { reads += 1; return snapshot }
        let first = try #require(await binding.owner.mediaResolverForReview())
        #expect(await binding.owner.mediaResolverForReview() === first)
        #expect(reads == 1)
    }

    @Test(.timeLimit(.minutes(1))) func arrivalsHaveOneReadPerSecondAndATrailingReadForAnInFlightArrival() async throws {
        let time = Mutex<TimeInterval>(0)
        let clock = AppClock({ Date(timeIntervalSince1970: 1_800_000_000) }, monotonic: { time.withLock { $0 } })
        let binding = try Binding(clock: clock), sleeper = WidgetActivityPublisherTests.Sleeper(), held = Gate()
        binding.owner.mediaRefreshSleep = { _ in try await sleeper.sleep() }
        binding.owner.receiveLifecycle(.ready(generation: 0))
        let snapshot = binding.snapshot([])
        var reads = 0
        binding.owner.loadMediaIndex = {
            reads += 1
            if reads == 2 { await held.wait() }
            return snapshot
        }
        _ = await binding.owner.mediaResolverForReview()
        for seq in 1...20 {
            binding.owner.receive(CoreEvent(seq: UInt64(seq), generation: 0, kind: .mediaArrived(names: ["first.png"])))
        }
        await settleMedia { sleeper.asleep == 1 }
        #expect(reads == 1 && sleeper.started == 1)
        time.withLock { $0 = 1 }
        sleeper.wake()
        await held.requested()
        binding.owner.receive(CoreEvent(seq: 21, generation: 0, kind: .mediaArrived(names: ["last.png"])))
        held.release()
        await settleMedia { sleeper.started == 2 && sleeper.asleep == 1 }
        #expect(reads == 2)
        time.withLock { $0 = 2 }
        sleeper.wake()
        await binding.owner.waitForMediaRefresh()
        #expect(reads == 3)
        _ = await binding.owner.mediaResolverForReview()
        #expect(reads == 3)
    }

    @Test(.timeLimit(.minutes(1))) func aStudyOrPreviewRequestBypassesTheArrivalDelay() async throws {
        let binding = try Binding(clock: .fixed(Date(timeIntervalSince1970: 1_800_000_000)))
        let sleeper = WidgetActivityPublisherTests.Sleeper(), snapshot = binding.snapshot([])
        binding.owner.mediaRefreshSleep = { _ in try await sleeper.sleep() }
        binding.owner.receiveLifecycle(.ready(generation: 0))
        var reads = 0
        binding.owner.loadMediaIndex = { reads += 1; return snapshot }
        let first = try #require(await binding.owner.mediaResolverForReview())
        binding.owner.receive(CoreEvent(seq: 1, generation: 0, kind: .mediaArrived(names: ["first.png"])))
        await settleMedia { sleeper.asleep == 1 }
        #expect(reads == 1)
        #expect(await binding.owner.mediaResolverForReview() === first)
        #expect(reads == 2 && sleeper.asleep == 0)
    }

    @Test func aMaintenanceChangeMakesTheNextStudyReadTheIndexAgain() async throws {
        let binding = try Binding()
        var reads = 0
        let snapshot = binding.snapshot([])
        binding.owner.loadMediaIndex = { reads += 1; return snapshot }
        _ = await binding.owner.mediaResolverForReview()
        _ = await binding.owner.mediaResolverForReview()
        #expect(reads == 1)
        binding.owner.mediaMaintenance.filesMayHaveChanged?()
        _ = await binding.owner.mediaResolverForReview()
        #expect(reads == 2)
    }

    @Test func aSyncJobThatEndedMakesTheNextStudyReadTheIndexAgain() async throws {
        let binding = try Binding()
        var reads = 0
        let snapshot = binding.snapshot([])
        binding.owner.loadMediaIndex = { reads += 1; return snapshot }
        _ = await binding.owner.mediaResolverForReview()
        binding.owner.sync.mediaJobEnded()
        _ = await binding.owner.mediaResolverForReview()
        #expect(reads == 2)
        _ = await binding.owner.mediaResolverForReview()
        #expect(reads == 2)
    }

    @Test(.timeLimit(.minutes(1))) func aSyncJobThatEndsDuringTheReadGetsAnotherRead() async throws {
        let binding = try Binding(), held = Gate(), snapshot = binding.snapshot([])
        defer { held.release() }
        var reads = 0
        binding.owner.loadMediaIndex = {
            reads += 1
            if reads == 1 { await held.wait() }
            return snapshot
        }
        let study = Task { await binding.owner.mediaResolverForReview() }
        await held.requested()
        binding.owner.sync.mediaJobEnded()
        held.release()
        _ = await study.value
        #expect(reads == 2)
    }

    @Test(.timeLimit(.minutes(1))) func anArrivalDuringAWaitedReadIsReadAtOnce() async throws {
        let clock = AppClock.system, binding = try Binding(clock: clock), held = Gate()
        defer { held.release() }
        let sleeper = WidgetActivityPublisherTests.Sleeper(), snapshot = binding.snapshot([])
        binding.owner.mediaRefreshSleep = { _ in try await sleeper.sleep() }
        var reads = 0
        binding.owner.loadMediaIndex = {
            reads += 1
            if reads == 1 { await held.wait() }
            return snapshot
        }
        let study = Task { await binding.owner.mediaResolverForReview() }
        await held.requested()
        binding.owner.scheduleMediaRefresh(names: ["late.png"], generation: 0, coalescingArrivals: true)
        held.release()
        _ = await study.value
        #expect(reads == 2 && sleeper.started == 0)
    }

    private func settleMedia(_ condition: () -> Bool) async {
        for _ in 0..<10_000 {
            if condition() { return }
            await Task.yield()
        }
        #expect(condition())
    }

    @Test(arguments: [true, false], [true, false])
    func exclusiveJournalRefusalWaitsForReadyOrAvailableWithoutLosingArrivals(
        opportunityBeforeRefusal: Bool, available: Bool
    ) async throws {
        let binding = try Binding()
        binding.owner.receiveLifecycle(.ready(generation: 0))
        await binding.start()
        let resolver = try #require(await binding.owner.mediaResolverForReview())
        try Data("synthetic media".utf8).write(to: binding.root.appending(path: "First.PNG"))
        let gate = Gate(), snapshot = binding.snapshot(["First.PNG", "second.css"])
        var reads = 0
        binding.owner.loadMediaIndex = {
            reads += 1
            if reads == 1 {
                await gate.wait()
                throw BridgeError.unavailable(reason: "one-way sync is running")
            }
            return snapshot
        }
        // A whole-collection commit starts the real owner's journal refresh.
        binding.owner.receive(CoreEvent(seq: 1, generation: 0, kind: .changes(Self.wholeCollectionChange)))
        let refreshing = Task { await binding.owner.mediaResolverForReview() }
        await gate.requested()
        binding.owner.scheduleMediaRefresh(names: ["second.css"], generation: 0)
        if !available {
            binding.owner.receiveLifecycle(.exclusiveBusy(op: .oneWaySync, phase: .working, cancellable: true))
        }
        func opportunity(_ seq: UInt64) {
            binding.owner.receive(CoreEvent(seq: seq, generation: 0,
                kind: available ? .available : .lifecycle(.ready(generation: 0))))
        }
        if opportunityBeforeRefusal { opportunity(2) }
        gate.release()
        #expect(await refreshing.value === resolver)
        #expect(binding.owner.error == nil)
        if !opportunityBeforeRefusal {
            #expect(reads == 1)
            // Neither another commit nor asking for the resolver retries a refusal.
            binding.owner.scheduleMediaRefresh(names: ["First.PNG"], generation: 0)
            #expect(await binding.owner.mediaResolverForReview() === resolver)
            #expect(reads == 1)
            // Another generation's opportunity does not resume this refresh.
            binding.owner.receive(CoreEvent(seq: 2, generation: 99, kind: .available))
            #expect(reads == 1)
            opportunity(3)
            await binding.owner.waitForMediaRefresh()
        }
        await binding.review.model.settled()
        #expect(reads == 2)
        #expect(binding.owner.error == nil)
        // The resolver's index changed and all names survived the deferred read.
        let file = try await resolver.openURLPath("/first.png")
        #expect(try await file.read(offset: 0, count: 32) == Data("synthetic media".utf8))
        await file.close()
        #expect(binding.review.surface.arrivals == [["First.PNG", "second.css"]])
        opportunity(4)
        #expect(reads == 2)
        #expect(await binding.review.model.end())
    }

    @Test(arguments: [true, false])
    func aChangeReceivedDuringExclusiveWorkWaitsForReadyWithoutARefusedRead(prematureAvailable: Bool) async throws {
        let binding = try Binding()
        binding.owner.receiveLifecycle(.ready(generation: 0))
        let resolver = try #require(await binding.owner.mediaResolverForReview())
        var reads = 0
        let snapshot = binding.snapshot(["First.PNG"])
        binding.owner.loadMediaIndex = { reads += 1; return snapshot }
        binding.owner.receiveLifecycle(.exclusiveBusy(op: .oneWaySync, phase: .working, cancellable: true))
        binding.owner.receive(CoreEvent(seq: 1, generation: 0, kind: .changes(Self.wholeCollectionChange)))
        #expect(await binding.owner.mediaResolverForReview() === resolver)
        #expect(reads == 0)
        if prematureAvailable {
            binding.owner.receive(CoreEvent(seq: 2, generation: 0, kind: .available))
            await binding.owner.waitForMediaRefresh()
            #expect(reads == 0)
        }
        binding.owner.receiveLifecycle(.ready(generation: 0))
        // A resolver request would itself start a read and hide lost scheduling.
        await binding.owner.waitForMediaRefresh()
        #expect(reads == 1 && binding.owner.error == nil)
        binding.owner.receive(CoreEvent(seq: 3, generation: 0, kind: .available))
        await binding.owner.waitForMediaRefresh()
        #expect(reads == 1)
    }

    @Test(arguments: [true, false])
    func exclusiveLifecycleStopsFurtherReadsEvenWhenAnInFlightRevisionChanges(refused: Bool) async throws {
        let binding = try Binding()
        binding.owner.receiveLifecycle(.ready(generation: 0))
        let resolver = try #require(await binding.owner.mediaResolverForReview())
        let gate = Gate(), snapshot = binding.snapshot(["First.PNG", "second.css"])
        var reads = 0
        binding.owner.loadMediaIndex = {
            reads += 1
            if reads == 1 {
                await gate.wait()
                if refused { throw BridgeError.busy(runningOperation: "synthetic operation") }
            }
            return snapshot
        }
        binding.owner.scheduleMediaRefresh(names: ["First.PNG"], generation: 0)
        let refreshing = Task { await binding.owner.mediaResolverForReview() }
        await gate.requested()
        binding.owner.receiveLifecycle(.exclusiveBusy(op: .oneWaySync, phase: .working, cancellable: true))
        binding.owner.scheduleMediaRefresh(names: ["second.css"], generation: 0)
        gate.release()
        #expect(await refreshing.value === resolver)
        #expect(await binding.owner.mediaResolverForReview() === resolver)
        #expect(reads == 1 && binding.owner.error == nil)
        binding.owner.receive(CoreEvent(seq: 1, generation: 0, kind: .available))
        await binding.owner.waitForMediaRefresh()
        #expect(reads == 1)
        binding.owner.receiveLifecycle(.ready(generation: 0))
        await binding.owner.waitForMediaRefresh()
        #expect(reads == 2 && binding.owner.error == nil)
    }

    @Test(arguments: [true, false])
    func deferredJournalReadStillReportsAGenuineFailureOnTheNextOpportunity(busy: Bool) async throws {
        let binding = try Binding()
        binding.owner.receiveLifecycle(.ready(generation: 0))
        let resolver = try #require(await binding.owner.mediaResolverForReview())
        var reads = 0
        binding.owner.loadMediaIndex = {
            reads += 1
            if reads == 1 { throw BridgeError.unavailable(reason: "one-way sync is running") }
            if busy { throw BridgeError.busy(runningOperation: "synthetic damaged journal") }
            throw BridgeError.unavailable(reason: "synthetic damaged journal")
        }
        binding.owner.scheduleMediaRefresh(names: [], generation: 0)
        #expect(await binding.owner.mediaResolverForReview() === resolver)
        #expect(binding.owner.error == nil && reads == 1)
        binding.owner.receive(CoreEvent(seq: 1, generation: 0, kind: .available))
        #expect(await binding.owner.mediaResolverForReview() == nil)
        #expect(reads == 2 && binding.owner.error?.contains("synthetic damaged journal") == true)
    }

    private static var wholeCollectionChange: ChangeSet {
        ChangeSet(wholeCollection: true, source: .userUndoable, cards: [], notes: [], notetypes: [], decks: [],
            deckConfigs: [], configKeys: [], tags: [], revlogAdded: [], revlogRemoved: [], mediaAdded: ["First.PNG"], mediaRemoved: [],
            skippedIncomingCards: [], skippedIncomingNotes: [], skippedIncomingDecks: [], collectionRow: true)
    }

    @Test func journalArrivalUpdatesResolverAndFailedOrStaleBindingClosesIt() async throws {
        let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let root = directory.appending(path: "collection.media", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = CollectionLocation(directory: directory)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation())
        owner.loadMediaIndex = { MediaNameSnapshot(generation: 0, root: root, names: []) }
        let resolver = try #require(await owner.mediaResolverForReview())
        await #expect(throws: (any Error).self) { try await resolver.openURLPath("/mixed.png") }
        try Data("asset".utf8).write(to: root.appending(path: "MiXeD.PNG"))
        owner.loadMediaIndex = {
            MediaNameSnapshot(generation: 0, root: root, names: [TrackedMediaName(name: "MiXeD.PNG", caseKey: "mixed.png")])
        }
        owner.scheduleMediaRefresh(names: ["MiXeD.PNG"], generation: 0)
        let refreshed = try #require(await owner.mediaResolverForReview())
        #expect(refreshed === resolver)
        let file = try await resolver.openURLPath("/mixed.png")
        #expect(try await file.read(offset: 0, count: 16) == Data("asset".utf8))
        await file.close()
        owner.loadMediaIndex = { MediaNameSnapshot(generation: 1, root: root, names: []) }
        owner.scheduleMediaRefresh(names: [], generation: 0)
        #expect(await owner.mediaResolverForReview() == nil)
        await #expect(throws: (any Error).self) { try await resolver.openURLPath("/MiXeD.PNG") }
        owner.loadMediaIndex = { throw BridgeError.internal("journal read failed") }
        #expect(await owner.mediaResolverForReview() == nil)
        #expect(owner.error?.contains("journal read failed") == true)
    }

    @Test func bindingRequiresBothGenerationAndCollectionRoot() {
        let root = URL(fileURLWithPath: "/tmp/collection/collection.media")
        #expect(ReviewCollection.acceptsMedia(MediaNameSnapshot(generation: 4, root: root, names: []), generation: 4, root: root))
        #expect(!ReviewCollection.acceptsMedia(MediaNameSnapshot(generation: 3, root: root, names: []), generation: 4, root: root))
        #expect(!ReviewCollection.acceptsMedia(MediaNameSnapshot(generation: 4, root: root.deletingLastPathComponent(), names: []), generation: 4, root: root))
    }

    @Test func ownerArrivalReachesActiveSurfaceAfterIndexUpdateWithoutPresentation() async throws {
        let binding = try Binding()
        await binding.start()
        let resolver = try #require(await binding.owner.mediaResolverForReview())
        binding.review.model.reveal(); await binding.review.model.settled()
        let calls = binding.review.surface.calls
        try Data("generated media".utf8).write(to: binding.root.appending(path: "MiXeD.PNG"))
        let snapshot = binding.snapshot(["MiXeD.PNG"]), surface = binding.review.surface
        binding.owner.loadMediaIndex = { snapshot }
        binding.review.model.retryMedia = { names in
            // The case fallback can only succeed after the owner's index update.
            let file = try await resolver.openURLPath("/mixed.png")
            #expect(try await file.read(offset: 0, count: 32) == Data("generated media".utf8))
            await file.close()
            surface.arrivals.append(names)
            return true
        }
        binding.owner.scheduleMediaRefresh(names: ["MiXeD.PNG", "MiXeD.PNG"], generation: 0)
        _ = await binding.owner.mediaResolverForReview()
        await binding.review.model.settled()
        #expect(binding.review.surface.arrivals == [["MiXeD.PNG"]])
        #expect(binding.review.surface.calls == calls)
        #expect(binding.review.surface.presented == [1])
        #expect(binding.review.model.phase == .answer)
        #expect(binding.review.client.headReads == 0)
        #expect(await binding.review.model.end())
    }

    @Test func pausedArrivalsWaitForResumeAndPresentationReadiness() async throws {
        let binding = try Binding()
        await binding.start()
        try await binding.review.model.pause()
        binding.owner.scheduleMediaRefresh(names: ["late.png"], generation: 0)
        _ = await binding.owner.mediaResolverForReview()
        #expect(binding.review.surface.arrivals.isEmpty)
        var ready = false
        var attempts = 0
        let surface = binding.review.surface
        binding.review.model.retryMedia = { names in
            attempts += 1
            guard ready else { return false }
            surface.arrivals.append(names)
            return true
        }
        try await binding.review.model.resume()
        await binding.review.model.settled()
        #expect(attempts == 1 && binding.review.surface.arrivals.isEmpty)
        ready = true
        binding.review.model.mediaPresentationReady()
        await binding.review.model.settled()
        #expect(binding.review.surface.arrivals == [["late.png"]])
        #expect(binding.review.surface.presented == [1])
        #expect(await binding.review.model.end())
    }

    @Test func overlappingIndexRefreshCoalescesAllNamesAndRejectsOlderSnapshot() async throws {
        let binding = try Binding()
        await binding.start()
        let gate = Gate()
        var reads = 0
        let older = binding.snapshot([]), latest = binding.snapshot(["first.png", "second.css"])
        let surface = binding.review.surface
        binding.owner.loadMediaIndex = {
            reads += 1
            if reads == 1 {
                await gate.wait()
                return older
            }
            #expect(surface.arrivals.isEmpty)
            return latest
        }
        binding.owner.scheduleMediaRefresh(names: ["first.png"], generation: 0)
        let refreshing = Task { await binding.owner.mediaResolverForReview() }
        await gate.requested()
        binding.owner.scheduleMediaRefresh(names: ["second.css", "first.png"], generation: 0)
        gate.release()
        _ = await refreshing.value
        await binding.review.model.settled()
        #expect(reads == 2)
        #expect(binding.review.surface.arrivals == [["first.png", "second.css"]])
        #expect(binding.review.surface.presented == [1])
        #expect(await binding.review.model.end())
    }

    @Test func replacedGenerationDropsPendingNamesAndOldSnapshot() async throws {
        let binding = try Binding()
        await binding.start()
        let oldResolver = try #require(await binding.owner.mediaResolverForReview())
        let gate = Gate()
        var reads = 0
        let older = binding.snapshot(["old.png"]), latest = binding.snapshot([], generation: 1)
        binding.owner.loadMediaIndex = {
            reads += 1
            if reads == 1 { await gate.wait(); return older }
            return latest
        }
        binding.owner.scheduleMediaRefresh(names: ["old.png"], generation: 0)
        let refreshing = Task { await binding.owner.mediaResolverForReview() }
        await gate.requested()
        binding.owner.receiveLifecycle(.ready(generation: 1))
        binding.review.model.generationEnded()
        let next = ReviewCoordinatorTests.Fixture()
        binding.owner.presentReview(next.model)
        await next.model.start()
        // A delayed event from the old collection cannot target this review.
        binding.owner.scheduleMediaRefresh(names: ["stale.png"], generation: 0)
        gate.release()
        _ = await refreshing.value
        await next.model.settled()
        #expect(binding.review.surface.arrivals.isEmpty && next.surface.arrivals.isEmpty)
        await #expect(throws: (any Error).self) { try await oldResolver.openURLPath("/old.png") }
        #expect(await next.model.end())
    }

    @Test func retryFailureUsesExistingErrorRecoveryWithoutRawDiagnostic() async throws {
        let fixture = ReviewCoordinatorTests.Fixture()
        await fixture.model.start()
        var attempts = 0
        fixture.model.retryMedia = { _ in
            attempts += 1
            throw BridgeError.internal("private synthetic path must not appear")
        }
        fixture.model.mediaArrived(["late.png"])
        await fixture.model.settled()
        #expect(attempts == 1)
        #expect(fixture.model.phase == .error)
        #expect(fixture.model.notice == "Couldn’t refresh card media. Try again, or return to Home.")
        #expect(fixture.surface.presented == [1])
        fixture.model.retry(); await fixture.model.settled()
        #expect(fixture.model.phase == .question && attempts == 1)
        #expect(await fixture.model.end())
    }

    @Test func pauseDuringRetryRetainsNamesUntilResume() async throws {
        let fixture = ReviewCoordinatorTests.Fixture()
        await fixture.model.start()
        let gate = Gate(), surface = fixture.surface
        var attempts = 0
        fixture.model.retryMedia = { names in
            attempts += 1
            if attempts == 1 { await gate.wait(); throw CardPage.Failure.superseded }
            surface.arrivals.append(names)
            return true
        }
        fixture.model.mediaArrived(["first.png"])
        await gate.requested()
        fixture.model.beginPause()
        fixture.model.mediaArrived(["second.css", "first.png"])
        gate.release()
        await fixture.model.settled()
        #expect(fixture.model.paused && fixture.model.notice == nil && surface.arrivals.isEmpty)
        try await fixture.model.pause()
        try await fixture.model.resume()
        await fixture.model.settled()
        #expect(surface.arrivals == [["first.png", "second.css"]])
        #expect(attempts == 2 && surface.presented == [1])
        #expect(await fixture.model.end())
    }

    fileprivate final class Binding {
        let review = ReviewCoordinatorTests.Fixture()
        let directory: URL
        let root: URL
        let owner: ReviewCollection
        init(clock: AppClock? = nil) throws {
            directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
            root = directory.appending(path: "collection.media", directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            var configuration = LaunchConfiguration()
            configuration.collectionLocation = CollectionLocation(directory: directory)
            if let clock { configuration.clock = clock }
            owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), maintenanceService: BackupServiceProbe())
            owner.loadDeckTree = { CountedDeckTree(generation: 0, nextChangeAt: Int64.max, nodes: []) }
            let root = root
            owner.loadMediaIndex = { MediaNameSnapshot(generation: 0, root: root, names: []) }
        }
        func snapshot(_ names: [String], generation: UInt64 = 0) -> MediaNameSnapshot {
            MediaNameSnapshot(generation: generation, root: root,
                names: names.map { TrackedMediaName(name: $0, caseKey: $0.lowercased()) })
        }
        func start() async {
            owner.presentReview(review.model)
            await review.model.start()
        }
        isolated deinit { try? FileManager.default.removeItem(at: directory) }
    }

    fileprivate final class Gate {
        private var pending: CheckedContinuation<Void, Never>?
        private var observer: CheckedContinuation<Void, Never>?
        private var waiting = false
        func wait() async {
            await withCheckedContinuation {
                pending = $0; waiting = true
                observer?.resume(); observer = nil
            }
        }
        func requested() async {
            if waiting { return }
            await withCheckedContinuation { observer = $0 }
        }
        func release() { pending?.resume(); pending = nil }
    }
}

extension ReviewCollectionStartupTests {
    @Test(.timeLimit(.minutes(1)), arguments: ["beforeRefusal", "afterRefusal", "none"])
    func readyDuringOpeningDoesNotLeaveTheJournalDeferred(opportunity: String) async throws {
        try await withMediaStartupOwner { owner, root in
            let gate = ReviewMediaBindingTests.Gate()
            var reads = 0
            owner.loadMediaIndex = {
                reads += 1
                if reads == 1 {
                    await gate.wait()
                    throw BridgeError.unavailable(reason: "one-way sync is running")
                }
                return MediaNameSnapshot(generation: owner.generation, root: root, names: [])
            }
            owner.startupStep = { step in
                guard step == "mediaRead" else { return }
                #expect(reads == 1 && owner.error == nil)
                if opportunity == "afterRefusal" { owner.receiveLifecycle(.ready(generation: owner.generation)) }
            }
            let starting = Task { await owner.start() }
            await gate.requested()
            if opportunity == "beforeRefusal" { owner.receiveLifecycle(.ready(generation: owner.generation)) }
            gate.release()
            await starting.value
            owner.startupStep = nil
            // Opening's completion must drain a pending Ready without a reader.
            await owner.waitForMediaRefresh()
            #expect(owner.state == .ready && owner.error == nil)
            #expect(reads == (opportunity == "none" ? 1 : 2))
            owner.receive(CoreEvent(seq: 1, generation: owner.generation, kind: .available))
            await owner.waitForMediaRefresh()
            #expect(reads == 2)
        }
    }

    @Test(arguments: ["retention", "resume"], [true, false])
    func deferredJournalRetriesAfterHostRetentionOrResume(opportunity: String, signalled: Bool) async throws {
        try await withMediaStartupOwner { owner, root in
            await owner.start()
            try #require(owner.state == .ready)
            let resolver = try #require(await owner.mediaResolverForReview())
            var reads = 0
            owner.loadMediaIndex = {
                reads += 1
                if reads == 1 { throw BridgeError.unavailable(reason: "one-way sync is running") }
                return MediaNameSnapshot(generation: owner.generation, root: root, names: [])
            }
            owner.scheduleMediaRefresh(names: [], generation: owner.generation)
            #expect(await owner.mediaResolverForReview() === resolver)
            #expect(reads == 1 && owner.error == nil)
            if opportunity == "retention" {
                try owner.beginEntryActivation()
                try await owner.drainEntryActivation()
                if signalled { owner.receiveLifecycle(.ready(generation: owner.generation)) }
                await owner.waitForMediaRefresh()
                #expect(reads == 1)
                #expect(await owner.finishEntryActivation(candidateActive: true))
            } else {
                owner.setForeground(false)
                await owner.waitForLifecycle()
                if signalled { owner.receiveLifecycle(.ready(generation: owner.generation)) }
                await owner.waitForMediaRefresh()
                #expect(reads == 1)
                owner.setForeground(true)
                await owner.waitForLifecycle()
            }
            await owner.waitForMediaRefresh()
            #expect(reads == 2 && owner.error == nil)
            owner.receive(CoreEvent(seq: 1, generation: owner.generation, kind: .available))
            await owner.waitForMediaRefresh()
            #expect(reads == 2)
        }
    }

    private func withMediaStartupOwner(_ body: (ReviewCollection, URL) async throws -> Void) async throws {
        let files = FileManager.default
        let directory = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: directory) }
        try files.createDirectory(at: directory, withIntermediateDirectories: true)
        let source = try #require(Bundle.module.url(forResource: "schema-18", withExtension: "anki2"))
        try files.copyItem(at: source, to: directory.appending(path: "collection.anki2"))
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = CollectionLocation(directory: directory)
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        configuration.timeZone = TimeZone(secondsFromGMT: 0)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
            sync: SyncCoordinator(directory: directory, defaults: nil),
            providerDirectory: directory.appending(path: "synthetic-installation"), maintenanceService: BackupServiceProbe())
        do {
            try await body(owner, directory.appending(path: "collection.media", directoryHint: .isDirectory))
            #expect(await owner.close())
        } catch {
            _ = await owner.close()
            throw error
        }
    }

    @Test func closeDuringIndexRefreshCannotDeliverOrReopenResolver() async throws {
        let binding = try ReviewMediaBindingTests.Binding()
        await binding.start()
        let gate = ReviewMediaBindingTests.Gate()
        let snapshot = binding.snapshot(["late.png"])
        binding.owner.loadMediaIndex = { await gate.wait(); return snapshot }
        binding.owner.scheduleMediaRefresh(names: ["late.png"], generation: 0)
        let refreshing = Task { await binding.owner.mediaResolverForReview() }
        await gate.requested()
        // No core host is open in this focused owner fixture.
        #expect(await binding.owner.close())
        gate.release()
        #expect(await refreshing.value == nil)
        #expect(binding.review.surface.arrivals.isEmpty)
        #expect(binding.review.model.phase == .ended)
    }

}
