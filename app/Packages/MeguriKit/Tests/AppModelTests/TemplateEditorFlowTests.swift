@testable import AppModel
@testable import CoreBridge
import Foundation
import Testing

/// The reads Edit Template makes, scripted: notes, their cards and note types.
@MainActor private final class FakeTemplateEditorBackend: TemplateEditorBackend {
    var notes: [Int64: NoteRecord] = [:]
    var notetypes: [Int64: NotetypeRecord] = [:]
    var cards: [Int64: [NoteCard]] = [:]

    func note(_ id: Int64) async throws -> NoteRecord {
        guard let note = notes[id] else { throw BridgeError.notFound(table: .notes, key: "\(id)") }
        return note
    }
    func notetype(_ id: Int64) async throws -> NotetypeRecord {
        guard let notetype = notetypes[id] else { throw BridgeError.notFound(table: .notetypes, key: "\(id)") }
        return notetype
    }
    func cards(ofNote id: Int64) async throws -> [NoteCard] { cards[id] ?? [] }
}

/// A preview core that records which note and card type each render was for.
@MainActor private final class RecordingPreviewBackend: NoteTypePreviewBackend {
    var notes: [Int64] = [3, 5, 9]
    private(set) var renders: [(note: Int64?, target: UInt32)] = []

    func render(_ draft: NotetypeStructureDraft, note: Int64?, target: UInt32, fillEmpty: Bool) async throws -> NoteTypePreviewRender {
        renders.append((note, target))
        let template = draft.templates[Int(min(target, UInt32(draft.templates.count - 1)))]
        return NoteTypePreviewRender(question: "Q:" + template.front, answer: "A:" + template.back, outcome: .rendered, noteID: note)
    }

    func noteIds(_ notetype: Int64) async throws -> [Int64] { notes }
}

/// `notetypes/workspace` W17: Edit Template opens on the card it came from
/// (its note type, card type, side and note), shares the workspace's draft,
/// moves its Save question over itself, and asks before closing with changes.
@MainActor @Suite struct TemplateEditorFlowTests {
    private static func twoCardTypes(kind: Int32 = 0) -> NotetypeRecord {
        let base = NoteTypeDraftTests.record(templates: [("Card 1", "{{Front}}", "{{FrontSide}}<hr id=answer>{{Back}}"),
                                                         ("Card 2", "{{Back}}", "{{FrontSide}}<hr id=answer>{{Front}}")])
        return NotetypeRecord(id: base.id, name: base.name, kind: kind, sortField: base.sortField, css: base.css, base: base.base,
                              fields: base.fields, templates: kind == 1 ? [base.templates[0]] : base.templates)
    }

    private struct Fixture {
        let flow: TemplateEditorFlow
        let model: NoteTypesModel
        let notetypes: FakeNoteTypesBackend
        let reads: FakeTemplateEditorBackend
        let preview: RecordingPreviewBackend
    }

    private func make(kind: Int32 = 0) -> Fixture {
        let notetypes = FakeNoteTypesBackend()
        notetypes.records[7] = Self.twoCardTypes(kind: kind)
        let preview = RecordingPreviewBackend()
        let model = NoteTypesModel(backend: notetypes, preview: NoteTypePreview(backend: preview))
        model.summaryDelay = .zero
        model.preview.typingDelay = .milliseconds(20)
        model.preview.defaults = nil
        model.preview.present = { _ in true }
        let reads = FakeTemplateEditorBackend()
        reads.notetypes[7] = Self.twoCardTypes(kind: kind)
        reads.notes[5] = NoteRecord(id: 5, notetypeId: 7, fields: ["a", "b", ""], tags: [], guid: "g5")
        reads.cards[5] = [NoteCard(id: 50, ord: 0, deckId: 1, originalDeckId: 0), NoteCard(id: 51, ord: 1, deckId: 1, originalDeckId: 0)]
        let flow = TemplateEditorFlow(noteTypes: model, backend: reads)
        return Fixture(flow: flow, model: model, notetypes: notetypes, reads: reads, preview: preview)
    }

