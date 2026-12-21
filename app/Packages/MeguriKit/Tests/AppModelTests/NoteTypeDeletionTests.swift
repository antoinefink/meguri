@testable import AppModel
import CoreBridge
import Foundation
import Testing

@MainActor private final class RemovalSync: NoteTypesMeguriSync {
    var noteTypeSyncState: NoteTypeSyncState = .ready
    var bindingPresent: Bool? = true
    func deletionService() async -> NoteTypeSaveService? {
        guard noteTypeSyncState != .busy, noteTypeSyncState != .uploadPending,
              let bindingPresent else { return nil }
        if !bindingPresent { return .other }
        return noteTypeSyncState == .ready ? .meguriSync : nil
    }
    var reachable = true
    var result: NoteTypeSyncSaveResult = .saved(uploaded: true)
    var error: (any Error)?
    var requests: [(NotetypeRemoval, Bool)] = []
    var holdRemoval = false
    var heldRemoval: CheckedContinuation<Void, Never>?
    var reportProgress: (@MainActor (NoteTypeSyncStage, UInt64, UInt64?) -> Void)?
    func finishRemoval() {
        holdRemoval = false
        heldRemoval?.resume()
        heldRemoval = nil
    }
    func noteTypeSyncReachable() async -> Bool { reachable }
    func saveNotetypeStructure(_ draft: NotetypeStructureDraft, reachable: Bool,
                               progress: @escaping @MainActor (NoteTypeSyncStage, UInt64, UInt64?) -> Void) async throws -> NoteTypeSyncSaveResult {
        Issue.record("Delete must use MP7 Remove, never Save")
        return .notSaved
    }
    func removeNotetypeStructure(_ request: NotetypeRemoval, reachable: Bool,
                                 progress: @escaping @MainActor (NoteTypeSyncStage, UInt64, UInt64?) -> Void) async throws -> NoteTypeSyncSaveResult {
        requests.append((request, reachable))
        reportProgress = progress
        progress(.saving, 9, nil)
        if holdRemoval {
            progress(.uploading, 0, nil)
            await withCheckedContinuation { heldRemoval = $0 }
        }
        if let error { throw error }
        return result
    }
    func cancelNotetypeStructureSave() {}
}

