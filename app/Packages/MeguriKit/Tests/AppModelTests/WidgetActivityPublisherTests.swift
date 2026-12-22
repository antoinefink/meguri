@testable import AppModel
@testable import CoreBridge
import Foundation
import HeatmapKit
import Testing

/// The Home Screen widget's file (`stats/widget-families` F0): written after 2 s of quiet,
/// at once before the collection suspends, only when its bytes change, never from a failed read.
@MainActor
@Suite struct WidgetActivityPublisherTests {
    /// The Home scope's read: `studied` days ago have `value` reviews each.
    nonisolated final class FakeService: ActivityService, @unchecked Sendable {
        private let lock = NSLock()
        private var _reads = 0
        private var _studied: Set<Int> = [0, 1, 2]
        private var _value: UInt32 = 5
        private var _fails = false
        private var _readWaits: [(count: Int, continuation: CheckedContinuation<Void, Never>)] = []
        private var _holding = false
        private var _held: [CheckedContinuation<Void, Never>] = []
        private let parkedReads = AsyncStream<Int>.makeStream()
        /// Reads that start from now on wait until `release()`.
        func hold() { lock.withLock { _holding = true } }
        /// Lets the oldest held read finish; later reads keep waiting.
        func releaseOne() {
            let first = lock.withLock { _held.isEmpty ? nil : _held.removeFirst() }
            first?.resume()
        }
        func release() {
            let held = lock.withLock { () -> [CheckedContinuation<Void, Never>] in
                _holding = false
                defer { _held.removeAll() }
                return _held
            }
            held.forEach { $0.resume() }
        }
        var reads: Int { lock.withLock { _reads } }
        var isHeld: Bool { lock.withLock { !_held.isEmpty } }
        /// Waits for this exact read to park, bounded without polling or blocking cancellation.
        func waitUntilHeld(_ read: Int) async -> Bool {
            await withTaskGroup(of: Bool.self) { group in
                group.addTask {
                    for await number in self.parkedReads.stream {
                        if number == read { return true }
                    }
                    return false
                }
                group.addTask {
                    try? await Task.sleep(for: .seconds(5))
                    return false
                }
                let held = await group.next() ?? false
                group.cancelAll()
                return held
            }
        }
        func set(studied: Set<Int>? = nil, value: UInt32? = nil, fails: Bool? = nil) {
            lock.withLock {
                if let studied { _studied = studied }
                if let value { _value = value }
                if let fails { _fails = fails }
            }
        }
        /// Returns once `count` reads have started.
        func reads(atLeast count: Int) async {
            await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
                let done = lock.withLock { () -> Bool in
                    guard _reads < count else { return true }
                    _readWaits.append((count, continuation))
                    return false
                }
                if done { continuation.resume() }
            }
        }

        func heatmap(deckID: Int64?) async throws(BridgeError) -> ActivityDays { try await heatmapHistory(deckID: deckID) }

