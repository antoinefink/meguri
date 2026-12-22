import CoreBridge
import Foundation
import Observation

/// One native attempt, shared with the coordinator that adopts its collection.
/// Only allowlisted phases and local timing enter the diagnostic timeline.
@MainActor @Observable final class MeguriFullSyncProgress {
    typealias Phase = FieldDiagnosticObservation.FullSyncPhase
    private(set) var phase: Phase?
    private(set) var detailKey: String?
    private(set) var count: UInt64?
    private(set) var value: MeguriProgressValue = .indeterminate
    private(set) var active = false
    private let id = UUID()
    private let record: FieldDiagnosticRecorder
    private let now: () -> Duration
    private var started: Duration?
    private var changed: Duration?
    private var transitions = 0
    private var command: UUID?
    private var media = false
    private var hasMediaSnapshot = false
    private var outcome: FieldDiagnosticObservation.Outcome = .incomplete
    private var acceptanceUnknown = false
    /// The attempt is over, also when it never reached a phase.
    private(set) var ended = false
    /// Every phase this attempt reached: one phase name can belong to two steps.
    private(set) var seen: Set<Phase> = []
    @ObservationIgnored weak var coordinator: SyncCoordinator?
    static let transitionLimit = 48

    init(record: @escaping FieldDiagnosticRecorder, now: (() -> Duration)? = nil) {
        self.record = record
        let origin = ContinuousClock.now
        self.now = now ?? { origin.duration(to: .now) }
    }

