import Foundation
import Instrumentation
internal import MeguriCoreBindings

public enum MediaHoldReason: String, Sendable, CaseIterable {
    case unsupported, ambiguous, pending, changed, gone, referenced, `static`, latex, dynamic, attachment
    init(_ raw: MeguriCoreBindings.MediaHoldReason) {
        switch raw {
        case .unsupported: self = .unsupported
        case .ambiguous: self = .ambiguous
        case .pending: self = .pending
        case .changed: self = .changed
        case .gone: self = .gone
        case .referenced: self = .referenced
        case .static: self = .static
        case .latex: self = .latex
        case .dynamic: self = .dynamic
        case .attachment: self = .attachment
        }
    }
}
public struct MediaHeldFile: Sendable, Equatable {
    public let name: String
    public let reason: MediaHoldReason
    public init(name: String, reason: MediaHoldReason) { self.name = name; self.reason = reason }
    init(_ raw: MeguriCoreBindings.MediaHeldFile) { name = raw.name; reason = MediaHoldReason(raw.reason) }
}
public struct MediaCheckReport: Sendable {
    public let id = UUID()
    public let generation: UInt64
    public let snapshotSequence: UInt64
    public let missing: [String]
    public let unused: [String]
    public let held: [MediaHeldFile]
    public let uncertainTemplates: Bool
    let evidence: MeguriCoreBindings.MediaReportEvidence?
    /// Value-only reports support synthetic native fixtures. They carry no move authority.
    public init(generation: UInt64, snapshotSequence: UInt64 = 0, missing: [String], unused: [String],
                held: [MediaHeldFile] = [], uncertainTemplates: Bool = false) {
        self.generation = generation; self.snapshotSequence = snapshotSequence; self.missing = missing
        self.unused = unused; self.held = held; self.uncertainTemplates = uncertainTemplates; evidence = nil
    }
    init(_ raw: MeguriCoreBindings.MediaCheckReport) {
        generation = raw.generation; snapshotSequence = raw.snapshotSeq; missing = raw.missing; unused = raw.unused
        held = raw.held.map(MediaHeldFile.init); uncertainTemplates = raw.uncertainTemplates; evidence = raw.evidence
    }
}
public struct MediaTrashSummary: Sendable, Equatable {
    public let entries: UInt64
    public let bytes: UInt64
    public init(entries: UInt64, bytes: UInt64) { self.entries = entries; self.bytes = bytes }
    init(_ raw: MeguriCoreBindings.MediaTrashSummary) { entries = raw.entries; bytes = raw.bytes }
}
public struct MediaTrashResult: Sendable {
    public let names: [String]
    public let skipped: [MediaHeldFile]
    public let backup: String?
    public let cancelled: Bool
    public let failure: BridgeError?
    public let summary: MediaTrashSummary?
    public let statusFailure: BridgeError?
    public init(names: [String], skipped: [MediaHeldFile] = [], backup: String? = nil, cancelled: Bool = false, failure: BridgeError? = nil, summary: MediaTrashSummary? = nil, statusFailure: BridgeError? = nil) {
        self.summary = summary; self.statusFailure = statusFailure
        self.names = names; self.skipped = skipped; self.backup = backup; self.cancelled = cancelled; self.failure = failure
    }
}
public protocol MediaMaintenanceService: Sendable {
    func inspect(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaCheckReport
    func trash(report: MediaCheckReport, operation: MaintenanceOperation) async throws -> MediaTrashResult
    func trashStatus(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaTrashSummary
    func restore(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaTrashSummary
}
public struct CoreMediaMaintenanceService: MediaMaintenanceService {
    public init() {}
    private func run(_ call: Instrumentation.BridgeCall, operation: MaintenanceOperation,
                     start: @escaping @Sendable () throws -> MeguriCoreBindings.MediaMaintenanceJob) async throws -> MeguriCoreBindings.MediaMaintenanceValue {
        try await CoreEventStream.shared.start()
        try operation.check()
        return try await withTaskCancellationHandler {
            let started = try await MaintenanceLane.shared.call(call, start)
            // Preserve a partial trash outcome even if tracking or cancellation fails.
            let job = await Jobs.trackMutationDraining(started.job)
            await operation.attach(job)
            let terminal = await job.outcome()
            if let value = try await MaintenanceLane.shared.call(.mediaMaintenanceResultOutcome, { try started.result.outcome() }) { return value }
            if case .failed(let error) = terminal { throw error }
            if case .cancelled = terminal { throw BridgeError.cancelled }
            throw BridgeError.internal("Media result pending after terminal delivery")
        } onCancel: { Task { await operation.cancel() } }
    }
    public func inspect(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaCheckReport {
        let value = try await run(.startCheckMedia, operation: operation) { try MeguriCoreBindings.startCheckMedia(expectedGeneration: generation) }
        guard case .inspected(let report) = value else { throw BridgeError.internal("Unexpected media result") }
        return MediaCheckReport(report)
    }
    public func trash(report: MediaCheckReport, operation: MaintenanceOperation) async throws -> MediaTrashResult {
        guard let evidence = report.evidence else { throw BridgeError.invalidArgument("Check media again before moving files") }
        let value = try await run(.startTrashUnusedMedia, operation: operation) {
            try MeguriCoreBindings.startTrashUnusedMedia(expectedGeneration: report.generation, evidence: evidence)
        }
        guard case .trashed(let names, let skipped, let backup, let cancelled, let failure, let summary, let statusFailure) = value else { throw BridgeError.internal("Unexpected media result") }
        return MediaTrashResult(names: names, skipped: skipped.map(MediaHeldFile.init), backup: backup, cancelled: cancelled, failure: failure.map(BridgeError.init), summary: summary.map(MediaTrashSummary.init), statusFailure: statusFailure.map(BridgeError.init))
    }
    public func trashStatus(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaTrashSummary {
        let value = try await run(.startMediaTrashStatus, operation: operation) { try MeguriCoreBindings.startMediaTrashStatus(expectedGeneration: generation) }
        guard case .trashStatus(let summary) = value else { throw BridgeError.internal("Unexpected media result") }
        return MediaTrashSummary(summary)
    }
    public func restore(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaTrashSummary {
        let value = try await run(.startRestoreMediaTrash, operation: operation) { try MeguriCoreBindings.startRestoreMediaTrash(expectedGeneration: generation) }
        guard case .restored(let summary) = value else { throw BridgeError.internal("Unexpected media result") }
        return MediaTrashSummary(summary)
    }
}
