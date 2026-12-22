import CoreBridge
import Foundation
import Observation

/// One owner above Settings/navigation. The timer only invokes read-only inspection.
@Observable @MainActor
public final class MediaMaintenanceModel {
    public struct Context: Equatable {
        public var generation: UInt64?
        public var foreground: Bool
        public var idle: Bool
        public init(generation: UInt64?, foreground: Bool, idle: Bool) {
            self.generation = generation; self.foreground = foreground; self.idle = idle
        }
        var eligible: Bool { generation != nil && foreground && idle }
    }
    public enum Work: Equatable { case scan, trash, restore, status }
    public enum Failure: Equatable { case scan, trash, restore, status, stale }
    public private(set) var report: MediaCheckReport?
    public private(set) var reportDate: Date?
    public private(set) var lastSuccess: Date?
    public private(set) var trashSummary: MediaTrashSummary?
    public private(set) var trashResult: MediaTrashResult?
    public private(set) var restored = false
    public private(set) var work: Work?
    public private(set) var failure: Failure?
    public private(set) var context = Context(generation: nil, foreground: false, idle: false)
    public var canScan: Bool { context.eligible && work == nil }
    public var canTrash: Bool { canScan && report?.generation == context.generation && report?.unused.isEmpty == false }
    public var canRestore: Bool { canScan && (trashSummary?.entries ?? 0) > 0 }
    public var due: Bool {
        guard let lastSuccess else { return true }
        let elapsed = clock.now().timeIntervalSince(lastSuccess)
        return elapsed >= Self.week || elapsed < 0
    }
    static let week: TimeInterval = 7 * 24 * 60 * 60
    static let initialBackoff: TimeInterval = 5 * 60
    static let maxBackoff: TimeInterval = 60 * 60
    @ObservationIgnored private let service: any MediaMaintenanceService
    @ObservationIgnored private let clock: AppClock
    @ObservationIgnored private let defaults: UserDefaults?
    @ObservationIgnored private let key = "mediaCheck.lastSuccess"
    @ObservationIgnored private let identity: @MainActor () -> String?
    @ObservationIgnored private var boundIdentity: String?
    @ObservationIgnored private var epoch: UInt64 = 0
    @ObservationIgnored private var idleEligibleAt: TimeInterval = .infinity
    @ObservationIgnored private var scheduledFailures = 0
    @ObservationIgnored private var backoffUntil: TimeInterval = -.infinity
    @ObservationIgnored private var lastWallNow: Date?
    @ObservationIgnored private var operation: MaintenanceOperation?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var readContext: (@MainActor () -> Context)?
    /// Called after an operation that may have moved or registered files: no media event
    /// reports a restore from the trash or a file a scan finds.
    @ObservationIgnored var filesMayHaveChanged: (() -> Void)?