/// W12, S12, D4–D8 through the actual model, including zero loss categories.
@MainActor @Suite struct NoteTypeDeletionTests {
    @Test(arguments: [false, true])
    func removalStatusOutlivesItsRowAndRequiresASecondConfirmation(_ replace: Bool) async throws {
        let (model, backend) = await open()
        backend.records[8] = NoteTypeDraftTests.record()
        let sync = RemovalSync()
        sync.holdRemoval = true
        model.meguriSync = sync
        model.service = { .meguriSync }
        model.setText(7, card: 0, part: .front, "Retire this draft")
        var deleted: [Int64] = []
        model.didDelete = {
            #expect(model.progress?.removing == true)
            #expect(!model.canSave(8))
            model.save(8)
            deleted.append($0)
        }
        model.delete(7)
        await model.settle()
        model.confirmDeletion()
        defer { sync.finishRemoval() }
        try await waitUntil { sync.heldRemoval != nil }
        let oldProgress = try #require(sync.reportProgress)

        // The list changes before replacement; MP7 still transfers media.
        backend.names.removeAll { $0.id == 7 }
        backend.records[7] = nil
        model.reloadList()
        try await waitUntil { model.selection == 8 && model.items.count == 2 && model.records[8] != nil }
        model.setText(8, card: 0, part: .front, "Keep this draft")
        #expect(model.isEdited(8) && !model.canSave(8))
        model.save(8)
        #expect(backend.saved.isEmpty && sync.requests.count == 1)
        #expect(model.toolbarProgress?.notetypeId == 7)
        #expect(model.toolbarProgress?.stage == .uploading)
        #expect(model.toolbarProgress?.removing == true)
        #expect(!model.canDelete(8))
        model.delete(8)
        #expect(model.deletionQuestion == nil && sync.requests.count == 1)

        if replace {
            backend.names[0] = .init(id: 8, name: "Successor")
            backend.removalGeneration = 42
            model.invalidate()
            #expect(model.items.isEmpty && model.selection == nil && model.draft(7) == nil)
            #expect(model.toolbarProgress?.stage == .uploading)
            #expect(model.deletionQuestion == nil && !model.canRequestDeletion)
            try await waitUntil { model.selection == 8 && model.items.first?.name == "Successor" && model.records[8] != nil }
            model.setText(8, card: 0, part: .front, "Successor draft")
            #expect(model.isEdited(8) && !model.canSave(8))
            model.save(8)
            #expect(backend.saved.isEmpty && sync.requests.count == 1)
            oldProgress(.uploading, 16, nil)
            #expect(model.toolbarProgress?.completed == 16)
            #expect(!model.canDelete(8))
            model.delete(8)
            #expect(model.deletionQuestion == nil && sync.requests.count == 1)
        }

        sync.finishRemoval()
        await model.settle()
        #expect(model.progress == nil && model.toolbarProgress == nil && !model.confirming)
        #expect(model.canDelete(8) && model.selection == 8 && model.draft(7) == nil)
        #expect(deleted == (replace ? [] : [7]), "Old completion cannot mutate successor data")
        #expect(model.failure == nil && model.notice == nil && model.deletionQuestion == nil)
        oldProgress(.uploading, 99, nil)
        #expect(model.progress == nil)

        // The next type must obtain its own fresh counts and confirmation.
        backend.removalCounts = .init(notes: 0, cards: 0)
        model.delete(8)
        await model.settle()
        #expect(model.deletionQuestion?.notetypeId == 8)
        #expect(model.deletionQuestion?.name == (replace ? "Successor" : "Vocabulary"))
        #expect(model.deletionQuestion?.counts == .init(notes: 0, cards: 0))
        #expect(model.deletionQuestion?.expectedGeneration == (replace ? 42 : 0))
        #expect(sync.requests.count == 1 && model.canConfirmDeletion)
        model.cancelQuestion()
        #expect(model.deletionQuestion == nil && sync.requests.count == 1)
        model.delete(8)
        await model.settle()
        sync.holdRemoval = true
        model.confirmDeletion()
        try await waitUntil { sync.heldRemoval != nil }
        oldProgress(.uploading, 99, nil)
        #expect(model.toolbarProgress?.notetypeId == 8 && model.toolbarProgress?.completed == 0)
        sync.finishRemoval()
        await model.settle()
        #expect(sync.requests.map { $0.0.notetypeId } == [7, 8])
        #expect(sync.requests.last?.0.confirmedNotes == 0 && sync.requests.last?.0.confirmedCards == 0)
    }

