import Foundation
import MeguriCoreBindings
import Testing

@testable import AppModel
@testable import CoreBridge

@MainActor @Suite struct MeguriFullSyncProgressTests {
    private func core(_ phase: CoreProgressPhase, done: UInt64 = 0, total: UInt64? = nil) -> CoreProgress {
        var update = MeguriCoreBindings.ProgressUpdate(sequence: 1, jobId: 37, routineSync: [], syncFilesLeft: nil,
            phase: .planning, etaMillis: nil, completed: done, total: total, collectionMediaPrepared: nil)
        switch phase {
        case .planning: update.phase = .planning
        case .committing: update.phase = .committing
        case .named(let name): update.phase = .named(name: name)
        }
        return CoreProgress(update)
    }
    static func coreProgressForSequence() -> CoreProgress {
        Self().core(.named("downloading"), done: 50, total: 100)
    }
    private func media(_ phase: MeguriCoreBindings.TransferMediaPhase, checked: UInt64 = 0,
                       downloaded: UInt64 = 0, uploaded: UInt64 = 0, awaiting: UInt64 = 0) -> MeguriBootstrapMediaProgress {
        .init(.init(phase: phase, checked: checked, uploadedFiles: uploaded, downloadedFiles: downloaded,
                    bytesUploaded: 0, bytesDownloaded: 0, awaiting: awaiting))
    }

    @Test func collectionPhasesUseOnlyKnownByteTotalsAndClearPreviousCounts() {
        let progress = MeguriFullSyncProgress(record: { _ in })
        let token = progress.beginCommand()
        let phases: [(String, FieldDiagnosticObservation.FullSyncPhase)] = [
            ("backup", .backup), ("server_copy", .serverCopy), ("downloading", .downloading),
            ("checking", .checking), ("preparing", .preparing), ("uploading", .uploading),
            ("replacing", .replacing), ("committing", .committing)
        ]
        for (name, expected) in phases {
            progress.observe(core(.named(name), done: 50, total: 100), token: token)
            #expect(progress.phase == expected)
            if ["server_copy", "downloading", "uploading"].contains(name) {
                #expect(progress.value == .fraction(0.5) && progress.count == 50)
            } else {
                #expect(progress.value == .indeterminate && progress.count == nil)
            }
        }
        progress.observe(core(.committing), token: token)
        #expect(progress.phase == .committing)
        let totals: [UInt64?] = [nil, 0, 20]
        for total in totals {
            progress.observe(core(.named("downloading"), done: 50, total: total), token: token)
            #expect(progress.value == .indeterminate && progress.count == 50)
        }
        progress.observe(core(.named("unrecognized customer content")), token: token)
        #expect(progress.phase == .preparing && progress.count == nil)
    }

    @Test func mediaUsesCumulativeChecksAndActualDirectionWithoutInventingTotal() {
        let progress = MeguriFullSyncProgress(record: { _ in })
        let token = progress.beginCommand(media: true)
        progress.observe(media(.checking, checked: 1_234, downloaded: 5, uploaded: 2, awaiting: 10), token: token)
        #expect(progress.phase == .checkingMedia && progress.count == 1_234)
        #expect(progress.detailKey == "sync.meguri.full.checks" && progress.value == .indeterminate)
        progress.observe(media(.listing, checked: 2_468), token: token)
        #expect(progress.phase == .comparingMedia && progress.count == 2_468 && progress.value == .indeterminate)
        progress.observe(media(.resyncing, checked: 2_469), token: token)
        #expect(progress.phase == .comparingMedia && progress.count == 2_469)
        progress.observe(media(.downloading, downloaded: 7, awaiting: 0), token: token)
        #expect(progress.phase == .downloadingMedia && progress.count == 7)
        #expect(progress.value == .fraction(1))
        progress.observe(media(.uploading, downloaded: 7, uploaded: 3, awaiting: 90), token: token)
        #expect(progress.phase == .uploadingMedia && progress.count == 3)
        #expect(progress.detailKey == "sync.meguri.full.uploaded" && progress.value == .fraction(0.1))
        // A generic byte callback must not overwrite the typed media phase.
        progress.observe(core(.named("checking"), done: 99, total: 100), token: token)
        #expect(progress.phase == .uploadingMedia && progress.count == 3)
        progress.observe(media(.confirming), token: token)
        #expect(progress.phase == .confirmingMedia && progress.count == nil)
        #expect(progress.detailKey == nil && progress.value == .indeterminate)
    }