    public init(service: any MediaMaintenanceService = CoreMediaMaintenanceService(), clock: AppClock = .system,
                defaults: UserDefaults? = nil,
                identity: @escaping @MainActor () -> String? = { nil }) {
        self.service = service; self.clock = clock; self.defaults = defaults
        self.identity = identity
    }
    /// Device-local file facts only: paths and media names never enter defaults.
    static func collectionIdentity(at file: URL) -> String? {
        guard let value = CollectionFileIdentity.of(file) else { return nil }
        return "\(value.fileNumber):\(value.createdSeconds):\(value.createdNanoseconds)"
    }
    /// Call once from the collection owner, even if Settings has never appeared.
    func start(context: @escaping @MainActor () -> Context) {
        guard readContext == nil else { return }
        readContext = context
        observeContext()
        guard !clock.isFixed else { return }
        let timer = Timer(timeInterval: 60, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.tick() }
        }
        timer.tolerance = 30
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }
    /// Stop the timer only after the collection has closed.
    func stop() {
        timer?.invalidate(); timer = nil; readContext = nil
        update(.init(generation: nil, foreground: false, idle: false))
    }
    private func observeContext() {
        guard let readContext else { return }
        let next = withObservationTracking { readContext() } onChange: { [weak self] in
            Task { @MainActor in self?.observeContext() }
        }
        update(next)
    }
    public func update(_ next: Context) {
        guard next != context else { return }
        let changedCollection = next.generation != context.generation
        context = next; epoch &+= 1
        if changedCollection {
            scheduledFailures = 0; backoffUntil = -.infinity
        }
        observeWallClock(clock.now())
        idleEligibleAt = next.eligible ? clock.uptime() + 60 : .infinity
        cancel()
        if changedCollection {
            report = nil; reportDate = nil; trashSummary = nil; trashResult = nil; restored = false; failure = nil
            boundIdentity = next.generation == nil ? nil : identity()
            lastSuccess = nil
            if let boundIdentity, let stored = defaults?.dictionary(forKey: key), let seconds = stored[boundIdentity] as? Double {
                lastSuccess = Date(timeIntervalSince1970: seconds)
            }
        }
    }
    func tick() {
        if let readContext { update(readContext()) }
        observeWallClock(clock.now())
        let uptime = clock.uptime()
        guard canScan, due, uptime >= idleEligibleAt, uptime >= backoffUntil else { return }
        begin(.scan, scheduled: true)
    }
    private func observeWallClock(_ now: Date) {
        if let previous = lastWallNow, now < previous {
            scheduledFailures = 0; backoffUntil = -.infinity
        }
        lastWallNow = now
    }
    public func scan() { begin(.scan) }
    public func refreshTrash() { begin(.status) }
    /// The view retains the exact report being confirmed. A new scan invalidates it.
    public func moveToTrash(confirming report: MediaCheckReport) {
        refreshContext()
        guard canTrash, self.report?.id == report.id,
              self.report?.generation == report.generation else { failure = .stale; return }
        begin(.trash, confirmed: report)
    }
    public func restore() { begin(.restore) }
    public func cancel() {
        task?.cancel()
        if let operation { Task { await operation.cancel() } }
    }
    public func cancelAndDrain() async { cancel(); await task?.value }
    private func begin(_ requested: Work, confirmed: MediaCheckReport? = nil, scheduled: Bool = false) {
        refreshContext()
        guard canScan, let generation = context.generation else { return }
        if requested == .trash, !canTrash { return }
        if requested == .restore, !canRestore { return }
        let expected = epoch, operation = MaintenanceOperation(), fileIdentity = boundIdentity
        self.operation = operation; work = requested; failure = nil
        if requested == .scan { trashResult = nil; restored = false }
        if requested == .trash || requested == .restore {
            // An accepted mutation may have partial effects even when it throws.
            report = nil; reportDate = nil; trashSummary = nil; trashResult = nil; restored = false
        }
        task = Task {
            defer {
                self.task = nil; self.operation = nil; self.work = nil
                if requested != .status { filesMayHaveChanged?() }
            }
            do {
                switch requested {
                case .scan:
                    let value = try await service.inspect(generation: generation, operation: operation)
                    guard current(expected), value.generation == generation,
                          fileIdentity == nil || identity() == fileIdentity else { return }
                    scheduledFailures = 0; backoffUntil = -.infinity
                    report = value; reportDate = clock.now(); lastSuccess = reportDate
                    if let fileIdentity, identity() == fileIdentity {
                        var saved = defaults?.dictionary(forKey: key) ?? [:]
                        saved[fileIdentity] = clock.now().timeIntervalSince1970
                        defaults?.set(saved, forKey: key)
                    }
                case .trash:
                    guard let confirmed else { return }
                    let result = try await service.trash(report: confirmed, operation: operation)
                    refreshContext()
                    guard context.generation == generation else { return }
                    // A partial/cancelled move still owns its typed result. Its report
                    // is consumed; a fresh scan is required before another move.
                    trashResult = result; report = nil; reportDate = nil
                    if result.failure != nil { failure = .trash }
                    else if result.statusFailure != nil { failure = .status }
                    trashSummary = result.summary
                case .restore:
                    let summary = try await service.restore(generation: generation, operation: operation)
                    refreshContext()
                    guard context.generation == generation else { return }
                    trashSummary = summary; restored = true; report = nil; reportDate = nil; trashResult = nil
                case .status:
                    let summary = try await service.trashStatus(generation: generation, operation: operation)
                    guard current(expected) else { return }
                    trashSummary = summary
                }
            } catch {
                refreshContext()
                switch requested {
                case .scan, .status:
                    guard current(expected) else { return }
                    failure = requested == .scan ? .scan : .status
                    if requested == .scan, scheduled {
                        scheduledFailures += 1
                        let delay = min(Self.maxBackoff,
                            Self.initialBackoff * pow(2.0, Double(min(scheduledFailures - 1, 4))))
                        observeWallClock(clock.now())
                        backoffUntil = clock.uptime() + delay
                    }
                    if requested == .status { trashSummary = nil }
                case .trash, .restore:
                    // Cancellation/activity loss cannot erase an accepted mutation's
                    // genuine failure. Generation replacement still discards it.
                    guard context.generation == generation else { return }
                    failure = requested == .trash ? .trash : .restore
                    report = nil; reportDate = nil; trashSummary = nil; trashResult = nil; restored = false
                }
            }
        }
    }
    private func refreshContext() { if let readContext { update(readContext()) } }
    private func current(_ expected: UInt64) -> Bool {
        refreshContext()
        return expected == epoch && !Task.isCancelled && context.eligible
    }
    /// Joins the current operation in deterministic model tests.
    public func waitForOperation() async { await task?.value }
}