    @Test(arguments: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10])
    func replacementRemovalClearsStatusOnEveryTerminalPath(_ ending: Int) async throws {
        let (model, backend) = await open()
        backend.records[8] = NoteTypeDraftTests.record()
        let sync = RemovalSync()
        sync.holdRemoval = true
        sync.reachable = ending != 9
        let expectedFailure: NoteTypesModel.Failure?
        switch ending {
        case 0: sync.result = .cancelled; expectedFailure = nil
        case 1: sync.result = .notSaved; expectedFailure = .notSaved
        case 2: sync.error = BridgeError.cancelled; expectedFailure = nil
        case 3: sync.result = .syncStopped; expectedFailure = .syncStopped
        case 4: sync.result = .unconfirmed; expectedFailure = .unconfirmed
        case 5:
            sync.error = BridgeError.notetypeStructureRefused(.removalLossesChanged(notes: 30, cards: 40))
            expectedFailure = .notSaved
        case 6: sync.error = CancellationError(); expectedFailure = nil
        case 7:
            sync.error = BridgeError.commitCompleted(sequence: 42, message: "Committed result unavailable")
            expectedFailure = nil
        case 8, 9: sync.result = .saved(uploaded: false); expectedFailure = nil
        default:
            sync.error = BridgeError.unavailable(reason: "Removal result unavailable")
            expectedFailure = .notSaved
        }
        model.meguriSync = sync
        model.service = { .meguriSync }
        var deleted: [Int64] = []
        model.didDelete = { deleted.append($0) }
        model.delete(7)
        await model.settle()
        model.confirmDeletion()
        defer { sync.finishRemoval() }
        try await waitUntil { sync.heldRemoval != nil }
        let oldProgress = try #require(sync.reportProgress)
        backend.names[0] = .init(id: 7, name: "Successor")
        backend.removalGeneration = 42
        model.invalidate()
        try await waitUntil { model.selection == 7 && model.records[7] != nil }
        model.selection = 8
        try await waitUntil { model.records[8] != nil }
        model.setText(8, card: 0, part: .front, "Successor draft")
        #expect(model.toolbarProgress?.stage == .uploading && !model.canRequestDeletion)
        #expect(model.isEdited(8) && !model.canSave(8))
        model.save(8)
        #expect(backend.saved.isEmpty && sync.requests.count == 1)
        sync.finishRemoval()
        await model.settle()
        #expect(model.progress == nil && model.toolbarProgress == nil && !model.confirming)
        #expect(model.deletionQuestion == nil && model.failure == expectedFailure)
        #expect(model.notice == (ending == 8 ? .notUploaded : nil))
        #expect(deleted.isEmpty && model.items.first?.name == "Successor" && model.records[7] != nil)
        #expect(model.isEdited(8) && model.selection == 8 && model.canSave(8) && model.canDelete(8))
        oldProgress(.uploading, 99, nil)
        #expect(model.progress == nil && backend.saved.isEmpty && sync.requests.count == 1)
    }

    private func waitUntil(_ condition: () -> Bool) async throws {
        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: .seconds(2))
        while !condition(), clock.now < deadline { try await Task.sleep(for: .milliseconds(5)) }
        try #require(condition())
    }

    @Test(arguments: [true, false])
    func matchingIdentityInANewCoreScopeReconfirmsBeforeEitherRoute(_ mp7: Bool) async {
        let (model, backend) = await open()
        let sync = RemovalSync()
        if mp7 { model.meguriSync = sync; model.service = { .meguriSync } }
        backend.removalGeneration = 41
        model.delete(7)
        await model.settle()
        #expect(model.deletionQuestion?.expectedGeneration == 41)
        backend.removalGeneration = 42 // Same name, ID and counts; UI epoch unchanged.
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion?.expectedGeneration == 42)
        #expect(backend.removals.isEmpty && sync.requests.isEmpty)
        model.confirmDeletion()
        await model.settle()
        let requests = mp7 ? sync.requests.map(\.0) : backend.removals
        #expect(requests.first?.expectedGeneration == 42)
    }

    @Test func changedScopeDuringCountsCannotPresentAMixedQuestion() async {
        let (model, backend) = await open()
        backend.removalGeneration = 41
        backend.beforeRemovalCounts = { backend.removalGeneration = 42 }
        model.delete(7)
        await model.settle()
        #expect(model.deletionQuestion == nil && model.failure == .notSaved)
        #expect(backend.removals.isEmpty)
    }

    private func open() async -> (NoteTypesModel, FakeNoteTypesBackend) {
        let backend = FakeNoteTypesBackend()
        let model = NoteTypesModel(backend: backend)
        model.summaryDelay = .zero
        model.appear()
        await model.settle()
        return (model, backend)
    }

    @Test func cancelKeepsTheDraftAndCommitsPendingTextWithoutSaving() async {
        let (model, backend) = await open()
        model.pendingEdits["test"] = {
            model.setText(7, card: 0, part: .front, "Pending text")
            return true
        }
        model.delete(7)
        await model.settle()
        #expect(model.deletionQuestion?.counts == .init(notes: 20, cards: 31))
        #expect(!model.editable(7) && !model.canSave(7))
        #expect(model.isEdited(7))
        model.cancelQuestion()
        #expect(model.deletionQuestion == nil && model.isEdited(7))
        #expect(backend.removals.isEmpty && backend.saved.isEmpty)
    }

    @Test func deleteRetiresOnlyItsDraftAndSelectsARemainingType() async {
        let (model, backend) = await open()
        model.setText(7, card: 0, part: .front, "Draft to retire")
        model.delete(7)
        await model.settle()
        backend.beforeRemoval = {
            #expect(model.progress?.removing == true)
            #expect(model.progress?.completed == 12 && model.progress?.total == nil)
            #expect(!model.canRequestDeletion && !model.canSave(7))
        }
        model.filter = "Sample"
        model.confirmDeletion()
        await model.settle()
        #expect(backend.removals == [.init(notetypeId: 7, confirmedNotes: 20, confirmedCards: 31, expectedGeneration: 0)])
        #expect(!model.items.contains { $0.id == 7 } && model.selection == 8)
        #expect(!model.isEdited(7) && model.draft(7) == nil)
        #expect(model.filter.isEmpty && model.failure == nil && model.progress == nil)
        #expect(backend.saved.isEmpty)
    }

    @Test func committedRemovalErrorRetiresTheDraftAndReportsDeletion() async {
        let (model, backend) = await open()
        model.setText(7, card: 0, part: .front, "Draft to retire")
        var deleted: [Int64] = []
        model.didDelete = { deleted.append($0) }
        model.delete(7)
        await model.settle()
        backend.beforeRemoval = {
            backend.names.removeAll { $0.id == 7 }
            backend.records[7] = nil
        }
        backend.removalErrors = [BridgeError.commitCompleted(sequence: 42, message: "Committed result unavailable")]
        model.confirmDeletion()
        await model.settle()
        #expect(deleted == [7])
        #expect(model.draft(7) == nil && !model.isEdited(7))
        #expect(!model.items.contains { $0.id == 7 } && model.selection == 8)
        #expect(model.failure == nil && model.progress == nil)
    }

    @Test(arguments: [NotetypeRemovalCounts(notes: 21, cards: 30), .init(notes: 19, cards: 32)])
    func eachGrowingCategoryReconfirmsEvenWhenTheTotalShrinks(_ latest: NotetypeRemovalCounts) async {
        let (model, backend) = await open()
        model.delete(7)
        await model.settle()
        backend.removalCounts = latest
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion?.counts == latest && backend.removals.isEmpty)
        model.confirmDeletion()
        await model.settle()
        #expect(backend.removals.first?.confirmedNotes == latest.notes)
        #expect(backend.removals.first?.confirmedCards == latest.cards)
    }

    @Test func zeroNotesStillConfirmAndGainingNotesAsksAgain() async {
        let (model, backend) = await open()
        backend.removalCounts = .init(notes: 0, cards: 0)
        model.delete(7)
        await model.settle()
        #expect(model.deletionQuestion?.counts == .init(notes: 0, cards: 0))
        backend.removalCounts = .init(notes: 1, cards: 1)
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion?.counts == .init(notes: 1, cards: 1))
        #expect(backend.removals.isEmpty)
    }

    @Test(arguments: [false, true])
    func theTransactionRecountRefusalShowsTheNewCountsAndKeepsTheDraft(_ mp7: Bool) async {
        let (model, backend) = await open()
        if mp7 {
            let sync = RemovalSync()
            sync.error = BridgeError.notetypeStructureRefused(.removalLossesChanged(notes: 22, cards: 35))
            model.meguriSync = sync
            model.service = { .meguriSync }
        }
        model.setText(7, card: 0, part: .front, "Keep on refusal")
        model.delete(7)
        await model.settle()
        backend.removalErrors = [BridgeError.notetypeStructureRefused(.removalLossesChanged(notes: 22, cards: 35))]
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion?.counts == .init(notes: 22, cards: 35))
        #expect(model.isEdited(7) && model.failure == nil)
    }

    @Test func aServiceChangeReopensTheQuestionBeforeAnySubmission() async {
        let (model, backend) = await open()
        let sync = RemovalSync()
        model.meguriSync = sync
        model.delete(7)
        await model.settle()
        model.service = { .meguriSync }
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion?.service == .meguriSync)
        #expect(backend.removals.isEmpty && sync.requests.isEmpty)
        model.service = { .other }
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion?.service == .other && backend.removals.isEmpty)
    }

    @Test(arguments: [NoteTypeSyncState.busy, .uploadPending])
    func meguriChosenWithoutReadyAdmissionNeverFallsBackToLocal(_ state: NoteTypeSyncState) async {
        let (model, backend) = await open()
        let sync = RemovalSync()
        sync.noteTypeSyncState = state
        sync.bindingPresent = false
        model.meguriSync = sync
        model.service = { .meguriSync }
        model.deletionService = { await sync.deletionService() }
        model.delete(7)
        await model.settle()
        #expect(!model.canConfirmDeletion)
        model.confirmDeletion()
        await model.settle()
        #expect(backend.removals.isEmpty && sync.requests.isEmpty)
    }

    @Test func selectedMeguriWithoutABindingDeletesLocally() async {
        let (model, backend) = await open()
        let sync = RemovalSync()
        sync.noteTypeSyncState = .notSetUp
        sync.bindingPresent = false
        model.meguriSync = sync
        model.service = { .meguriSync }
        model.deletionService = { await sync.deletionService() }
        model.delete(7)
        await model.settle()
        #expect(model.deletionQuestion?.service == .other && model.canConfirmDeletion)
        model.confirmDeletion()
        await model.settle()
        #expect(backend.removals == [.init(notetypeId: 7, confirmedNotes: 20, confirmedCards: 31, expectedGeneration: 0)])
        #expect(sync.requests.isEmpty && model.failure == nil)
    }

    @Test(arguments: [true, false])
    func bindingAvailabilityChangesReconfirmInBothDirections(_ initiallyBound: Bool) async {
        let (model, backend) = await open()
        let sync = RemovalSync()
        sync.bindingPresent = initiallyBound
        sync.noteTypeSyncState = initiallyBound ? .ready : .notSetUp
        model.meguriSync = sync
        model.service = { .meguriSync }
        model.deletionService = { await sync.deletionService() }
        model.delete(7)
        await model.settle()
        #expect(model.deletionQuestion?.service == (initiallyBound ? .meguriSync : .other))
        sync.bindingPresent = !initiallyBound
        sync.noteTypeSyncState = initiallyBound ? .notSetUp : .ready
        backend.removalCounts = .init(notes: 19, cards: 30)
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion?.service == (initiallyBound ? .other : .meguriSync))
        #expect(model.deletionQuestion?.counts == backend.removalCounts)
        #expect(backend.removals.isEmpty && sync.requests.isEmpty)
        model.confirmDeletion()
        await model.settle()
        let accepted = NotetypeRemoval(notetypeId: 7, confirmedNotes: 19, confirmedCards: 30, expectedGeneration: 0)
        #expect(backend.removals == (initiallyBound ? [accepted] : []))
        #expect(sync.requests.map { $0.0 } == (initiallyBound ? [] : [accepted]))
    }

    @Test(arguments: [true, false])
    func unknownOrStaleBindingNeverCountsAsOff(_ unknown: Bool) async {
        let (model, backend) = await open()
        let sync = RemovalSync()
        sync.noteTypeSyncState = .notSetUp
        sync.bindingPresent = unknown ? nil : true
        model.meguriSync = sync
        model.service = { .meguriSync }
        model.deletionService = { await sync.deletionService() }
        model.delete(7)
        await model.settle()
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion?.service == .meguriSync)
        #expect(backend.removals.isEmpty && sync.requests.isEmpty)
    }

    @Test func bindingReadAfterRecountUsesTheNewAvailability() async {
        let (model, backend) = await open()
        let sync = RemovalSync()
        model.meguriSync = sync
        model.service = { .meguriSync }
        model.deletionService = { await sync.deletionService() }
        model.delete(7)
        await model.settle()
        backend.beforeRemovalCounts = {
            sync.bindingPresent = false
            sync.noteTypeSyncState = .notSetUp
        }
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion?.service == .other)
        #expect(backend.removals.isEmpty && sync.requests.isEmpty)
    }

    @Test func collectionReplacementDuringBindingReadCannotRemove() async {
        let (model, backend) = await open()
        model.delete(7)
        await model.settle()
        model.deletionService = {
            await Task.yield()
            model.invalidate()
            return .other
        }
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion == nil && backend.removals.isEmpty)
    }

    @Test(arguments: [true, false])
    func meguriRemovalCarriesConfirmedCountsAndReachability(_ reachable: Bool) async {
        let (model, backend) = await open()
        let sync = RemovalSync()
        sync.reachable = reachable
        sync.result = .saved(uploaded: reachable)
        model.meguriSync = sync
        model.service = { .meguriSync }
        model.setText(7, card: 0, part: .front, "To retire")
        model.delete(7)
        await model.settle()
        #expect(model.meguriUnreachable == !reachable)
        model.confirmDeletion()
        await model.settle()
        #expect(sync.requests.count == 1 && sync.requests.first?.1 == reachable)
        #expect(sync.requests.first?.0 == .init(notetypeId: 7, confirmedNotes: 20, confirmedCards: 31, expectedGeneration: 0))
        #expect(backend.removals.isEmpty && !model.isEdited(7))
    }

    @Test func failedSyncAndRemovalRefusalKeepDraftsAndDoNotRemove() async {
        let (model, backend) = await open()
        let sync = RemovalSync()
        sync.result = .syncStopped
        model.meguriSync = sync
        model.service = { .meguriSync }
        model.setText(7, card: 0, part: .front, "Keep")
        model.delete(7)
        await model.settle()
        model.confirmDeletion()
        await model.settle()
        #expect(model.isEdited(7) && model.failure == .syncStopped)
        #expect(backend.removals.isEmpty)
        model.failure = nil
        model.service = { .other }
        backend.removalErrors = [BridgeError.unavailable(reason: "Safety backup failed")]
        model.delete(7)
        await model.settle()
        model.confirmDeletion()
        await model.settle()
        #expect(model.isEdited(7) && model.failure == .notSaved)
    }

    @Test func theLastTypeIsProtectedByBothListAndFreshConfirmation() async {
        let (model, backend) = await open()
        model.delete(7)
        await model.settle()
        backend.names = [backend.names[0]]
        model.confirmDeletion()
        await model.settle()
        #expect(model.items.count == 1 && !model.canDelete(7))
        #expect(model.deletionQuestion == nil && backend.removals.isEmpty)
        model.delete(7)
        await model.settle()
        #expect(model.deletionQuestion == nil)
    }

    @Test func collectionReplacementDuringCountsCannotSubmitOrPresentOldWork() async {
        let (model, backend) = await open()
        backend.beforeRemovalCounts = {
            backend.beforeRemovalCounts = nil
            model.invalidate()
        }
        model.delete(7)
        await model.settle()
        #expect(model.deletionQuestion == nil && backend.removals.isEmpty)
        #expect(model.progress == nil)
    }

    @Test func collectionReplacementDuringReconfirmationCannotRemoveTheNewCollection() async {
        let (model, backend) = await open()
        model.delete(7)
        await model.settle()
        backend.beforeRemovalCounts = {
            backend.beforeRemovalCounts = nil
            model.invalidate()
        }
        model.confirmDeletion()
        await model.settle()
        #expect(model.deletionQuestion == nil && backend.removals.isEmpty)
        #expect(model.progress == nil)
    }

    @Test func anInflightDraftCommitFinishesBeforeTheQuestionAndSurvivesCancel() async {
        let (model, _) = await open()
        model.trackCommit(7, "name") {
            await Task.yield()
            return await model.commitRename(7, row: 0, typed: "Changed field")
        }
        model.delete(7)
        await model.settle()
        #expect(model.deletionQuestion != nil && model.isEdited(7))
        model.cancelQuestion()
        #expect(model.draft(7)?.rows.first?.name == "Changed field")
    }
}