    private func settle(_ fixture: Fixture) async {
        await fixture.model.settle()
        try? await Task.sleep(for: .milliseconds(60))
        await fixture.model.preview.settled()
    }

    @Test func opensOnTheCardsTypeSideAndNote() async {
        let fixture = make()
        var presented = 0
        fixture.flow.present = { presented += 1 }
        let opened = await fixture.flow.open(.init(note: 5, card: 51, side: .answer))
        // The pane appears with the editor.
        fixture.model.preview.hostAppeared()
        await settle(fixture)
        #expect(opened && presented == 1 && fixture.flow.isPresented && fixture.flow.presentRequests == 1)
        #expect(fixture.model.selection == 7 && fixture.model.tab == .cards && fixture.model.shownCard(7) == 1)
        #expect(fixture.model.cardPart == .back && fixture.model.preview.side == .answer)
        #expect(fixture.model.templateEditorShown)
        // The note the card belongs to is the one previewed, on its card type.
        #expect(fixture.preview.renders.last?.note == 5 && fixture.preview.renders.last?.target == 1)
        #expect(fixture.model.preview.notePosition! == (2, 3))
    }

    @Test func aNoteRowWithoutACardOpensOnTheNotesFirstCardType() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: nil, side: .question))
        await settle(fixture)
        #expect(fixture.model.shownCard(7) == 0 && fixture.model.cardPart == .front && fixture.model.preview.side == .question)
    }

    @Test func aClozeCardOpensOnItsNumber() async {
        let fixture = make(kind: 1)
        fixture.reads.cards[5] = [NoteCard(id: 50, ord: 0, deckId: 1, originalDeckId: 0), NoteCard(id: 52, ord: 2, deckId: 1, originalDeckId: 0)]
        await fixture.flow.open(.init(note: 5, card: 52, side: .question))
        fixture.model.preview.hostAppeared()
        await settle(fixture)
        #expect(fixture.model.shownCard(7) == 0)
        #expect(fixture.model.preview.clozeNumber == 3)
    }

    @Test func aNoteThatCannotBeReadOpensNothing() async {
        let fixture = make()
        var presented = 0
        fixture.flow.present = { presented += 1 }
        let opened = await fixture.flow.open(.init(note: 404, card: nil, side: .question))
        #expect(!opened && presented == 0 && !fixture.flow.isPresented && fixture.flow.openFailed)
        #expect(!fixture.model.templateEditorShown)
    }

    @Test func nothingOpensWhileTheCollectionIsNotReady() async {
        let fixture = make()
        fixture.flow.available = { false }
        let opened = await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        #expect(!opened && !fixture.flow.isPresented && fixture.model.selection == nil)
    }

    @Test func aSecondCardBringsTheEditorForwardOnIt() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        await fixture.flow.open(.init(note: 5, card: 51, side: .answer))
        await settle(fixture)
        #expect(fixture.flow.presentRequests == 2 && fixture.model.shownCard(7) == 1 && fixture.model.cardPart == .back)
    }

    @Test func closingWithoutChangesClosesAndGivesThePreviewBack() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        await settle(fixture)
        #expect(fixture.flow.requestClose() && !fixture.flow.closeAsked)
        fixture.flow.closed()
        #expect(!fixture.flow.isPresented && !fixture.model.templateEditorShown)
    }

    @Test func closingWithChangesAsksAndDontSaveDiscardsThem() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        await settle(fixture)
        fixture.model.setText(7, card: 0, part: .front, "<b>{{Front}}</b>")
        #expect(fixture.model.isEdited(7) && fixture.flow.hasChanges)
        #expect(!fixture.flow.requestClose() && fixture.flow.closeAsked)
        fixture.flow.keepEditing()
        #expect(!fixture.flow.closeAsked && fixture.model.isEdited(7))
        #expect(!fixture.flow.requestClose())
        fixture.flow.discardAndClose()
        #expect(!fixture.flow.closeAsked && fixture.flow.closeRequests == 1 && !fixture.model.isEdited(7))
    }

    @Test func saveFromTheCloseQuestionClosesOnceSaved() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        await settle(fixture)
        fixture.model.setText(7, card: 0, part: .front, "<b>{{Front}}</b>")
        await settle(fixture)
        #expect(!fixture.flow.requestClose())
        fixture.flow.saveAndClose()
        #expect(fixture.flow.closesAfterSave && !fixture.flow.closeAsked)
        await settle(fixture)
        fixture.flow.saveStateChanged()
        #expect(fixture.notetypes.saved.count == 1 && !fixture.model.isEdited(7))
        #expect(fixture.flow.closeRequests == 1 && !fixture.flow.closesAfterSave)
    }

    @Test func aSaveThatFailsKeepsTheEditorOpen() async {
        let fixture = make()
        fixture.notetypes.saveErrors = [BridgeError.notFound(table: .notetypes, key: "7")]
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        await settle(fixture)
        fixture.model.setText(7, card: 0, part: .front, "<b>{{Front}}</b>")
        await settle(fixture)
        fixture.flow.saveAndClose()
        await settle(fixture)
        fixture.flow.saveStateChanged()
        #expect(fixture.model.isEdited(7) && fixture.flow.closeRequests == 0)
    }

    @Test func theEditorHoldsThePreviewOnTheFieldsTabToo() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: 51, side: .answer))
        fixture.model.preview.hostAppeared()
        await settle(fixture)
        let before = fixture.preview.renders.count
        // The Note Types section switching tabs leaves the editor's card on screen.
        fixture.model.tab = .fields
        fixture.model.setText(7, card: 1, part: .back, "{{Front}}")
        await settle(fixture)
        #expect(fixture.preview.renders.count > before && fixture.model.previewSubject()?.position == 1)
        fixture.flow.closed()
        #expect(fixture.model.previewSubject() == nil)
    }

    @Test func everySaveEndRaisesTheCounterTheEditorWatches() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        await settle(fixture)
        fixture.model.setText(7, card: 0, part: .front, "<b>{{Front}}</b>")
        await settle(fixture)
        let before = fixture.model.saveEnded
        fixture.model.save(7)
        await settle(fixture)
        // A save too quick for a frame still moves the counter, so closing after Save cannot miss it.
        #expect(fixture.model.saveEnded == before &+ 1 && !fixture.model.isEdited(7))
    }

    @Test func aNewCardDropsAPendingCloseQuestion() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        await settle(fixture)
        fixture.model.setText(7, card: 0, part: .front, "<b>{{Front}}</b>")
        #expect(!fixture.flow.requestClose() && fixture.flow.closeAsked)
        await fixture.flow.open(.init(note: 5, card: 51, side: .answer))
        #expect(!fixture.flow.closeAsked && !fixture.flow.closesAfterSave)
    }

    @Test func openInNoteTypesClosesWithoutAskingAndKeepsTheDraft() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        await settle(fixture)
        fixture.model.setText(7, card: 0, part: .front, "<b>{{Front}}</b>")
        fixture.flow.handOff()
        #expect(fixture.flow.closeRequests == 1 && fixture.flow.requestClose() && !fixture.flow.closeAsked)
        fixture.flow.closed()
        #expect(fixture.model.isEdited(7) && !fixture.model.templateEditorShown)
        // The next opening asks again.
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        #expect(!fixture.flow.requestClose())
    }

    @Test func aReplacedCollectionClosesTheEditor() async {
        let fixture = make()
        await fixture.flow.open(.init(note: 5, card: 50, side: .question))
        await settle(fixture)
        fixture.model.invalidate()
        fixture.flow.invalidate()
        #expect(!fixture.flow.isPresented && fixture.flow.closeRequests == 1 && !fixture.model.templateEditorShown)
    }
}
