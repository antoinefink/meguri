import CoreBridge
import CoreGraphics
import Foundation
import Testing
@testable import ImageOcclusion

@MainActor @Suite struct GuessAllTests {
    private func field(_ numbers: [Int], hideAll: Bool = true, guessAll: Bool = false) -> String {
        numbers.map {
            "{{c\($0)::image-occlusion:rect:left=.1:top=.1:width=.2:height=.1\(guessAll && $0 > 0 ? ":meguriGuessAll=1" : "")\(hideAll ? ":oi=1" : "")}}"
        }.joined(separator: "<br>")
    }
    private func session(_ numbers: [Int] = [], editing: Bool = false, guessAll: Bool = false) -> MaskEditorSession {
        OcclusionDocumentTests().session(field(numbers, guessAll: guessAll), editing: editing)
    }
    private func numbers(_ session: MaskEditorSession) -> [UInt16] {
        session.document.shapes.map { $0.data.number }
    }
    private func draw(_ session: MaskEditorSession, ellipse: Bool = false) {
        session.addBox(from: .init(x: 400, y: 400), to: .init(x: 500, y: 500), ellipse: ellipse)
    }

    @Test func unmarkedManualGroupKeepsModeAndItemsAfterSaveAndReopen() throws {
        let source = field([7, 7])
        let model = OcclusionDocumentTests().session(source, editing: true)
        #expect(model.field == source && !model.isDirty && !model.canUndo)
        #expect(model.mode == .hideAllGuessOne && model.document.items.map(\.count) == [2])
        model.select(model.document.shapes[1].id)
        #expect(model.selection.count == 2)
        model.commit(model.moved(dx: 20, dy: 0, finishing: true))
        let saved = model.field
        #expect(saved != source)
        #expect(try OcclusionCodec(field: saved).shapes.allSatisfy { $0.unknownProperties.isEmpty })
        let reopened = OcclusionDocumentTests().session(saved, editing: true)
        #expect(reopened.mode == .hideAllGuessOne && reopened.document.items.map(\.count) == [2])
        draw(reopened)
        #expect(numbers(reopened) == [7, 7, 1])
        #expect(reopened.document.items.map(\.count) == [2, 1])
        model.undo()
        #expect(model.field == source)
    }

