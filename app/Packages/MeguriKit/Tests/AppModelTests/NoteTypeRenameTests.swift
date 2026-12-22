@testable import AppModel
import CoreBridge
import Foundation
import Testing

/// `notetypes/workspace` W12's Rename through the section's model: saved at
/// once, apart from the draft, which stays open on the renamed version.
@MainActor @Suite struct NoteTypeRenameTests {
    private func open() async -> (NoteTypesModel, FakeNoteTypesBackend) {
        let backend = FakeNoteTypesBackend()
        let model = NoteTypesModel(backend: backend)
        model.summaryDelay = .zero
        model.appear()
        await model.settle()
        return (model, backend)
    }

    @Test func aRenameSavesAtOnceAndTheRowTakesItsNewPlaceStillSelected() async {
        let (model, backend) = await open()
        #expect(model.selection == 7 && model.items.map(\.id) == [7, 8, 9])
        model.startRenamingType(7)
        #expect(model.renamingType == 7)
        model.renameType(7, to: "Words")
        #expect(model.renamingType == nil && model.item(7)?.name == "Words", "the row never shows the old name again")
        await model.settle()
        #expect(backend.renames == ["Words"] && backend.saved.isEmpty)
        #expect(model.items.map(\.id) == [9, 8, 7] && model.selection == 7 && model.typeRenamed == 1)
        #expect(model.draft(7)?.name == "Words" && !model.isEdited(7) && model.failure == nil)
    }

    @Test func theStoredNameShowsWhenAnotherNoteTypeHasTheTypedOne() async {
        let (model, _) = await open()
        model.renameType(7, to: "VOCABULARY")
        await model.settle()
        #expect(model.item(7)?.name == "VOCABULARY+" && model.draft(7)?.name == "VOCABULARY+")
        // Another spelling of its own name collides with nothing.
        model.renameType(7, to: "vocabulary+")
        await model.settle()
        #expect(model.item(7)?.name == "vocabulary+" && model.failure == nil)
    }

    @Test(arguments: ["", "  ", "\"\"", " \" ", "Sample", "\"Sample\""]) func aBlankOrUnchangedNameKeepsTheOldOne(_ typed: String) async {
        let (model, backend) = await open()
        model.startRenamingType(7)
        model.renameType(7, to: typed)
        await model.settle()
        #expect(model.renamingType == nil && backend.renames.isEmpty && model.item(7)?.name == "Sample" && model.failure == nil)
    }

    /// The commit's change event can arrive before or after the rename ends.
    @Test(arguments: [false, true]) func anOpenDraftGoesOnUnderTheNewName(_ eventFirst: Bool) async throws {
        let (model, backend) = await open()
        model.setText(7, card: 0, part: .front, "{{Back}}")
        model.deleteField(7, row: 2)
        if eventFirst {
            backend.renamed = { [weak model] in model?.changesCommitted(.notetypes([7])) }
        }
        model.renameType(7, to: "Words")
        await model.settle()
        if !eventFirst { model.changesCommitted(.notetypes([7])); await model.settle() }
        let draft = try #require(model.draft(7))
        #expect(draft.name == "Words" && draft.isEdited && draft.text(0, .front) == "{{Back}}" && draft.rows.map(\.deleted) == [false, false, true])
        #expect(model.changedElsewhere.isEmpty && model.undoStep == .deleteField)
        // Save is made against the renamed version and keeps its name.
        let structure = draft.structureDraft()
        #expect(structure.base == [1, 2, 3, 1] && structure.name == "Words")
    }

    @Test func aRenameLeavesTheCountsBesideTheFieldsOnScreen() async throws {
        let (model, _) = await open()
        let row = try #require(model.draft(7)?.rows.first)
        #expect(model.notesWithContent(7, row: row)?.count == 20)
        // Looks between every two steps of the model's own work.
        let watch = Task {
            var blank = false
            while !Task.isCancelled {
                blank = blank || model.notesWithContent(7, row: row) == nil
                await Task.yield()
            }
            return blank
        }
        model.renameType(7, to: "Words")
        await model.settle()
        model.changesCommitted(.notetypes([7]))
        #expect(model.notesWithContent(7, row: row)?.count == 20, "no blank column while the new version is read")
        await model.settle()
        watch.cancel()
        #expect(await !watch.value)
        #expect(model.notesWithContent(7, row: row)?.count == 20 && model.draft(7)?.name == "Words")
    }

