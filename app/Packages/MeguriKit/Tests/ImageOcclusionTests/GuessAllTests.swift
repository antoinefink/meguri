import CoreBridge
import CoreGraphics
import Foundation
import Testing
@testable import ImageOcclusion

@MainActor @Suite struct GuessAllTests {
    private func field(_ numbers: [Int], hideAll: Bool = true) -> String {
        numbers.map {
            "{{c\($0)::image-occlusion:rect:left=.1:top=.1:width=.2:height=.1\(hideAll ? ":oi=1" : "")}}"
        }.joined(separator: "<br>")
    }
    private func session(_ numbers: [Int] = [], editing: Bool = false) -> MaskEditorSession {
        OcclusionDocumentTests().session(field(numbers), editing: editing)
    }
    private func numbers(_ session: MaskEditorSession) -> [UInt16] {
        session.document.shapes.map { $0.data.number }
    }
    private func draw(_ session: MaskEditorSession, ellipse: Bool = false) {
        session.addBox(from: .init(x: 400, y: 400), to: .init(x: 500, y: 500), ellipse: ellipse)
    }

    @Test func blankModeChoiceAppliesToEveryNewShapeAndRoundTripsWithoutMetadata() throws {
        let model = session()
        #expect(model.mode == .hideAllGuessOne)
        model.setMode(.hideAllGuessAll)
        #expect(model.field.isEmpty && model.canUndo)
        model.undo()
        #expect(model.mode == .hideAllGuessOne && model.field.isEmpty)
        model.redo()
        draw(model); draw(model, ellipse: true)
        for point in [CGPoint(x: 600, y: 600), .init(x: 700, y: 600), .init(x: 650, y: 700)] {
            model.addPolygonPoint(point, closingDistance: 5)
        }
        model.closePolygon()
        model.duplicate()
        model.addLabel(at: .init(x: 800, y: 800))
        #expect(numbers(model) == [1, 1, 1, 1, 0])
        let encoded = try OcclusionCodec(field: model.field)
        #expect(encoded.hideAll && encoded.shapes.map(\.number) == [1, 1, 1, 1, 0])
        #expect(encoded.shapes.allSatisfy { $0.unknownProperties.isEmpty })
        let reopened = OcclusionDocumentTests().session(model.field, editing: true)
        #expect(reopened.mode == .hideAllGuessAll && !reopened.canUndo && !reopened.isDirty)
        #expect(reopened.field == model.field)
        draw(reopened)
        #expect(numbers(reopened) == [1, 1, 1, 1, 0, 1])
    }

    @Test func convertingExistingMasksIsOneValidatedHistoryStepAndReportsRetainedCards() throws {
        let model = session([4, 9], editing: true)
        let original = model.field
        var writes = 0
        model.onWrite = { _ in writes += 1 }
        model.select(model.document.shapes[1].id)
        model.setMode(.hideAllGuessAll)
        #expect(numbers(model) == [4, 4] && model.hideAll && writes == 1)
        #expect(model.removedNumbers == [9] && model.retainedCardNotice == 9)
        #expect(model.selection == [model.document.shapes[1].id] && model.selectedNumber == 4)
        let shared = model.field
        model.retainedCardNotice = nil
        model.undo()
        #expect(model.field == original && model.mode == .hideAllGuessOne && writes == 2)
        model.redo()
        #expect(model.field == shared && model.mode == .hideAllGuessAll && writes == 3)
        #expect(model.retainedCardNotice == nil)
        draw(model)
        #expect(numbers(model) == [4, 4, 4])
        let added = try #require(model.document.shapes.last)
        #expect(model.selection == [added.id])
        model.deleteSelection()
        #expect(numbers(model) == [4, 4], "Deleting the fresh mask must keep the existing masks")
        #expect(model.document.shapes.allSatisfy { $0.data.sourceIndex != nil })
    }

    @Test(arguments: [MaskCardMode.hideAllGuessOne, .hideOneGuessOne])
    func switchingBackSplitsSharedCardsWithRustAllocation(mode: MaskCardMode) throws {
        let model = session([4, 9])
        model.setMode(.hideAllGuessAll)
        draw(model)
        model.setMode(mode)
        #expect(numbers(model) == [4, 1, 2])
        #expect(model.mode == mode && model.hideAll == (mode == .hideAllGuessOne))
        #expect(try OcclusionCodec(field: model.field).shapes.map(\.number) == [4, 1, 2])
        model.undo()
        #expect(model.mode == .hideAllGuessAll && numbers(model) == [4, 4, 4])
        model.redo()
        #expect(model.mode == mode && numbers(model) == [4, 1, 2])
        draw(model)
        #expect(numbers(model) == [4, 1, 2, 3])
    }

    @Test func manualGroupsSurviveModeSwitchButExplicitUngroupExitsGuessAll() {
        let model = session([2, 2, 8])
        model.setMode(.hideAllGuessAll)
        draw(model)
        model.setMode(.hideAllGuessOne)
        #expect(numbers(model) == [1, 1, 3, 4])
        #expect(model.document.items.map(\.count) == [2, 1, 1])
        // A normal manual group still duplicates with a fresh shared number.
        model.select(model.document.shapes[0].id); model.duplicate()
        #expect(Array(numbers(model).suffix(2)) == [2, 2])
        model.setMode(.hideAllGuessAll)
        model.select(model.document.shapes[0].id)
        #expect(model.canUngroup)
        model.ungroup()
        #expect(model.mode == .hideAllGuessOne)
        #expect(numbers(model)[0] != numbers(model)[1])
        #expect(numbers(model)[4] == numbers(model)[5], "Unrelated remembered groups survive")
        model.undo()
        #expect(model.mode == .hideAllGuessAll && Set(numbers(model)).count == 1)
    }