        func heatmapHistory(deckID: Int64?) async throws(BridgeError) -> ActivityDays {
            let (readNumber, studied, value, fails, reached) = lock.withLock {
                _reads += 1
                let reached = _readWaits.filter { $0.count <= _reads }
                _readWaits.removeAll { $0.count <= _reads }
                return (_reads, _studied, _value, _fails, reached.map(\.continuation))
            }
            reached.forEach { $0.resume() }
            if lock.withLock({ _holding }) {
                await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
                    let wait = lock.withLock { () -> Bool in
                        guard _holding else { return false }
                        _held.append(continuation)
                        parkedReads.continuation.yield(readNumber)
                        return true
                    }
                    if !wait { continuation.resume() }
                }
            }
            if fails { throw .unavailable(reason: "exclusive phase") }
            let history = Dictionary(uniqueKeysWithValues: studied.map { ($0, value) })
            let counts = (0..<371).map { history[$0] ?? 0 }
            return ActivityDays(generation: 1, schedulerDay: 10, nextDayAt: 1_796_097_600,
                                today: .init(year: 2026, month: 11, day: 30, weekday: 2), counts: counts, history: history)
        }
    }

    /// The debounce's wait, released by the test; a cancelled wait ends at once.
    final class Sleeper {
        private var waiting: [(id: Int, continuation: CheckedContinuation<Void, any Error>)] = []
        private var count = 0
        var started: Int { count }
        var asleep: Int { waiting.count }

        func sleep() async throws {
            count += 1
            let id = count
            try await withTaskCancellationHandler(operation: { try await self.park(id) }, onCancel: { [weak self] in
                Task { @MainActor in self?.cancel(id) }
            })
        }
        private func park(_ id: Int) async throws {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
                if Task.isCancelled { continuation.resume(throwing: CancellationError()) }
                else { waiting.append((id, continuation)) }
            }
        }
        func wake() {
            let woken = waiting
            waiting.removeAll()
            woken.forEach { $0.continuation.resume() }
        }
        private func cancel(_ id: Int) {
            guard let index = waiting.firstIndex(where: { $0.id == id }) else { return }
            waiting.remove(at: index).continuation.resume(throwing: CancellationError())
        }
    }

    private let directory = FileManager.default.temporaryDirectory.appending(path: "widget-activity-\(UUID().uuidString)")
    private var file: URL { directory.appending(path: WidgetActivitySnapshot.fileName) }

    private func publisher(_ service: FakeService, _ sleeper: Sleeper, reloads: @escaping () -> Void = {}) throws -> WidgetActivityPublisher {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return WidgetActivityPublisher(service: service, file: file, firstWeekday: { 1 },
                                       sleep: { _ in try await sleeper.sleep() }, reload: reloads)
    }

    /// Lets queued main-actor work run until `condition` holds, or gives up after a bound.
    private func settle(_ condition: () -> Bool) async {
        var turns = 0
        while !condition(), turns < 10_000 {
            await Task.yield()
            turns += 1
        }
    }

    private func written() -> WidgetActivitySnapshot? {
        (try? Data(contentsOf: file)).flatMap(WidgetActivitySnapshot.decode)
    }

    private static func reviews() -> ChangeSet {
        ChangeSet(wholeCollection: false, source: .userUndoable, cards: [], notes: [], notetypes: [], decks: [], deckConfigs: [],
                  configKeys: [], tags: [], revlogAdded: [1], revlogRemoved: [], mediaAdded: [], mediaRemoved: [],
                  skippedIncomingCards: [], skippedIncomingNotes: [], skippedIncomingDecks: [], collectionRow: false)
    }

    @Test func reviewAnswersStayDirtyWithoutDebouncingUntilTheReviewCloses() async throws {
        let service = FakeService(), sleeper = Sleeper()
        let publisher = try publisher(service, sleeper)
        publisher.reviewOpenChanged(true)
        for _ in 0..<20 { publisher.changesCommitted(Self.reviews()) }
        #expect(service.reads == 0 && sleeper.started == 0)
        publisher.reviewOpenChanged(false)
        await settle { sleeper.asleep == 1 }
        #expect(sleeper.started == 1)
        sleeper.wake()
        await service.reads(atLeast: 1)
        await publisher.flushPending()
        #expect(service.reads == 1 && written()?.counts.first == 5)
    }

    @Test func backgroundFlushStillWritesMidReviewAndFurtherAnswersStayDeferred() async throws {
        let service = FakeService(), sleeper = Sleeper()
        let publisher = try publisher(service, sleeper)
        publisher.reviewOpenChanged(true)
        publisher.changesCommitted(Self.reviews())
        publisher.startFlush()
        await publisher.flushPending()
        #expect(service.reads == 1 && written() != nil && sleeper.started == 0)
        publisher.changesCommitted(Self.reviews())
        await publisher.flushPending()
        #expect(service.reads == 2 && sleeper.started == 0)
        // Explicit day and generation changes keep their existing scheduling mid-review.
        publisher.dayChanged()
        await settle { sleeper.asleep == 1 }
        sleeper.wake()
        await service.reads(atLeast: 3)
        await publisher.flushPending()
        publisher.generationChanged(to: 2)
        await settle { sleeper.asleep == 1 }
        sleeper.wake()
        await service.reads(atLeast: 4)
        await publisher.flushPending()
        #expect(service.reads == 4)
    }

    @Test func changesInQuickSuccessionWriteOnceAfterTheQuiet() async throws {
        let service = FakeService(), sleeper = Sleeper()
        var reloads = 0
        let publisher = try publisher(service, sleeper) { reloads += 1 }
        for _ in 0..<10 { publisher.changesCommitted(Self.reviews()) }
        await settle { sleeper.started == 10 && sleeper.asleep == 1 }
        #expect(sleeper.started == 10 && sleeper.asleep == 1)
        #expect(service.reads == 0 && written() == nil)
        sleeper.wake()
        await service.reads(atLeast: 1)
        // Waits for the write in flight, then reads again: the same data, no second write.
        await publisher.flushNow()
        #expect(service.reads == 2)
        #expect(reloads == 1)
        #expect(written()?.streak == 3)
        #expect(written()?.counts.prefix(4) == [5, 5, 5, 0])
    }

    @Test func unchangedDataIsNotWrittenAgain() async throws {
        let service = FakeService(), sleeper = Sleeper()
        var reloads = 0
        let publisher = try publisher(service, sleeper) { reloads += 1 }
        await publisher.flushNow()
        let first = try FileManager.default.attributesOfItem(atPath: file.path)[.modificationDate] as? Date
        await publisher.flushNow()
        #expect(reloads == 1)
        #expect(try FileManager.default.attributesOfItem(atPath: file.path)[.modificationDate] as? Date == first)
        service.set(value: 9)
        await publisher.flushNow()
        #expect(reloads == 2)
        #expect(written()?.counts.first == 9)
    }

    @Test func aFlushWritesAtOnceAndCancelsTheWait() async throws {
        let service = FakeService(), sleeper = Sleeper()
        let publisher = try publisher(service, sleeper)
        publisher.sessionEnded()
        await settle { sleeper.asleep == 1 }
        #expect(sleeper.started == 1)
        await publisher.flushNow()
        #expect(service.reads == 1)
        #expect(written() != nil)
        await settle { sleeper.asleep == 0 }
        #expect(sleeper.asleep == 0)
        // The cancelled wait never reads.
        #expect(service.reads == 1)
    }

    @Test func aFailedReadKeepsTheFileAndRetriesWhenTheCollectionIsReady() async throws {
        let service = FakeService(), sleeper = Sleeper()
        var reloads = 0
        let publisher = try publisher(service, sleeper) { reloads += 1 }
        await publisher.flushNow()
        let before = try Data(contentsOf: file)
        service.set(value: 7, fails: true)
        await publisher.flushNow()
        #expect(try Data(contentsOf: file) == before)
        service.set(fails: false)
        publisher.collectionReady()
        await settle { sleeper.asleep == 1 }
        #expect(sleeper.started == 1)
        sleeper.wake()
        await service.reads(atLeast: 3)
        await publisher.flushNow()
        #expect(written()?.counts.first == 7)
        #expect(reloads == 2)
        // Ready again without a failure: nothing to retry.
        publisher.collectionReady()
        await settle { sleeper.started > 1 }
        #expect(sleeper.started == 1)
    }

    @Test func membershipChangesDoNotMoveTheHomeScope() async throws {
        let service = FakeService(), sleeper = Sleeper()
        let publisher = try publisher(service, sleeper)
        let decks = ChangeSet(wholeCollection: false, source: .userUndoable, cards: [], notes: [], notetypes: [],
                              decks: [.init(id: 1, change: .updated)], deckConfigs: [], configKeys: [], tags: [],
                              revlogAdded: [], revlogRemoved: [], mediaAdded: [], mediaRemoved: [],
                              skippedIncomingCards: [], skippedIncomingNotes: [], skippedIncomingDecks: [], collectionRow: false)
        publisher.changesCommitted(decks)
        await settle { sleeper.started > 0 }
        #expect(sleeper.started == 0)
        publisher.dayChanged()
        publisher.generationChanged(to: 2)
        await settle { sleeper.started == 2 && sleeper.asleep == 1 }
        #expect(sleeper.started == 2 && sleeper.asleep == 1)
    }

    /// The background sequence's flush spends no read when nothing changed since the last write.
    @Test func flushPendingReadsOnlyWhenSomethingChanged() async throws {
        let service = FakeService(), sleeper = Sleeper()
        var reloads = 0
        let publisher = try publisher(service, sleeper) { reloads += 1 }
        await publisher.flushPending()
        #expect(service.reads == 0 && written() == nil)
        publisher.sessionEnded()
        await publisher.flushPending()
        #expect(service.reads == 1 && reloads == 1)
        #expect(written() != nil)
        await publisher.flushPending()
        #expect(service.reads == 1)
    }

    @Test func flushPendingWritesAnEventAcceptedDuringItsOwnWrite() async throws {
        let service = FakeService(), sleeper = Sleeper()
        let publisher = try publisher(service, sleeper)
        service.hold()
        defer { service.release() }
        publisher.sessionEnded()
        let flushed = Task { await publisher.flushPending() }
        try #require(await service.waitUntilHeld(1))
        try #require(service.isHeld)
        service.set(value: 8)
        publisher.dayChanged()
        service.release()
        await flushed.value
        #expect(service.reads == 2)
        #expect(written()?.counts.first == 8)
    }

    /// A file that could not be written is written by the next flush; a later success clears
    /// the failure, so an unchanged flush reads nothing again.
    @Test func aFailedWriteIsRetriedAndASuccessEndsTheRetries() async throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let service = FakeService(), sleeper = Sleeper()
        let target = file
        let available = Available()
        let publisher = WidgetActivityPublisher(service: service, locate: { available.value ? target : nil }, firstWeekday: { 1 },
                                                sleep: { _ in try await sleeper.sleep() }, reload: {})
        publisher.sessionEnded()
        await publisher.flushPending()
        #expect(service.reads == 1 && written() == nil)
        available.value = true
        await publisher.flushPending()
        #expect(service.reads == 2 && written() != nil)
        await publisher.flushPending()
        #expect(service.reads == 2)
    }

    @Test func flushPendingRetriesAReadThatFailsWhileItWaits() async throws {
        defer { try? FileManager.default.removeItem(at: directory) }
        let service = FakeService(), sleeper = Sleeper()
        var reloads = 0
        let publisher = try publisher(service, sleeper) { reloads += 1 }
        await publisher.flushNow()
        let before = try Data(contentsOf: file)
        service.set(value: 8, fails: true)
        service.hold()
        defer { service.release() }
        publisher.sessionEnded()
        publisher.startFlush()
        try #require(await service.waitUntilHeld(2))
        // Availability races the held failure, before the publisher knows to retry.
        publisher.collectionReady()
        service.set(fails: false)
        #expect(try Data(contentsOf: file) == before)
        #expect(reloads == 1)
        // This actor cannot run the release task until flushPending yields to the
        // in-flight write. That read captured its failure before being held.
        let release = Task { @MainActor in service.release() }
        await publisher.flushPending()
        await release.value
        #expect(service.reads == 3)
        #expect(written()?.counts.first == 8)
        #expect(reloads == 2)
        await publisher.flushPending()
        #expect(service.reads == 3 && reloads == 2)
    }

    /// Whether the App Group container can be found, switched by the test.
    nonisolated final class Available: @unchecked Sendable {
        private let lock = NSLock()
        private var _value = false
        var value: Bool {
            get { lock.withLock { _value } }
            set { lock.withLock { _value = newValue } }
        }
    }

    /// A write queued while the background flush waits for the one in flight is waited for too,
    /// so it never runs after the collection suspends.
    @Test func flushPendingWaitsForAWriteQueuedWhileItWaited() async throws {
        let service = FakeService(), sleeper = Sleeper()
        let publisher = try publisher(service, sleeper)
        publisher.sessionEnded()
        await settle { sleeper.asleep == 1 }
        service.hold()
        defer { service.release() }
        publisher.startFlush()
        try #require(await service.waitUntilHeld(1))
        try #require(service.reads == 1 && service.isHeld)
        await settle { sleeper.asleep == 0 }
        let finished = Available()
        let flushed = Task { await publisher.flushPending(); finished.value = true }
        // The flush is now waiting for the held write.
        await settle { false }
        // An event during the wait; startFlush synchronously queues a second write.
        service.set(value: 8)
        publisher.dayChanged()
        await settle { sleeper.started == 2 && sleeper.asleep == 1 }
        #expect(sleeper.started == 2 && sleeper.asleep == 1)
        publisher.startFlush()
        try #require(service.isHeld)
        service.releaseOne()
        try #require(await service.waitUntilHeld(2))
        try #require(service.reads == 2 && service.isHeld)
        // The second write's read is held: the flush must still be waiting for it.
        await settle { finished.value }
        #expect(!finished.value)
        // Another event during the second wait queues a third write.
        service.set(value: 9)
        publisher.dayChanged()
        await settle { sleeper.started == 3 && sleeper.asleep == 1 }
        #expect(sleeper.started == 3 && sleeper.asleep == 1)
        publisher.startFlush()
        try #require(service.isHeld)
        service.releaseOne()
        try #require(await service.waitUntilHeld(3))
        try #require(service.reads == 3 && service.isHeld)
        #expect(written()?.counts.first == 8)
        // The third read is held too: the flush must keep waiting.
        await settle { finished.value }
        #expect(!finished.value)
        service.release()
        await flushed.value
        #expect(written()?.counts.first == 9)
    }

    /// Leaving the screen inside the quiet period writes the pending change at once.
    @Test func startFlushWritesWhatIsPendingWithoutWaitingForTheQuiet() async throws {
        let service = FakeService(), sleeper = Sleeper()
        let publisher = try publisher(service, sleeper)
        publisher.startFlush()
        await settle { service.reads > 0 }
        #expect(service.reads == 0)
        publisher.changesCommitted(Self.reviews())
        await settle { sleeper.asleep == 1 }
        publisher.startFlush()
        await service.reads(atLeast: 1)
        // Nothing is pending any more: this waits for the write in flight.
        await publisher.flushPending()
        #expect(service.reads == 1)
        #expect(written() != nil)
        await settle { sleeper.asleep == 0 }
        #expect(sleeper.asleep == 0)
    }

    @Test func noReviewAtAllIsWrittenAsNoHistory() async throws {
        let service = FakeService(), sleeper = Sleeper()
        service.set(studied: [])
        let publisher = try publisher(service, sleeper)
        await publisher.flushNow()
        #expect(written()?.state == .noHistory)
        #expect(written()?.streak == 0)
    }

    /// The streak counts the whole history, past the 371 days the grid holds; today without
    /// a review yet keeps yesterday's streak.
    @Test func theStreakComesFromTheWholeHistory() {
        func days(_ studied: Set<Int>) -> ActivityDays {
            let history = Dictionary(uniqueKeysWithValues: studied.map { ($0, UInt32(3)) })
            return ActivityDays(generation: 1, schedulerDay: 10, nextDayAt: 100, today: .init(year: 2026, month: 11, day: 30, weekday: 2),
                                counts: (0..<371).map { history[$0] ?? 0 }, history: history)
        }
        #expect(WidgetActivityPublisher.snapshot(from: days(Set(0..<400)), firstWeekday: 2).streak == 400)
        #expect(WidgetActivityPublisher.snapshot(from: days(Set(1..<6)), firstWeekday: 2).streak == 5)
        #expect(WidgetActivityPublisher.snapshot(from: days([-1, 1]), firstWeekday: 2).streak == 2)
        // The longest streak also counts the whole history, a review dated after today on today.
        #expect(WidgetActivityPublisher.snapshot(from: days(Set(0..<5).union(100..<161)), firstWeekday: 2).longestStreak == 61)
        #expect(WidgetActivityPublisher.snapshot(from: days([-2, 1, 2]), firstWeekday: 2).longestStreak == 3)
        #expect(WidgetActivityPublisher.snapshot(from: days([]), firstWeekday: 2).longestStreak == 0)
        let snapshot = WidgetActivityPublisher.snapshot(from: days([0]), firstWeekday: 2)
        #expect(snapshot.firstWeekday == 2 && snapshot.nextDayAt == 100 && snapshot.counts.count == 371)
    }
}