    @Test func mediaFractionUsesBothDirectionsAndClearsWhenCheckingAgain() {
        let progress = MeguriFullSyncProgress(record: { _ in })
        let token = progress.beginCommand(media: true)
        progress.observe(media(.downloading), token: token)
        #expect(progress.value == .indeterminate)
        progress.observe(media(.downloading, downloaded: 2, uploaded: 3, awaiting: 5), token: token)
        #expect(progress.value == .fraction(0.5))
        progress.observe(media(.uploading, downloaded: 3, uploaded: 3, awaiting: 4), token: token)
        #expect(progress.value == .fraction(0.6))
        progress.observe(media(.confirming, downloaded: 3, uploaded: 7), token: token)
        #expect(progress.value == .fraction(1))
        progress.observe(media(.checking, checked: 99, downloaded: 3, uploaded: 7), token: token)
        #expect(progress.value == .indeterminate && progress.count == 99)
        progress.observe(media(.uploading, downloaded: .max, uploaded: 1, awaiting: 1), token: token)
        #expect(progress.value == .indeterminate)
    }

    @Test func throwingCommandAndHandoffRejectQueuedProgressBeforeAttemptEnds() {
        let progress = MeguriFullSyncProgress(record: { _ in })
        let token = progress.beginCommand()
        progress.observe(core(.named("uploading"), done: 50, total: 100), token: token)
        progress.note(error: CancellationError())
        #expect(!progress.accepts(token) && progress.active)
        progress.show(.finalizingCollection)
        progress.observe(core(.named("downloading"), done: 90, total: 100), token: token)
        #expect(progress.phase == .finalizingCollection && progress.count == nil)
        let next = progress.beginCommand()
        progress.show(.finalizing)
        #expect(!progress.accepts(next))
        progress.observe(core(.named("checking")), token: next)
        #expect(progress.phase == .finalizing)
    }

    @Test func authoritativeUnknownAcceptanceOutranksRefusalAndCancellationAcrossAdoption() {
        let failures: [MeguriBootstrapFailure] = [.cancelled, .storage]
        for failure in failures {
            var events: [FieldDiagnosticObservation] = []
            let original = MeguriFullSyncProgress(record: { events.append($0) })
            _ = original.beginCommand()
            original.note(.refused(failure, accounting: nil))
            let adopted = original
            adopted.note(stage: .acceptanceUnknown)
            adopted.note(error: CancellationError())
            original.finish(cancelled: true, stage: .failed)
            #expect(events.last?.outcome == .unknown)
        }
        for boundary: ManualTransferBoundary? in [nil, .remoteCompletionUnknown] {
            var events: [FieldDiagnosticObservation] = []
            let progress = MeguriFullSyncProgress(record: { events.append($0) })
            _ = progress.beginCommand()
            let receipt = MeguriBootstrapReceipt(direction: .export, phase: .needsDecision,
                acceptance: boundary == nil ? .possiblyAccepted : .notSent, boundary: boundary)
            progress.note(.operation(.init(detached: receipt)))
            progress.note(.refused(.cancelled, accounting: nil))
            progress.finish(cancelled: true, stage: .failed)
            #expect(events.last?.outcome == .unknown)
        }
        var events: [FieldDiagnosticObservation] = []
        let progress = MeguriFullSyncProgress(record: { events.append($0) })
        _ = progress.beginCommand()
        progress.note(.refused(.storage, accounting: nil))
        progress.finish(cancelled: false, stage: .acceptanceUnknown)
        #expect(events.last?.outcome == .unknown)
    }