    @Test func c0AndTextStaySeparateAndDoNotControlModeInference() throws {
        let source = field([0, 4, 9]) + "<br>{{c1::image-occlusion:text:left=.1:top=.1:text=label:scale=1:oi=1}}"
        let model = OcclusionDocumentTests().session(source)
        let special = [model.document.shapes[0].data, model.document.shapes[3].data]
        model.setMode(.hideAllGuessAll)
        #expect(numbers(model) == [0, 4, 4, 1])
        #expect([model.document.shapes[0].data, model.document.shapes[3].data] == special)
        model.selectAll()
        #expect(!model.canGroup && model.selectedNumber == nil)
        model.setMode(.hideAllGuessOne)
        #expect(numbers(model) == [0, 4, 2, 1], "Rust allocation counts the label's occupied c1")
        let reopened = OcclusionDocumentTests().session(field([0, 7, 7]) + "<br>{{c0::image-occlusion:text:left=.1:top=.1:text=label}}")
        #expect(reopened.mode == .hideAllGuessAll)
        for source in [field([7]), field([0, 7]), field([7, 7], hideAll: false)] {
            let single = OcclusionDocumentTests().session(source)
            #expect(single.mode != .hideAllGuessAll)
            draw(single)
            #expect(numbers(single).last == 1)
        }
    }

    @Test func sharedCardHasIndependentAccessibleMasksAndCardSelectionIncludesAll() {
        let model = session([6, 6])
        let viewport = CanvasViewport(reference: model.referenceSize, area: model.referenceSize)
        let items = model.document.accessibilityItems(in: viewport)
        #expect(items.count == 2 && Set(items.map(\.identifier)).count == 2)
        #expect(items.allSatisfy { $0.ids.count == 1 })
        model.select(model.document.shapes[1].id)
        #expect(model.selection.count == 1 && model.selectedNumber == 6)
        model.select(number: 6)
        #expect(model.selection.count == 2)
        model.select(number: 999)
        #expect(model.selection.count == 2)
    }

    @Test func refusedModeWritePreservesNumbersSelectionHistoryAndBinding() {
        let unsafe = "{{c4::image-occlusion:rect:left=.1:top=.1:width=.2:height=.1:zz=a}:oi=1}}"
        let model = OcclusionDocumentTests().session(unsafe + "<br>" + unsafe, editing: true)
        #expect(model.isReadable)
        model.selectAll()
        let original = model.document, selected = model.selection, source = model.field
        var writes = 0
        model.onWrite = { _ in writes += 1 }
        model.setMode(.hideOneGuessOne)
        #expect(model.document == original && model.selection == selected && model.field == source)
        #expect(writes == 0 && !model.canUndo && model.removedNumbers.isEmpty && model.retainedCardNotice == nil)
        #expect(model.errorKey == "io.editor.unwritable")
    }

    @Test func regroupingKeepsUnknownPropertiesAndUndoRestoresOriginalBytes() throws {
        let source = OcclusionDocumentTests().rect1 + " \t<br/>" + OcclusionDocumentTests().protected
        let model = OcclusionDocumentTests().session(source)
        let unknown = model.document.shapes[1].data.unknownProperties
        model.setMode(.hideAllGuessAll)
        #expect(numbers(model) == [1, 1])
        #expect(model.document.shapes[1].data.sourceIndex == 1)
        #expect(model.document.shapes[1].data.unknownProperties == unknown)
        #expect(try OcclusionCodec(field: model.field).shapes[1].unknownProperties == unknown)
        model.undo()
        #expect(model.field == source)
    }

    @Test func heldHostRefusesModeChangeWithoutChangingSelectionOrHistory() {
        var accepts = true
        let model = MaskEditorSession(field: field([1, 4]), isEditing: true, acceptsWrite: { _ in accepts })
        model.setReferenceSizeIfNeeded(imageSize: .init(width: 1000, height: 1000),
            area: .init(width: 1000, height: 1000), displayScale: 1)
        model.selectAll()
        let original = model.document, selected = model.selection, source = model.field
        accepts = false
        model.setMode(.hideAllGuessAll)
        #expect(model.document == original && model.selection == selected && model.field == source)
        #expect(!model.canUndo && model.retainedCardNotice == nil && model.removedNumbers.isEmpty)
    }

    @Test func blankNextDraftCarriesGuessAllWithoutWritingOrHistory() {
        let model = MaskEditorSession(field: "", isEditing: false, startingMode: .hideAllGuessAll)
        model.resetForImageChange()
        model.setReferenceSizeIfNeeded(imageSize: .init(width: 1000, height: 1000),
            area: .init(width: 1000, height: 1000), displayScale: 1)
        #expect(model.mode == .hideAllGuessAll && model.field.isEmpty && !model.canUndo && !model.isDirty)
        draw(model); draw(model)
        #expect(numbers(model) == [1, 1] && model.retainedCardNotice == nil)
    }
}