    func beginCommand(media: Bool = false) -> UUID {
        let token = UUID()
        command = token; self.media = media; hasMediaSnapshot = false
        update(media ? .preparingMedia : .preparing)
        return token
    }
    func endCommand() {
        command = nil
        // The drained job's last phase/count no longer describes current work.
        phase = nil; detailKey = nil; count = nil; value = .indeterminate
    }
    /// A coordinator phase ends ownership of the previous job's callbacks.
    func show(_ next: Phase) {
        endCommand()
        update(next)
    }
    private func update(_ next: Phase) {
        guard !ended else { return }
        if started == nil {
            started = now(); changed = started; active = true
            emit(.started)
        }
        if phase != next {
            if transitions < Self.transitionLimit { emit(next); transitions += 1 }
            changed = now()
        }
        if !seen.contains(next) { seen.insert(next) }
        phase = next; detailKey = nil; count = nil; value = .indeterminate
    }
    func accepts(_ token: UUID) -> Bool { command == token && !ended }
    func observe(_ progress: CoreProgress, token: UUID) {
        guard command == token, !ended else { return }
        if media, hasMediaSnapshot { return }
        let next: Phase
        switch progress.phase {
        case .committing: next = .committing
        case .planning: next = media ? .preparingMedia : .preparing
        case .named(let name):
            switch name {
            case "backup": next = .backup
            case "server_copy": next = .serverCopy
            case "downloading": next = media ? .downloadingMedia : .downloading
            case "uploading": next = media ? .uploadingMedia : .uploading
            case "checking": next = media ? .checkingMedia : .checking
            case "preparing": next = media ? .preparingMedia : .preparing
            case "replacing": next = .replacing
            case "committing": next = .committing
            default: next = media ? .preparingMedia : .preparing
            }
        }
        update(next)
        // O11 defines bytes only in these phases. Other completed values are
        // implementation work units, never an overall completion percentage.
        if [.serverCopy, .downloading, .uploading].contains(next) {
            count = progress.completed
            if let total = progress.total, total > 0, progress.completed <= total {
                value = .fraction(Double(progress.completed) / Double(total))
            }
            detailKey = "sync.meguri.full.bytes"
        }
    }
    func observe(_ progress: MeguriBootstrapMediaProgress, token: UUID) {
        guard command == token, !ended else { return }
        hasMediaSnapshot = true
        switch progress.phase {
        case .checking: update(.checkingMedia)
        case .listing, .resyncing: update(.comparingMedia)
        case .downloading: update(.downloadingMedia)
        case .uploading: update(.uploadingMedia)
        case .confirming: update(.confirmingMedia)
        }
        switch progress.phase {
        case .checking, .listing, .resyncing:
            // Core's cumulative local + server checks can count a file twice.
            detailKey = "sync.meguri.full.checks"; count = progress.checked
        case .downloading:
            detailKey = "sync.meguri.full.downloaded"; count = progress.downloadedFiles
        case .uploading:
            detailKey = "sync.meguri.full.uploaded"; count = progress.uploadedFiles
        case .confirming: break
        }
        if progress.phase == .downloading || progress.phase == .uploading || progress.phase == .confirming {
            let done = progress.downloadedFiles.addingReportingOverflow(progress.uploadedFiles)
            value = MeguriSyncStatusPresentation.progress(busy: true, stopped: false, stage: .media,
                completed: nil, total: nil, mediaDone: done.overflow ? nil : done.partialValue,
                mediaAwaiting: progress.awaiting) ?? .indeterminate
        }
    }
    func note(_ result: MeguriBootstrapOutcome) {
        guard !ended else { return }
        switch result {
        case .ready: outcome = .succeeded; acceptanceUnknown = false
        case .refused(let failure, _):
            switch failure {
            case .cancelled: outcome = .cancelled
            case .transfer(let failure) where failure.issue == .cancelled || failure.issue == .interrupted:
                outcome = .cancelled
            default: outcome = .refused
            }
        case .operation(let operation):
            let receipt = operation.receipt
            if receipt.acceptance == .possiblyAccepted || receipt.boundary == .remoteCompletionUnknown {
                acceptanceUnknown = true
            }
            switch receipt.media.stage {
            case .cancelled, .interrupted: outcome = .cancelled
            case .failed: outcome = .failed
            default: break
            }
        default: break
        }
    }
    func note(stage: MeguriSetupStage?) {
        guard !ended else { return }
        if stage == .acceptanceUnknown { acceptanceUnknown = true }
    }
    func note(error: any Error) {
        endCommand()
        guard !ended else { return }
        switch error {
        case is CancellationError, BridgeError.cancelled: outcome = .cancelled
        default: outcome = .failed
        }
    }
    func finish(cancelled: Bool, stage: MeguriSetupStage? = nil) {
        guard !ended else { return }
        guard active else { ended = true; return }
        // After activation, the adopted owner has the current setup status;
        // even its nil stage supersedes the predecessor's stale stage.
        let stage = coordinator != nil ? coordinator?.meguriStage : stage
        let cancelled = cancelled || coordinator?.meguriCancelling == true
        if cancelled, outcome == .incomplete { outcome = .cancelled }
        if outcome == .incomplete {
            if stage == .failed { outcome = .failed }
            else if stage == .preview { outcome = .waiting }
            else if stage == .acceptanceUnknown { outcome = .unknown }
        }
        // Retained remote acceptance is authoritative even when the local job
        // refused or was cancelled, including after a new coordinator adopts it.
        if acceptanceUnknown || stage == .acceptanceUnknown { outcome = .unknown }
        emit(.terminal, outcome: outcome)
        ended = true; active = false; endCommand()
    }
    private func emit(_ next: Phase, outcome: FieldDiagnosticObservation.Outcome = .observed) {
        let instant = now()
        record(.init(component: .sync, operation: .transfer, stage: .statusObserved, outcome: outcome,
            durationMilliseconds: Self.milliseconds(instant - (started ?? instant)),
            fullSyncID: id, fullSyncPhase: next,
            fullSyncPreviousPhaseMilliseconds: changed.map { Self.milliseconds(instant - $0) }))
    }
    private static func milliseconds(_ duration: Duration) -> UInt64 {
        let parts = duration.components
        let seconds = UInt64(clamping: parts.seconds).multipliedReportingOverflow(by: 1_000)
        return saturatedAdd(seconds.overflow ? .max : seconds.partialValue,
            UInt64(clamping: parts.attoseconds / 1_000_000_000_000_000))
    }
}

extension FieldDiagnosticObservation.FullSyncPhase {
    public var titleKey: String {
        switch self {
        case .started, .terminal, .preparing: "sync.meguri.full.preparing"
        case .backup: "sync.meguri.full.backup"
        case .serverCopy: "sync.meguri.full.serverCopy"
        case .downloading: "sync.meguri.full.downloading"
        case .uploading: "sync.meguri.full.uploading"
        case .checking: "sync.meguri.full.checking"
        case .replacing: "sync.meguri.full.replacing"
        case .committing: "sync.meguri.full.committing"
        case .preparingMedia: "sync.meguri.full.preparingMedia"
        case .checkingMedia: "sync.meguri.full.checkingMedia"
        case .comparingMedia: "sync.meguri.full.comparingMedia"
        case .downloadingMedia: "sync.meguri.full.downloadingMedia"
        case .uploadingMedia: "sync.meguri.full.uploadingMedia"
        case .confirmingMedia: "sync.meguri.full.confirmingMedia"
        case .finalizingCollection: "sync.meguri.full.finalizingCollection"
        case .finalizing: "sync.meguri.full.finalizing"
        }
    }
}