    @Test func aVersionChangedElsewhereTooKeepsItsRowAndIsStillRenamed() async {
        let (model, backend) = await open()
        model.setText(7, card: 0, part: .front, "{{Back}}")
        let stored = NoteTypeDraftTests.record(fields: ["Front", "Back"])
        backend.records[7] = NotetypeRecord(id: 7, name: "Sample", kind: 0, sortField: 0, css: stored.css, base: [9], fields: stored.fields,
                                            templates: stored.templates)
        // The rename reads the stored version itself: its base is never this screen's older one.
        model.renameType(7, to: "Words")
        await model.settle()
        #expect(backend.records[7]?.name == "Words" && model.item(7)?.name == "Words" && model.failure == nil)
        #expect(model.changedElsewhere == [7] && model.draft(7)?.text(0, .front) == "{{Back}}")
    }

    /// ⌘S while a name is still being typed in the list: the name, then the draft on the renamed version.
    @Test func saveSavesTheTypedNameFirst() async {
        let (model, backend) = await open()
        model.setText(7, card: 0, part: .front, "{{Back}}")
        model.startRenamingType(7)
        model.typedTypeName = "Words"
        model.save()
        #expect(model.renamingType == nil && !model.canDelete(7), "nothing else starts before the rename ends")
        await model.settle()
        #expect(backend.renames == ["Words"] && backend.saved.count == 1 && model.failure == nil)
        #expect(backend.saved.first?.name == "Words" && backend.saved.first?.base == [1, 2, 3, 1])
    }

    /// The rename's event comes while its own read runs, and starts a slower one: Save waits for that one.
    @Test func saveWaitsForTheNewestReadOfTheRenamedVersion() async {
        let (model, backend) = await open()
        model.setText(7, card: 0, part: .front, "{{Back}}")
        backend.renamed = { [weak model, weak backend] in
            backend?.afterRead = {
                backend?.readWait = .milliseconds(100)
                model?.changesCommitted(.notetypes([7]))
                await Task.yield()
            }
        }
        model.startRenamingType(7)
        model.typedTypeName = "Words"
        model.save()
        await model.settle()
        #expect(backend.saved.map(\.name) == ["Words"] && backend.saved.first?.base == [1, 2, 3, 1])
        #expect(!model.changedElsewhere.contains(7) && model.failure == nil)
    }

    /// The renamed version cannot be read at first: Save reads it again, and says so when it still cannot.
    @Test(arguments: [1, 2]) func saveReadsTheRenamedVersionFirst(_ failures: Int) async {
        let (model, backend) = await open()
        model.setText(7, card: 0, part: .front, "{{Back}}")
        backend.renamed = { [weak backend] in
            backend?.readErrors = Array(repeating: BridgeError.unavailable(reason: "test"), count: failures)
        }
        model.startRenamingType(7)
        model.typedTypeName = "Words"
        model.save()
        await model.settle()
        if failures == 2 {
            #expect(backend.saved.isEmpty && model.failure == .notSaved && model.isEdited(7))
            model.failure = nil
            model.save()
            await model.settle()
        }
        #expect(backend.renames == ["Words"] && backend.saved.map(\.base) == [[1, 2, 3, 1]])
        #expect(model.failure == nil && !model.changedElsewhere.contains(7))
    }

    /// The list read after a rename can fail: the row still shows the stored name.
    @Test func theRowShowsTheStoredNameWithoutTheList() async {
        let (model, backend) = await open()
        backend.listErrors = [BridgeError.unavailable(reason: "test")]
        model.renameType(7, to: "VOCABULARY")
        await model.settle()
        #expect(model.item(7)?.name == "VOCABULARY+" && backend.listErrors.isEmpty)
        backend.listErrors = [BridgeError.unavailable(reason: "test")]
        backend.renameErrors = [BridgeError.unavailable(reason: "test")]
        model.renameType(7, to: "Words")
        await model.settle()
        #expect(model.item(7)?.name == "VOCABULARY+" && model.failure == .notRenamed && backend.listErrors.isEmpty)
    }

    /// A list read that lands while another name waits leaves the typed name on its row.
    @Test func aWaitingNameStaysOnItsRowWhileTheListIsRead() async {
        let (model, backend) = await open()
        backend.records[8] = NoteTypeDraftTests.record()
        model.renameType(8, to: "Other")
        model.renameType(7, to: "VOCABULARY")
        var shown: [String?] = []
        backend.beforeRename = { [weak model, weak backend] in
            shown.append(model?.item(7)?.name)
            if shown.count == 2 { backend?.listErrors = [BridgeError.unavailable(reason: "test")] }
        }
        await model.settle()
        #expect(shown == ["VOCABULARY", "VOCABULARY"] && backend.listErrors.isEmpty)
        #expect(model.item(7)?.name == backend.names.first { $0.id == 7 }?.name && model.item(8)?.name == "Other")
    }

