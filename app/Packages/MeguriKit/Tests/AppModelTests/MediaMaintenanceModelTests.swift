@testable import CoreBridge
import Foundation
import Synchronization
import Testing
@testable import AppModel

@Suite @MainActor struct MediaMaintenanceModelTests {
    @Test func weeklyIdleScanIsReadOnlyAndPersistsOnlySuccessForThisCollection() async throws {
        let time = MediaTestClock(), service = MediaTestService()
        let suite = "media-maintenance-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        var identity = "collection-a"
        func model() -> MediaMaintenanceModel {
            MediaMaintenanceModel(service: service, clock: time.clock, defaults: defaults,
                                  identity: { identity })
        }
        let owner = model()
        owner.update(.init(generation: 1, foreground: true, idle: true))
        owner.tick()
        #expect(owner.work == nil) // Wait until the app has been idle for at least one minute.
        time.advance(61)
        owner.tick(); await owner.waitForOperation()
        #expect(await service.calls() == ["inspect"])
        #expect(owner.report?.missing == ["missing.m4a"])
        #expect(owner.report?.unused == ["unused.jpg"])
        #expect(owner.lastSuccess == time.now)
        time.advance(MediaMaintenanceModel.week - 1)
        owner.tick(); await owner.waitForOperation()
        #expect(await service.calls() == ["inspect"])
        let reopened = model()
        reopened.update(.init(generation: 2, foreground: true, idle: true))
        #expect(reopened.lastSuccess == owner.lastSuccess)
        #expect(!reopened.due)
        time.advance(61)
        reopened.tick(); await reopened.waitForOperation()
        #expect(await service.calls() == ["inspect", "inspect"])
        identity = "replacement"
        reopened.update(.init(generation: 3, foreground: true, idle: true))
        #expect(reopened.lastSuccess == nil)
        #expect(reopened.report == nil)
        #expect(reopened.due)
    }
    @Test func cadenceFollowsFileIdentityAcrossPathsAndRetainsOtherCollections() async throws {
        let files = FileManager.default, root = files.temporaryDirectory.appending(path: "synthetic-cadence-\(UUID().uuidString)")
        try files.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? files.removeItem(at: root) }
        var path = root.appending(path: "original.anki2")
        try Data("synthetic collection".utf8).write(to: path)
        let first = try #require(MediaMaintenanceModel.collectionIdentity(at: path))
        // Ordinary in-place writes preserve identity; replacement does not.
        try Data("synthetic changed collection".utf8).write(to: path)
        #expect(MediaMaintenanceModel.collectionIdentity(at: path) == first)
        let suite = "media-cadence-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let time = MediaTestClock(), service = MediaTestService()
        func model() -> MediaMaintenanceModel {
            MediaMaintenanceModel(service: service, clock: time.clock, defaults: defaults,
                                  identity: { MediaMaintenanceModel.collectionIdentity(at: path) })
        }
        let original = model()
        original.update(.init(generation: 1, foreground: true, idle: true))
        original.scan(); await original.waitForOperation()
        let moved = root.appending(path: "moved.anki2")
        try files.moveItem(at: path, to: moved); path = moved
        #expect(MediaMaintenanceModel.collectionIdentity(at: path) == first)
        let reopened = model()
        reopened.update(.init(generation: 2, foreground: true, idle: true))
        #expect(reopened.lastSuccess == original.lastSuccess && !reopened.due)
        // Keep the original file alive so the replacement cannot reuse its inode.
        try files.moveItem(at: path, to: root.appending(path: "retained.anki2"))
        try Data("synthetic replacement".utf8).write(to: path)
        let replacement = try #require(MediaMaintenanceModel.collectionIdentity(at: path))
        #expect(replacement != first)
        reopened.update(.init(generation: 3, foreground: true, idle: true))
        #expect(reopened.lastSuccess == nil && reopened.due)
        reopened.scan(); await reopened.waitForOperation()
        path = root.appending(path: "retained.anki2")
        let returned = model()
        returned.update(.init(generation: 4, foreground: true, idle: true))
        #expect(returned.lastSuccess == original.lastSuccess && !returned.due)
        let saved = try #require(defaults.dictionary(forKey: "mediaCheck.lastSuccess"))
        #expect(Set(saved.keys) == Set([first, replacement]))
        #expect(defaults.dictionaryRepresentation().keys.filter { $0.hasPrefix("mediaCheck.") } == ["mediaCheck.lastSuccess"])
    }
    @Test func foregroundAndActivityPostponeDueScansAndClockRollbackIsDue() async {
        let time = MediaTestClock(), service = MediaTestService()
        let model = MediaMaintenanceModel(service: service, clock: time.clock)
        for context in [MediaMaintenanceModel.Context(generation: nil, foreground: true, idle: true),
                        .init(generation: 1, foreground: false, idle: true),
                        .init(generation: 1, foreground: true, idle: false)] {
            model.update(context); time.advance(100); model.tick()
            #expect(model.work == nil)
        }
        #expect(await service.calls().isEmpty)
        model.update(.init(generation: 1, foreground: true, idle: true)); time.advance(61)
        model.tick(); await model.waitForOperation()
        #expect(!model.due)
        time.advance(-120)
        #expect(model.due)
    }
    @Test func cancelledOrReplacedScanCannotPublishOrAdvanceCadence() async {
        for replacing in [false, true] {
            let time = MediaTestClock(), service = MediaTestService(held: true)
            let model = MediaMaintenanceModel(service: service, clock: time.clock)
            model.update(.init(generation: 1, foreground: true, idle: true))
            model.scan()
            await service.waitUntilEntered()
            if replacing { model.update(.init(generation: 2, foreground: true, idle: true)) }
            else { model.cancel() }
            await service.release()
            await model.waitForOperation()
            #expect(model.report == nil)
            #expect(model.lastSuccess == nil)
            #expect(model.due)
            model.scan(); await model.waitForOperation()
            #expect(model.report?.generation == (replacing ? 2 : 1))
            #expect(model.lastSuccess != nil)
        }
    }
    @Test func scheduledScanYieldsToActivityAndOldResultCannotReplaceNewGeneration() async {
        let time = MediaTestClock(), service = MediaTestService(held: true)
        let model = MediaMaintenanceModel(service: service, clock: time.clock)
        model.update(.init(generation: 1, foreground: true, idle: true)); time.advance(61)
        model.tick(); await service.waitUntilEntered()
        model.update(.init(generation: 1, foreground: true, idle: false))
        await service.release(); await model.waitForOperation()
        #expect(model.lastSuccess == nil)
        model.update(.init(generation: 1, foreground: true, idle: true))
        model.tick(); #expect(model.work == nil)
        time.advance(61); model.tick(); await model.waitForOperation()
        #expect(model.lastSuccess != nil)
        #expect(await service.calls() == ["inspect", "inspect"])
    }
    @Test func explicitTrashRequiresExactReportThenRestoreInvalidatesDetection() async throws {
        let service = MediaTestService(), model = MediaMaintenanceModel(service: service)
        model.update(.init(generation: 1, foreground: true, idle: true))
        model.scan(); await model.waitForOperation()
        let first = try #require(model.report)
        model.scan(); await model.waitForOperation()
        model.moveToTrash(confirming: first)
        #expect(model.failure == .stale)
        #expect(await service.calls() == ["inspect", "inspect"])
        let latest = try #require(model.report)
        model.moveToTrash(confirming: latest); await model.waitForOperation()
        #expect(model.trashResult?.names == ["unused.jpg"])
        #expect(model.trashSummary?.entries == 1)
        #expect(model.report == nil)
        model.restore(); await model.waitForOperation()
        #expect(model.restored)
        #expect(model.trashSummary?.entries == 0)
        #expect(model.report == nil)
        #expect(await service.calls() == ["inspect", "inspect", "trash", "restore"])
    }
    @Test func failedScanRemainsDueAndPartialTrashKeepsRecoverableOutcome() async throws {
        let service = MediaTestService(), model = MediaMaintenanceModel(service: service)
        model.update(.init(generation: 1, foreground: true, idle: true))
        await service.failScan()
        model.scan(); await model.waitForOperation()
        #expect(model.failure == .scan)
        #expect(model.lastSuccess == nil)
        #expect(model.due)
        model.scan(); await model.waitForOperation()
        let report = try #require(model.report)
        await service.partiallyFailTrash()
        model.moveToTrash(confirming: report); await model.waitForOperation()
        #expect(model.failure == .trash)
        #expect(model.trashResult?.names == ["unused.jpg"])
        #expect(model.trashResult?.cancelled == true)
        #expect(model.trashSummary?.entries == 1)
        #expect(model.report == nil)
    }
    @Test func acceptedMutationFailuresSurviveCancelAndActivityButNeverReplacement() async throws {
        for mutation in [MediaMaintenanceModel.Work.trash, .restore] {
            for interruption in 0..<3 { // Explicit cancel, activity loss, generation replacement.
                let service = MediaTestService(), model = MediaMaintenanceModel(service: service)
                model.update(.init(generation: 1, foreground: true, idle: true))
                model.scan(); await model.waitForOperation()
                if mutation == .restore {
                    model.moveToTrash(confirming: try #require(model.report)); await model.waitForOperation()
                    model.scan(); await model.waitForOperation()
                }
                await service.failMutation(mutation == .trash ? "trash" : "restore")
                model.refreshTrash(); await model.waitForOperation()
                #expect(model.report != nil && model.trashSummary != nil)
                await service.hold(mutation == .trash ? "trash" : "restore")
                if mutation == .trash { model.moveToTrash(confirming: try #require(model.report)) }
                else { model.restore() }
                await service.waitUntilEntered()
                #expect(model.report == nil && model.trashSummary == nil)
                if interruption == 0 { model.cancel() }
                else { model.update(.init(generation: interruption == 2 ? 2 : 1, foreground: true, idle: false)) }
                do { try await service.waitForCancellation() }
                catch { await service.release(); await model.waitForOperation(); throw error }
                await service.release(); await model.waitForOperation()
                #expect(model.failure == (interruption == 2 ? nil : mutation == .trash ? .trash : .restore))
                #expect(model.report == nil && model.reportDate == nil && model.trashSummary == nil)
                #expect(model.trashResult == nil && !model.restored)
                model.update(.init(generation: model.context.generation, foreground: true, idle: true))
                model.refreshTrash(); await model.waitForOperation()
                #expect(model.trashSummary?.entries == 1) // Partial effects remain discoverable on-device.
                #expect(model.canRestore)
            }
        }
    }
    @Test func acceptedTypedMutationOutcomesSurviveActivityLossAndCancellation() async throws {
        for replacing in [false, true] {
            let service = MediaTestService(), model = MediaMaintenanceModel(service: service)
            model.update(.init(generation: 1, foreground: true, idle: true))
            model.scan(); await model.waitForOperation()
            await service.partiallyFailTrash(); await service.hold("trash")
            model.moveToTrash(confirming: try #require(model.report)); await service.waitUntilEntered()
            model.update(.init(generation: replacing ? 2 : 1, foreground: false, idle: false))
            model.cancel(); await service.release(); await model.waitForOperation()
            #expect(model.trashResult?.names == (replacing ? nil : ["unused.jpg"]))
            #expect(model.trashSummary?.entries == (replacing ? nil : 1))
            #expect(model.failure == (replacing ? nil : .trash))
        }
    }
    @Test func completedRestoreSurvivesCancellationButNeverReplacement() async throws {
        for replacing in [false, true] {
            let service = MediaTestService(), model = MediaMaintenanceModel(service: service)
            model.update(.init(generation: 1, foreground: true, idle: true))
            model.scan(); await model.waitForOperation()
            model.moveToTrash(confirming: try #require(model.report)); await model.waitForOperation()
            await service.hold("restore"); model.restore(); await service.waitUntilEntered()
            model.cancel()
            model.update(.init(generation: replacing ? 2 : 1, foreground: false, idle: false))
            await service.release(); await model.waitForOperation()
            #expect(model.restored == !replacing)
            #expect(model.trashSummary?.entries == (replacing ? nil : 0))
            #expect(model.report == nil && model.failure == nil)
        }
    }
    @Test func stoppedOwnerNoLongerReadsContextOrSchedulesWork() async {
        let time = MediaTestClock(), service = MediaTestService()
        let model = MediaMaintenanceModel(service: service, clock: time.clock)
        var reads = 0
        model.start { reads += 1; return .init(generation: 1, foreground: true, idle: true) }
        model.stop(); time.advance(120); model.tick()
        #expect(reads == 1 && model.context.generation == nil && model.work == nil)
        #expect(await service.calls().isEmpty)
    }
    @Test func failedScheduledScanBacksOffWithoutBlockingManualRetry() async {
        let time = MediaTestClock(), service = MediaTestService()
        let model = MediaMaintenanceModel(service: service, clock: time.clock)
        model.update(.init(generation: 1, foreground: true, idle: true))
        await service.failScan()
        time.advance(61); model.tick(); await model.waitForOperation()
        #expect(model.failure == .scan && model.lastSuccess == nil && model.due)
        // Brief idle toggles or minute ticks cannot bypass failure backoff.
        time.advance(61); model.tick()
        model.update(.init(generation: 1, foreground: true, idle: false))
        model.update(.init(generation: 1, foreground: true, idle: true))
        time.advance(61); model.tick()
        #expect(await service.calls() == ["inspect"])
        // Second failure doubles backoff from 5 min to 10 min.
        await service.failScan()
        time.advance(MediaMaintenanceModel.initialBackoff)
        model.tick(); await model.waitForOperation()
        #expect(await service.calls() == ["inspect", "inspect"])
        time.advance(MediaMaintenanceModel.initialBackoff + 60)
        model.tick()
        #expect(await service.calls() == ["inspect", "inspect"])
        // Manual Check Media remains available immediately and resets backoff.
        model.scan(); await model.waitForOperation()
        #expect(model.lastSuccess == time.now && !model.due)
        #expect(await service.calls() == ["inspect", "inspect", "inspect"])
    }
    @Test func clockRollbackClearsBackoffWhilePreservingIdleDelay() async {
        let time = MediaTestClock(), service = MediaTestService()
        let model = MediaMaintenanceModel(service: service, clock: time.clock)
        model.update(.init(generation: 1, foreground: true, idle: true))
        await service.failScan()
        time.advance(61); model.tick(); await model.waitForOperation()
        #expect(await service.calls() == ["inspect"])
        // A wall-clock correction after partial elapsed monotonic time never extends backoff.
        time.advance(MediaMaintenanceModel.initialBackoff - 60)
        time.setWallClock(by: -120) // Wall clock moves back while still after failure instant.
        time.advance(60)
        model.tick(); await model.waitForOperation()
        #expect(await service.calls() == ["inspect", "inspect"])
        // Become newly idle while in backoff, then roll the wall clock backward:
        // backoff clears, but the monotonic 60s idle wait is still enforced.
        await service.failScan()
        time.advance(MediaMaintenanceModel.week + 60 * 60); model.tick(); await model.waitForOperation()
        model.update(.init(generation: 1, foreground: true, idle: false))
        model.update(.init(generation: 1, foreground: true, idle: true))
        time.setWallClock(by: -30 * 60)
        model.tick()
        #expect(model.work == nil)
        #expect(await service.calls() == ["inspect", "inspect", "inspect"])
        time.advance(59); model.tick()
        #expect(model.work == nil)
        #expect(await service.calls() == ["inspect", "inspect", "inspect"])
        time.advance(2); model.tick(); await model.waitForOperation()
        #expect(await service.calls() == ["inspect", "inspect", "inspect", "inspect"])
    }

}

nonisolated final class MediaTestClock: Sendable {
    private nonisolated struct State: Sendable {
        var wall = Date(timeIntervalSince1970: 1_800_000_000)
        var uptime: TimeInterval = 1_000
    }
    private let value = Mutex(State())
    var now: Date { value.withLock { $0.wall } }
    var uptime: TimeInterval { value.withLock { $0.uptime } }
    func advance(_ seconds: TimeInterval) {
        value.withLock {
            $0.wall.addTimeInterval(seconds)
            if seconds > 0 { $0.uptime += seconds }
        }
    }
    func setWallClock(by seconds: TimeInterval) {
        value.withLock { $0.wall.addTimeInterval(seconds) }
    }
    var clock: AppClock { AppClock({ self.now }, monotonic: { self.uptime }) }
}
actor MediaTestService: MediaMaintenanceService {
    private var log: [String] = []
    private var heldCall: String?
    private var heldOperation: MaintenanceOperation?
    private var mutationFailure: String?
    private var entered = false
    private var entryWaiter: CheckedContinuation<Void, Never>?
    private var releaseWaiter: CheckedContinuation<Void, Never>?
    private var trashCount: UInt64 = 0
    private var scanFailure = false
    private var partial = false
    init(held: Bool = false) { heldCall = held ? "inspect" : nil }
    func calls() -> [String] { log }
    func hold(_ call: String) { heldCall = call; entered = false; heldOperation = nil }
    func failMutation(_ call: String) {
        mutationFailure = call
        if call == "restore" { trashCount = 2 }
    }
    func waitForCancellation() async throws {
        let limit = ContinuousClock.now.advanced(by: .seconds(4))
        while ContinuousClock.now < limit {
            do { try heldOperation?.check() } catch BridgeError.cancelled { return }
            await Task.yield()
        }
        throw BridgeError.internal("Synthetic media cancellation was not delivered")
    }
    func failScan() { scanFailure = true }
    func partiallyFailTrash() { partial = true }
    func waitUntilEntered() async {
        if entered { return }
        await withCheckedContinuation { entryWaiter = $0 }
    }
    func release() { heldCall = nil; releaseWaiter?.resume(); releaseWaiter = nil }
    func inspect(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaCheckReport {
        log.append("inspect")
        await gate("inspect", operation: operation)
        if scanFailure { scanFailure = false; throw BridgeError.busy(runningOperation: "synthetic sync") }
        // Deliberately ignores cancellation: the model must reject late success.
        return .init(generation: generation, missing: ["missing.m4a"], unused: ["unused.jpg"],
                     held: [.init(name: "pending.jpg", reason: .pending)])
    }
    private func gate(_ call: String, operation: MaintenanceOperation) async {
        if heldCall == call {
            entered = true; heldOperation = operation
            await withCheckedContinuation { continuation in
                releaseWaiter = continuation; entryWaiter?.resume(); entryWaiter = nil
            }
        }
    }
    func trash(report: MediaCheckReport, operation: MaintenanceOperation) async throws -> MediaTrashResult {
        log.append("trash"); await gate("trash", operation: operation); trashCount = 1
        if mutationFailure == "trash" { throw BridgeError.unavailable(reason: "synthetic partial move") }
        return .init(names: report.unused, backup: "synthetic.colpkg", cancelled: partial,
                     failure: partial ? .unavailable(reason: "synthetic disk failure") : nil,
                     summary: .init(entries: 1, bytes: 8))
    }
    func trashStatus(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaTrashSummary {
        log.append("status"); return .init(entries: trashCount, bytes: trashCount * 8)
    }
    func restore(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaTrashSummary {
        log.append("restore"); await gate("restore", operation: operation)
        if mutationFailure == "restore" {
            trashCount = 1; throw BridgeError.unavailable(reason: "synthetic partial restore")
        }
        trashCount = 0; return .init(entries: 0, bytes: 0)
    }
}