    @Test func savedSingletonRetainsGuessAllAndNewMasksShareItsOrdinal() throws {
        let model = session([7], editing: true)
        let source = model.field, original = model.document
        model.setMode(.hideAllGuessAll)
        let saved = model.field
        #expect(saved != source && model.document.shapes == original.shapes)
        #expect(try OcclusionCodec(field: saved).shapes[0].unknownProperties == [.init(key: "meguriGuessAll", value: "1")])
        model.undo()
        #expect(model.field == source && model.document == original)
        model.redo()
        #expect(model.field == saved)
        let reopened = OcclusionDocumentTests().session(saved, editing: true)
        #expect(reopened.mode == .hideAllGuessAll && reopened.field == saved && !reopened.isDirty && !reopened.canUndo)
        draw(reopened)
        #expect(numbers(reopened) == [7, 7])
        #expect(try OcclusionCodec(field: reopened.field).shapes.allSatisfy {
            $0.unknownProperties == [.init(key: "meguriGuessAll", value: "1")]
        })
    }

    @Test func stalePartialAndWrongMarkersDoNotSelectGuessAll() throws {
        let sources = [field([4, 9], guessAll: true),
                       field([7], guessAll: true) + "<br>" + field([7]),
                       field([7, 7], hideAll: false, guessAll: true),
                       field([0]).replacingOccurrences(of: ":oi=1", with: ":meguriGuessAll=1:oi=1"),
                       "{{c7::image-occlusion:text:left=.1:top=.1:text=label:meguriGuessAll=1:oi=1}}",
                       field([7, 7], guessAll: true).replacingOccurrences(of: "meguriGuessAll=1", with: "meguriGuessAll=01")]
        for source in sources {
            let model = OcclusionDocumentTests().session(source, editing: true)
            #expect(model.isReadable && model.mode != .hideAllGuessAll)
            #expect(model.field == source && !model.isDirty && !model.canUndo)
        }
        for source in sources.prefix(2) {
            let original = " \t" + source.replacingOccurrences(of: "<br>", with: "<BR/>\n") + " <br />\n"
            let stale = OcclusionDocumentTests().session(original, editing: true)
            let document = stale.document
            draw(stale)
            let edited = stale.field
            #expect(numbers(stale) == document.shapes.map { $0.data.number } + [1])
            #expect(try OcclusionCodec(field: edited).shapes.allSatisfy { $0.unknownProperties.isEmpty })
            stale.undo()
            #expect(stale.field == original && stale.document == document && !stale.isDirty)
            stale.redo()
            #expect(stale.field == edited)
            stale.undo()
            #expect(stale.field == original)
        }
    }

    @Test(arguments: [0, 7])
    func c0AndLabelMarkersStayOpaqueAcrossDrawingAndGuessAll(labelNumber: Int) throws {
        let zero = "{{c0::image-occlusion:rect:left=.1:top=.1:width=.001:height=.1:meguriGuessAll=1:oi=1}}"
        let label = "{{c\(labelNumber)::image-occlusion:text:left=.1:top=.1:text=label:meguriGuessAll=1:oi=1}}"
        let source = " \t" + [field([7]), zero, label].joined(separator: "<BR/>\n") + " <br />\n"
        let model = OcclusionDocumentTests().session(source, editing: true)
        let original = model.document
        let marker = OcclusionProperty(key: "meguriGuessAll", value: "1")
        #expect(model.isReadable && model.mode == .hideAllGuessOne)
        #expect(model.field == source && !model.isDirty && !model.canUndo)
        #expect(original.shapes.count == 3)
        #expect(original.shapes.dropFirst().allSatisfy { $0.data.unknownProperties == [marker] })

        draw(model)
        #expect(model.errorKey == nil && model.mode == .hideAllGuessOne && model.canUndo)
        #expect(numbers(model) == [7, 0, UInt16(labelNumber), 1])
        #expect(model.field.contains(zero) && model.field.contains(label))
        #expect(try OcclusionCodec(field: model.field).shapes.count == 4)
        model.undo()
        #expect(model.document == original && model.field == source && !model.isDirty && !model.canUndo)

        model.setMode(.hideAllGuessAll)
        #expect(model.errorKey == nil && model.mode == .hideAllGuessAll && model.canUndo)
        #expect(model.document.shapes == original.shapes)
        #expect(model.field.contains(zero) && model.field.contains(label))
        let encoded = try OcclusionCodec(field: model.field)
        #expect(encoded.shapes.count == 3)
        #expect(encoded.shapes.allSatisfy { $0.unknownProperties == [marker] })
        #expect(OcclusionDocumentTests().session(model.field, editing: true).mode == .hideAllGuessAll)
        model.undo()
        #expect(model.document == original && model.field == source && !model.isDirty && !model.canUndo)
    }

    @Test(arguments: ["width=.001:height=.1", "width=.2:height=.1:fill=transparent"])
    func ordinaryEditRefusesDroppedPartiallyMarkedImportedMasksAtomically(geometry: String) {
        let fragile = "{{c7::image-occlusion:rect:left=.1:top=.1:\(geometry):meguriGuessAll=1:oi=1}}"
        let source = field([7]) + "<BR/>\n" + fragile
        var writes: [String] = [], callbacks: [String] = []
        let model = MaskEditorSession(field: source, isEditing: true, write: { writes.append($0) })
        model.onWrite = { callbacks.append($0) }
        model.setReferenceSizeIfNeeded(imageSize: .init(width: 1000, height: 1000),
            area: .init(width: 1000, height: 1000), displayScale: 1)
        #expect(model.isReadable && model.mode == .hideAllGuessOne && model.document.shapes.count == 2)
        model.selectAll()
        let original = model.document, selected = model.selection
        draw(model)
        #expect(model.errorKey == "io.editor.unwritable")
        #expect(model.document == original && model.field == source && model.selection == selected)
        #expect(!model.isDirty && !model.canUndo && !model.canRedo)
        #expect(model.removedNumbers.isEmpty && model.retainedCardNotice == nil)
        #expect(writes.isEmpty && callbacks.isEmpty)
    }

    @Test(arguments: ["width=.001:height=.1", "width=.2:height=.1:fill=transparent"],
          [MaskCardMode.hideAllGuessOne, .hideOneGuessOne, .hideAllGuessAll])
    func modeTransitionsRefuseDroppedImportedMasksAtomically(geometry: String, startingMode: MaskCardMode) {
        let guessAll = startingMode == .hideAllGuessAll
        let marker = guessAll ? ":meguriGuessAll=1" : ""
        let oi = startingMode == .hideOneGuessOne ? "" : ":oi=1"
        let fragile = "{{c7::image-occlusion:rect:left=.1:top=.1:\(geometry)\(marker)\(oi)}}"
        // Keep another c7 so comparing sets would miss a lost shared mask.
        let source = field([7], hideAll: startingMode != .hideOneGuessOne, guessAll: guessAll) + "<BR/>\n" + fragile
        var writes: [String] = [], callbacks: [String] = []
        let model = MaskEditorSession(field: source, isEditing: true, write: { writes.append($0) })
        model.onWrite = { callbacks.append($0) }
        model.setReferenceSizeIfNeeded(imageSize: .init(width: 1000, height: 1000),
            area: .init(width: 1000, height: 1000), displayScale: 1)
        #expect(model.mode == startingMode && model.document.shapes.count == 2)
        draw(model); draw(model, ellipse: true)
        let future = model.document, futureField = model.field
        model.undo()
        model.selectAll()
        let original = model.document, selected = model.selection, before = model.field
        let priorWrites = writes, priorCallbacks = callbacks, dirty = model.isDirty
        let removed = model.removedNumbers, notice = model.retainedCardNotice
        #expect(model.canUndo && model.canRedo)
        let targets: [MaskCardMode] = guessAll ? [.hideAllGuessOne, .hideOneGuessOne] : [.hideAllGuessAll]
        for target in targets {
            model.setMode(target)
            #expect(model.errorKey == "io.editor.unwritable")
            #expect(model.document == original && model.field == before && model.selection == selected)
            #expect(model.canUndo && model.canRedo && model.isDirty == dirty)
            #expect(model.removedNumbers == removed && model.retainedCardNotice == notice)
            #expect(writes == priorWrites && callbacks == priorCallbacks)
        }
        model.redo()
        #expect(model.document == future && model.field == futureField && !model.canRedo)
        model.undo(); model.undo()
        #expect(model.field == source && !model.isDirty && !model.canUndo && model.canRedo)
    }

    @Test(arguments: [false, true])
    func historyTransitionsRestoreUntouchedTinySourceAndRewriteOnlySafeMasks(guessAll: Bool) {
        let source = " \t" + field([7], guessAll: guessAll)
            .replacingOccurrences(of: "width=.2", with: "width=.001") + "<BR/>\n"
        let model = OcclusionDocumentTests().session(source, editing: true)
        let original = model.document
        var next = original
        next.shapes[0].data.kind = .rect(width: 0.2, height: 0.1)
        next.mode = guessAll ? .hideAllGuessOne : .hideAllGuessAll
        var writes: [String] = []
        model.onWrite = { writes.append($0) }
        #expect(model.commit(next))
        let edited = model.field
        model.undo()
        #expect(model.document == original && model.field == source && !model.isDirty && model.canRedo)
        model.redo()
        #expect(model.document == next && model.field == edited && !model.canRedo && model.errorKey == nil)
        #expect(writes == [edited, source, edited])
        #expect(model.document.shapes[0].id == original.shapes[0].id)
        #expect(model.document.shapes[0].data.sourceIndex == original.shapes[0].data.sourceIndex)
    }

    @Test func exitingSingletonRemovesOnlyExactMarkerAndUndoRestoresSourceOrder() throws {
        let mask = field([7], guessAll: true).replacingOccurrences(of: ":oi=1", with: ":zz=q\\:r:meguriGuessAllExtra=1:oi=1")
        let zero = field([0]).replacingOccurrences(of: ":oi=1", with: ":meguriGuessAll=01:oi=1")
        let text = "{{c0::image-occlusion:text:left=.1:top=.1:text=label:zz=keep:oi=1}}"
        let source = " \t" + [mask, zero, text].joined(separator: "<BR/>\n")
        let model = OcclusionDocumentTests().session(source, editing: true)
        let original = model.document
        #expect(model.mode == .hideAllGuessAll && model.field == source && !model.isDirty)
        #expect(original.shapes[0].data.unknownProperties == [.init(key: "zz", value: "q:r"), .init(key: "meguriGuessAllExtra", value: "1")])
        model.setMode(.hideAllGuessOne)
        let exited = model.field
        #expect(exited != source && model.document.shapes == original.shapes)
        #expect(exited.contains(zero) && exited.contains(text))
        let encoded = try OcclusionCodec(field: exited)
        #expect(encoded.shapes.map(\.unknownProperties) == original.shapes.map { $0.data.unknownProperties })
        #expect(OcclusionDocumentTests().session(exited, editing: true).mode == .hideAllGuessOne)
        model.undo()
        #expect(model.document == original && model.field == source && !model.isDirty)
        model.redo()
        #expect(model.field == exited)
    }

    @Test func blankModeChoiceAppliesToEveryNewShapeAndRoundTripsWithOnlyEditorMarker() throws {
        let model = session()
        #expect(model.mode == .hideAllGuessOne)
        model.setMode(.hideAllGuessAll)
        #expect(model.field.isEmpty && model.canUndo)
        #expect(model.document.guessOneOrdinals == nil)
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
        #expect(encoded.shapes.dropLast().allSatisfy {
            $0.unknownProperties == [.init(key: "meguriGuessAll", value: "1")]
        })
        #expect(encoded.shapes.last?.unknownProperties.isEmpty == true)
        #expect(model.document.shapes.allSatisfy { $0.data.unknownProperties.isEmpty })
        let reopened = OcclusionDocumentTests().session(model.field, editing: true)
        #expect(reopened.mode == .hideAllGuessAll && !reopened.canUndo && !reopened.isDirty)
        #expect(reopened.field == model.field)
        draw(reopened)
        #expect(numbers(reopened) == [1, 1, 1, 1, 0, 1])
        model.setMode(.hideAllGuessOne)
        #expect(numbers(model) == [1, 2, 3, 4, 0] && model.errorKey == nil)
        #expect(try OcclusionCodec(field: model.field).shapes.allSatisfy { $0.unknownProperties.isEmpty })
    }

    @Test func reopenedSharedCardModeRoundTripIsCleanAndPreservesHistory() {
        let model = session([1, 1], editing: true, guessAll: true)
        let original = model.document, source = model.field
        #expect(model.mode == .hideAllGuessAll && original.guessOneOrdinals == nil && !model.isDirty)
        model.setMode(.hideAllGuessOne)
        let guessOne = model.document
        #expect(numbers(model) == [1, 2] && model.isDirty && model.canUndo)
        model.setMode(.hideAllGuessAll)
        let roundTripped = model.document
        #expect(model.field == source && !model.isDirty)
        #expect(roundTripped.shapes == original.shapes && roundTripped.mode == original.mode)
        #expect(roundTripped.guessOneOrdinals != nil && roundTripped != original)
        model.undo()
        #expect(model.document == guessOne && model.isDirty && model.canRedo)
        model.undo()
        #expect(model.document == original && model.field == source && !model.isDirty && !model.canUndo)
        model.redo()
        #expect(model.document == guessOne && model.isDirty)
        model.redo()
        #expect(model.document == roundTripped && model.field == source && !model.isDirty && !model.canRedo)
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
    func switchingBackRestoresOriginalOrdinalsAndAllocatesNewMasks(mode: MaskCardMode) throws {
        let model = session([4, 9])
        model.setMode(.hideAllGuessAll)
        draw(model)
        model.setMode(mode)
        #expect(numbers(model) == [4, 9, 1])
        #expect(model.mode == mode && model.hideAll == (mode == .hideAllGuessOne))
        #expect(try OcclusionCodec(field: model.field).shapes.map(\.number) == [4, 9, 1])
        model.undo()
        #expect(model.mode == .hideAllGuessAll && numbers(model) == [4, 4, 4])
        model.redo()
        #expect(model.mode == mode && numbers(model) == [4, 9, 1])
        draw(model)
        #expect(numbers(model) == [4, 9, 1, 2])
    }

    @Test func manualGroupsSurviveModeSwitchButExplicitUngroupExitsGuessAll() {
        let model = session([2, 2, 8])
        model.setMode(.hideAllGuessAll)
        draw(model)
        model.setMode(.hideAllGuessOne)
        #expect(numbers(model) == [2, 2, 8, 1])
        #expect(model.document.items.map(\.count) == [2, 1, 1])
        // A normal manual group still duplicates with a fresh shared number.
        model.select(model.document.shapes[0].id); model.duplicate()
        #expect(Array(numbers(model).suffix(2)) == [3, 3])
        model.setMode(.hideAllGuessAll)
        model.select(model.document.shapes[0].id)
        #expect(model.canUngroup)
        model.ungroup()
        #expect(model.mode == .hideAllGuessOne)
        #expect(numbers(model) == [2, 4, 8, 1, 3, 3], "Only the explicitly selected manual group splits")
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
        let shared = model.field
        model.group()
        model.group(including: [model.document.shapes[0].id])
        #expect(model.field == shared && numbers(model) == [0, 4, 4, 1])
        model.setMode(.hideAllGuessOne)
        #expect(numbers(model) == [0, 4, 9, 1])
        let reopened = OcclusionDocumentTests().session(field([0, 7, 7], guessAll: true) + "<br>{{c0::image-occlusion:text:left=.1:top=.1:text=label}}")
        #expect(reopened.mode == .hideAllGuessAll)
        for source in [field([7]), field([0, 7]), field([7, 7], hideAll: false)] {
            let single = OcclusionDocumentTests().session(source)
            #expect(single.mode != .hideAllGuessAll)
            draw(single)
            #expect(numbers(single).last == 1)
        }
    }

    @Test(arguments: [[4, 2, 2, 1], [9, 4, 9, 2, 4]], [MaskCardMode.hideAllGuessOne, .hideOneGuessOne])
    func exactOriginalNumbersSurviveGapsOrderManualGroupsAndHistory(original: [Int], mode: MaskCardMode) throws {
        let model = session(original)
        let shapes = model.document.shapes
        model.setMode(.hideAllGuessAll)
        let remembered = model.document
        #expect(remembered.guessOneOrdinals == Dictionary(uniqueKeysWithValues: shapes.map { ($0.id, $0.data.number) }))
        model.setMode(mode)
        #expect(numbers(model) == original.map { UInt16($0) })
        #expect(model.document.shapes.map(\.id) == shapes.map(\.id))
        #expect(model.document.shapes.map { $0.data.sourceIndex } == shapes.map { $0.data.sourceIndex })
        #expect(model.document.guessOneOrdinals == nil)
        #expect(try OcclusionCodec(field: model.field).shapes.map(\.number) == numbers(model))
        model.undo()
        #expect(model.document == remembered)
        model.redo()
        #expect(numbers(model) == original.map { UInt16($0) })
        model.setMode(.hideAllGuessAll)
        model.setMode(mode)
        #expect(numbers(model) == original.map { UInt16($0) })
    }

    @Test func survivingOriginalsReserveTheirNumbersBeforeAllocatingNewAndDuplicatedMasks() throws {
        let source = field([4, 2, 2, 1, 0]) + "<br>{{c3::image-occlusion:text:left=.1:top=.1:text=label:scale=1:oi=1}}"
        let model = OcclusionDocumentTests().session(source)
        let original = model.document.shapes
        model.setMode(.hideAllGuessAll)
        model.select(original[0].id); model.deleteSelection()
        model.select(original[1].id); model.duplicate()
        draw(model)
        #expect(Set(model.document.shapes.map(\.id)).count == model.document.shapes.count)
        #expect(model.document.shapes.suffix(2).allSatisfy { $0.data.sourceIndex == nil })
        model.setMode(.hideAllGuessOne)
        #expect(numbers(model) == [2, 2, 1, 0, 3, 4, 5], "Surviving groups and text reserve their original numbers")
        #expect(model.document.shapes[3].data == original[4].data)
        #expect(model.document.shapes[4].data == original[5].data)
        #expect(try OcclusionCodec(field: model.field).shapes.map(\.number) == numbers(model))
    }

    @Test(arguments: [MaskCardMode.hideAllGuessOne, .hideOneGuessOne])
    func reopenedNotesWithoutOriginalMapUseCodecUngroup(mode: MaskCardMode) throws {
        let source = field([0, 4, 4, 4], guessAll: true) + "<br>{{c1::image-occlusion:text:left=.1:top=.1:text=label:scale=1:oi=1}}"
        let model = OcclusionDocumentTests().session(source)
        #expect(model.mode == .hideAllGuessAll && model.document.guessOneOrdinals == nil)
        model.setMode(mode)
        #expect(numbers(model) == [0, 4, 2, 3, 1])
        let encoded = try OcclusionCodec(field: model.field)
        let expectedHideAll = mode == .hideAllGuessOne
        #expect(encoded.shapes.map(\.number) == (expectedHideAll ? [0, 4, 2, 3, 1] : [0, 4, 2, 3, 0]))
        #expect(encoded.hideAll == expectedHideAll)
    }

    @Test(arguments: [MaskCardMode.hideAllGuessOne, .hideOneGuessOne])
    func inheritedGuessAllWithOneRemainingNumberedMaskSwitchesNormally(mode: MaskCardMode) throws {
        let model = session([0, 7, 7], editing: true, guessAll: true)
        model.select(model.document.shapes[2].id)
        model.deleteSelection()
        let singleton = model.document
        #expect(model.mode == .hideAllGuessAll && singleton.guessOneOrdinals == nil)
        #expect(numbers(model) == [0, 7] && !model.canUngroup)
        let reopened = OcclusionDocumentTests().session(model.field, editing: true)
        #expect(reopened.mode == .hideAllGuessAll)
        draw(reopened)
        #expect(numbers(reopened) == [0, 7, 7])
        model.setMode(mode)
        #expect(model.mode == mode && numbers(model) == [0, 7] && model.errorKey == nil)
        let encoded = try OcclusionCodec(field: model.field)
        #expect(encoded.shapes.map(\.number) == [0, 7] && encoded.hideAll == (mode == .hideAllGuessOne))
        #expect(encoded.shapes.allSatisfy { $0.unknownProperties.isEmpty })
        let switched = model.document
        model.undo()
        #expect(model.document == singleton)
        #expect(try OcclusionCodec(field: model.field).shapes[1].unknownProperties == [.init(key: "meguriGuessAll", value: "1")])
        model.redo()
        #expect(model.document == switched)
        #expect(try OcclusionCodec(field: model.field).shapes.allSatisfy { $0.unknownProperties.isEmpty })
    }

    @Test func explicitUngroupOfOriginalSingletonRestoresOtherManualGroups() {
        let model = session([4, 2, 2, 1])
        let singleton = model.document.shapes[0].id
        model.setMode(.hideAllGuessAll)
        model.select(singleton)
        model.ungroup()
        #expect(model.mode == .hideAllGuessOne && numbers(model) == [4, 2, 2, 1])
    }

    @Test func oneNumberedMaskCannotUngroupAndDuplicateKeepsC0AndTextIndependent() {
        let model = session([0, 7])
        model.addLabel(at: .init(x: 800, y: 800))
        model.setMode(.hideAllGuessAll)
        model.selectAll()
        #expect(!model.canUngroup && !model.canGroup)
        #expect(model.ungroupableItemIDs.isEmpty)
        let before = model.document
        model.ungroup()
        #expect(model.document == before)
        model.duplicate()
        #expect(numbers(model) == [0, 7, 0, 0, 7, 0])
        #expect(Set(model.document.shapes.map(\.id)).count == 6)
        model.setMode(.hideAllGuessOne)
        #expect(numbers(model) == [0, 7, 0, 0, 1, 0])
    }

    @Test func sharedCardHasIndependentAccessibleMasksAndCardSelectionIncludesAll() {
        let model = session([6, 6], guessAll: true)
        let viewport = CanvasViewport(reference: model.referenceSize, area: model.referenceSize)
        let items = model.document.accessibilityItems(in: viewport)
        #expect(items.count == 2 && Set(items.map(\.identifier)).count == 2)
        #expect(items.allSatisfy { $0.ids.count == 1 })
        #expect(model.ungroupableItemIDs == Set(items.map { $0.first.id }))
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

    @Test func foreignGuessAllValueRefusesEnablingButAllowsNormalModeWrites() throws {
        let source = field([4]) + "<br>" + field([9]).replacingOccurrences(of: ":oi=1", with: ":meguriGuessAll=01:oi=1")
        let model = OcclusionDocumentTests().session(source, editing: true)
        #expect(model.isReadable && model.mode == .hideAllGuessOne)
        model.select(model.document.shapes[1].id)
        let original = model.document, selected = model.selection
        var writes = 0
        model.onWrite = { _ in writes += 1 }
        model.setMode(.hideAllGuessAll)
        #expect(model.errorKey == "io.editor.unwritable")
        #expect(model.document == original && model.selection == selected && model.field == source)
        #expect(writes == 0 && !model.isDirty && !model.canUndo && !model.canRedo)
        #expect(model.removedNumbers.isEmpty && model.retainedCardNotice == nil)
        model.setMode(.hideOneGuessOne)
        let saved = model.field
        #expect(model.mode == .hideOneGuessOne && numbers(model) == [4, 9] && writes == 1)
        #expect(model.errorKey == nil && model.canUndo && !model.canRedo)
        #expect(model.document.shapes == original.shapes && model.selection == selected)
        let encoded = try OcclusionCodec(field: saved)
        #expect(!encoded.hideAll && encoded.shapes[0].unknownProperties.isEmpty)
        #expect(encoded.shapes[1].unknownProperties == [.init(key: "meguriGuessAll", value: "01")])
        model.undo()
        #expect(model.document == original && model.field == source && !model.isDirty && model.canRedo)
        model.redo()
        #expect(model.field == saved && writes == 3 && model.errorKey == nil)
    }

    @Test func regroupingKeepsUnknownPropertiesAndUndoRestoresOriginalBytes() throws {
        let source = OcclusionDocumentTests().rect1 + " \t<br/>" + OcclusionDocumentTests().protected
        let model = OcclusionDocumentTests().session(source)
        let unknown = model.document.shapes[1].data.unknownProperties
        model.setMode(.hideAllGuessAll)
        #expect(numbers(model) == [1, 1])
        #expect(model.document.shapes[1].data.sourceIndex == 1)
        #expect(model.document.shapes[1].data.unknownProperties == unknown)
        #expect(try OcclusionCodec(field: model.field).shapes[1].unknownProperties == unknown + [.init(key: "meguriGuessAll", value: "1")])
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