    /// A list read that started before the rename ends after it, and the next one fails.
    @Test func anOlderListReadLeavesTheNewName() async {
        let (model, backend) = await open()
        backend.beforeRename = { [weak model, weak backend] in
            backend?.listWait = .milliseconds(60)
            model?.changesCommitted(.notetypes([9]))
            for _ in 0..<10 { await Task.yield() }
            backend?.listErrors = [BridgeError.unavailable(reason: "test")]
        }
        backend.readWait = .milliseconds(100)
        model.renameType(7, to: "Words")
        await model.settle()
        #expect(model.item(7)?.name == "Words" && backend.listErrors.isEmpty)
    }

    /// The renamed row stays under a filter its new name does not match, until the filter changes.
    @Test func aRenamedRowStaysUnderTheFilter() async {
        let (model, _) = await open()
        model.filter = "sample"
        model.renameType(7, to: "Words")
        #expect(model.filteredItems.contains { $0.id == 7 })
        await model.settle()
        #expect(model.filteredItems.contains { $0.id == 7 } && model.selection == 7)
        model.filter = "sampl"
        #expect(!model.filteredItems.contains { $0.id == 7 })
    }

    /// An edit taken back leaves an unedited draft whose undo steps a rename keeps.
    @Test func aRenameKeepsTheUndoStepsOfAnUneditedDraft() async {
        let (model, _) = await open()
        model.deleteField(7, row: 2)
        model.undo()
        #expect(!model.isEdited(7) && model.redoStep != nil)
        model.renameType(7, to: "Words")
        await model.settle()
        #expect(model.redoStep != nil && model.draft(7)?.name == "Words")
    }

    /// A menu drawn while the rename is saved draws again once it can be used.
    @Test func theMenuLearnsThatTheRenameEnded() async {
        let (model, backend) = await open()
        backend.readWait = .milliseconds(50)
        model.startRenamingType(7)
        model.renameType(7, to: "Words")
        await confirmation { told in
            let enabled = withObservationTracking { model.canRename(7) } onChange: { told() }
            #expect(!enabled)
            // The list and everything else it reads is still: only the end of the save can tell it.
            await model.settle()
        }
        #expect(model.canRename(7) && model.canDelete(7))
    }

    @Test func deleteSavesTheTypedNameFirst() async {
        let (model, backend) = await open()
        model.startRenamingType(7)
        model.typedTypeName = "Words"
        model.delete(7)
        await model.settle()
        #expect(backend.renames == ["Words"] && model.failure == nil)
        #expect(model.deletionQuestion?.name == "Words")
    }

    @Test func renamingAnotherRowSavesTheTypedName() async {
        let (model, backend) = await open()
        model.startRenamingType(7)
        model.typedTypeName = "Words"
        model.startRenamingType(8)
        #expect(model.renamingType == 8 && model.typedTypeName == nil)
        await model.settle()
        #expect(backend.renames == ["Words"] && model.renamingType == 8 && model.item(7)?.name == "Words")
    }

    @Test func aRefusalPutsTheOldNameBackAndSaysWhy() async {
        let (model, backend) = await open()
        backend.renameErrors = [BridgeError.notetypeRefused(.template(kind: .noFrontField, template: 0, side: nil, name: nil, earlier: nil)),
                                BridgeError.unavailable(reason: "test")]
        model.renameType(7, to: "Words")
        await model.settle()
        #expect(model.failure == .notRenamedTemplates && model.item(7)?.name == "Sample")
        model.failure = nil
        model.renameType(7, to: "Words")
        await model.settle()
        #expect(model.failure == .notRenamed && model.item(7)?.name == "Sample" && model.typeRenamed == 0)
        // An op that wrote and then could not say so is a rename.
        model.failure = nil
        backend.renameErrors = [BridgeError.commitCompleted(sequence: 1, message: "")]
        model.renameType(7, to: "Words")
        await model.settle()
        #expect(model.failure == nil && model.typeRenamed == 1)
    }

    @Test func nothingIsRenamedWhileTheCollectionTakesNoWrite() async {
        let (model, backend) = await open()
        model.writable = { false }
        #expect(!model.canRename(7))
        model.startRenamingType(7)
        #expect(model.renamingType == nil)
        model.renameType(7, to: "Words")
        await model.settle()
        #expect(backend.renames.isEmpty && model.failure == .notRenamed && model.item(7)?.name == "Sample")
    }

    @Test func aCollectionThatClosesDropsTheRename() async {
        let (model, backend) = await open()
        backend.beforeRename = { [weak model] in model?.invalidate() }
        model.renameType(7, to: "Words")
        await model.settle()
        #expect(model.typeRenamed == 0 && model.failure == nil && model.renamingType == nil)
    }
}