    @Test func reloadObservationsPreserveTerminalFailureRefusalAndCancellation() {
        let failures: [FieldDiagnosticObservation.Outcome] = [.failed, .refused, .cancelled]
        for expected in failures {
            var events: [FieldDiagnosticObservation] = []
            let progress = MeguriFullSyncProgress(record: { events.append($0) })
            _ = progress.beginCommand()
            switch expected {
            case .failed: progress.note(error: NSError(domain: "synthetic", code: 1))
            case .refused: progress.note(.refused(.storage, accounting: nil))
            default: progress.note(.refused(.cancelled, accounting: nil))
            }
            progress.note(.preview(.init(detached: .init(direction: .import, phase: .preview, acceptance: .notSent))))
            progress.note(.operation(.init(detached: .init(direction: .import, phase: .mediaIncomplete, acceptance: .exactOk))))
            progress.finish(cancelled: false, stage: .preview)
            #expect(events.last?.outcome == expected)
        }
    }

    @Test func finishUsesAdoptedCoordinatorStatusIncludingItsClearedStage() {
        let cases: [(MeguriBootstrapOutcome?, FieldDiagnosticObservation.Outcome)] = [
            (nil, .incomplete),
            (.preview(.init(detached: .init(direction: .import, phase: .preview, acceptance: .notSent))), .waiting),
            (.refused(.storage, accounting: nil), .failed),
            (.operation(.init(detached: .init(direction: .export, phase: .needsDecision, acceptance: .possiblyAccepted))), .unknown)
        ]
        for (result, expected) in cases {
            var events: [FieldDiagnosticObservation] = []
            let progress = MeguriFullSyncProgress(record: { events.append($0) })
            _ = progress.beginCommand()
            let adopted = SyncCoordinator(bootstrap: {}, makeBackend: { SyncOwnerFake() }, defaults: nil)
            if let result {
                adopted.retainMeguriCollectionResult(.init(outcome: result, jobID: nil, mediaProgress: nil,
                                                          progressFailure: nil, retryOperation: nil))
            }
            progress.coordinator = adopted
            progress.finish(cancelled: false, stage: .preview)
            #expect(events.last?.outcome == expected)
        }
    }

    @Test func adoptedAttemptAcceptsNewCommandAndRejectsLateCallbacksAfterDrainOrFinish() {
        var events: [FieldDiagnosticObservation] = []
        let original = MeguriFullSyncProgress(record: { events.append($0) })
        let oldToken = original.beginCommand()
        original.observe(core(.named("downloading"), done: 10, total: 100), token: oldToken)
        original.endCommand()
        #expect(original.phase == nil && original.count == nil)
        original.observe(core(.named("checking")), token: oldToken)
        #expect(original.phase == nil)
        let adopted = original
        adopted.show(.finalizing)
        let mediaToken = adopted.beginCommand(media: true)
        adopted.observe(media(.listing, checked: 24), token: mediaToken)
        original.observe(core(.named("replacing")), token: oldToken)
        #expect(adopted.phase == .comparingMedia && adopted.count == 24)
        adopted.note(error: CancellationError())
        original.finish(cancelled: true)
        adopted.observe(media(.downloading, downloaded: 99), token: mediaToken)
        original.finish(cancelled: false)
        #expect(!adopted.active && adopted.phase == nil && adopted.count == nil)
        #expect(events.filter { $0.fullSyncPhase == .terminal }.count == 1)
        #expect(events.last?.outcome == .cancelled)
        #expect(Set(events.compactMap(\.fullSyncID)).count == 1)
    }

    @Test func stageTimingsAreMonotonicBoundedAndIndependentOfFileCount() throws {
        var elapsed = Duration.zero
        var events: [FieldDiagnosticObservation] = []
        let progress = MeguriFullSyncProgress(record: { events.append($0) }, now: { elapsed })
        let token = progress.beginCommand(media: true)
        elapsed = .milliseconds(20)
        progress.observe(media(.checking, checked: 1), token: token)
        elapsed = .milliseconds(125)
        for checked in 2...500 { progress.observe(media(.checking, checked: UInt64(checked)), token: token) }
        #expect(events.count == 3) // started, preparing media, checking media
        progress.observe(media(.listing, checked: 1_000), token: token)
        #expect(events.last?.durationMilliseconds == 125)
        #expect(events.last?.fullSyncPreviousPhaseMilliseconds == 105)
        for index in 0..<200 { progress.show(index.isMultiple(of: 2) ? .checkingMedia : .comparingMedia) }
        elapsed = .milliseconds(200)
        progress.note(error: NSError(domain: "private path and account", code: 1))
        progress.finish(cancelled: true)
        #expect(events.count <= MeguriFullSyncProgress.transitionLimit + 2)
        #expect(events.last?.fullSyncPhase == .terminal && events.last?.outcome == .failed)
        let json = String(decoding: try JSONEncoder().encode(events), as: UTF8.self)
        #expect(!json.contains("private path") && !json.contains("account"))
        #expect(events.allSatisfy { $0.count == nil && $0.roundID == nil })
    }

    @Test func unusedScopeEmitsNothingAndCompletionRequiresReady() {
        var events: [FieldDiagnosticObservation] = []
        let unused = MeguriFullSyncProgress(record: { events.append($0) })
        unused.finish(cancelled: false)
        #expect(events.isEmpty)
        let incomplete = MeguriFullSyncProgress(record: { events.append($0) })
        _ = incomplete.beginCommand()
        incomplete.show(.committing)
        incomplete.finish(cancelled: false)
        #expect(events.last?.outcome == .incomplete)
        let outcomes: [(MeguriBootstrapOutcome, FieldDiagnosticObservation.Outcome)] = [
            (.ready(.init(.init(files: [], remotePending: 0, transferred: 0))), .succeeded),
            (.refused(.cancelled, accounting: nil), .cancelled),
            (.refused(.storage, accounting: nil), .refused)
        ]
        for (result, expected) in outcomes {
            let attempt = MeguriFullSyncProgress(record: { events.append($0) })
            _ = attempt.beginCommand()
            attempt.note(result)
            attempt.finish(cancelled: true)
            #expect(events.last?.outcome == expected)
        }
    }

    @Test func downloadStatusKeepsKnownFilesLeftBesideItsPhase() {
        var facts = MeguriKindFacts(connection: .setupRequired, stage: .media,
            mediaFilesLeft: 42, fullSyncPhase: .downloadingMedia,
            fullSyncDetailKey: "sync.meguri.full.downloaded", fullSyncCount: 123)
        let status = SyncKinds.meguri(facts)
        #expect(status.titleKey == "sync.meguri.full.downloadingMedia")
        #expect(status.detailKey == "sync.meguri.round.filesLeft" && status.detailCount == 42)
        #expect(status.action == nil)
        facts.mediaFilesLeft = nil
        #expect(SyncKinds.meguri(facts).detailCount == 123)
        facts.mediaFilesLeft = 42; facts.fullSyncPhase = .uploadingMedia
        #expect(SyncKinds.meguri(facts).detailCount == 123)
        facts.fullSyncPhase = .finalizingCollection
        #expect(SyncKinds.meguri(facts).titleKey == "sync.meguri.full.finalizingCollection")
        facts.fullSyncPhase = .confirmingMedia
        #expect(SyncKinds.meguri(facts).titleKey == "sync.meguri.full.confirmingMedia")
        facts.fullSyncPhase = .finalizing
        #expect(SyncKinds.meguri(facts).titleKey == "sync.meguri.full.finalizing")
    }

    @Test func statusUsesSharedPhaseCountsAndPreservesAttentionAndCancellationPrecedence() {
        let facts = MeguriKindFacts(connection: .setupRequired, stage: .media,
            mediaFilesLeft: 9_999, fullSyncPhase: .checkingMedia,
            fullSyncDetailKey: "sync.meguri.full.checks", fullSyncCount: 123)
        let status = SyncKinds.meguri(facts)
        #expect(status.titleKey == "sync.meguri.full.checkingMedia")
        #expect(status.detailKey == "sync.meguri.full.checks" && status.detailCount == 123)
        #expect(status.action == nil && !status.needsYou)
        #expect(SyncPanel.progress(status, setupValue: .indeterminate, moving: false) == .indeterminate)
        var blocked = facts; blocked.providerBlocked = true
        #expect(SyncKinds.meguri(blocked).needsYou)
        var stopped = facts; stopped.stage = .mediaStopped
        #expect(SyncKinds.meguri(stopped).titleKey != status.titleKey)
        var preparation = facts; preparation.stage = .preparing
        #expect(SyncKinds.meguri(preparation).action == .meguriCancel)
    }
}
