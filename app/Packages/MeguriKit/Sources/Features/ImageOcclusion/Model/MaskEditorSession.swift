import CoreBridge
import CoreGraphics
import Foundation
import Observation

public enum MaskEditorTool: String, CaseIterable, Identifiable {
    case select, rectangle, ellipse, polygon, text, fill
    public var id: Self { self }
    var key: String { "io.tool.\(rawValue)" }
    var symbol: String {
        switch self {
        case .select: "cursorarrow"
        case .rectangle: "rectangle"
        case .ellipse: "oval"
        case .polygon: "pentagon"
        case .text: "textformat"
        case .fill: "paintpalette"
        }
    }
}

enum MaskAlignment: String, CaseIterable {
    case left, center, right, top, middle, bottom
    var key: String { "io.command.align" + rawValue.prefix(1).uppercased() + rawValue.dropFirst() }
}

/// Retain this above layout switches when the host removes the canvas for fields.
/// The four-argument MaskEditorView owns one for its own mounted lifetime; the
/// session initializer lets the note workflow retain precisely that same state.
@MainActor @Observable public final class MaskEditorSession {
    private static let guessAllProperty = OcclusionProperty(key: "meguriGuessAll", value: "1")
    var document = OcclusionDocument()
    var preview: OcclusionDocument?
    var selection: Set<UUID> = []
    var polygon: [CGPoint] = []
    public var tool: MaskEditorTool {
        didSet {
            guard tool != oldValue else { return }
            polygon = []; inputRevision += 1
        }
    }
    public private(set) var field: String
    public private(set) var errorKey: String?
    public private(set) var isReadable = false
    public private(set) var readingError: String?
    public private(set) var imageRevision = 0
    private(set) var inputRevision = 0
    public private(set) var removedNumbers: Set<UInt16> = []
    public var retainedCardNotice: UInt16?
    private var showedRetainedCardNotice = false
    private let isEditing: Bool
    public private(set) var referenceSize = CGSize.zero
    var onWrite: ((String) -> Void)?
    private let acceptsWrite: (MaskEditorSession) -> Bool
    private let writeField: ((String) -> Void)?
    var hasIndependentWriter: Bool { writeField != nil }
    private var codec: OcclusionCodec?
    private var sourceHasStaleGuessAllMarkers = false
    private var initial = OcclusionDocument()
    private var history: [OcclusionDocument] = []
    private var historyIndex = 0

    public var isDirty: Bool { document.mode != initial.mode || document.shapes != initial.shapes }
    public var hideAll: Bool { document.hideAll }
    public var mode: MaskCardMode { document.mode }
    public var canUndo: Bool { !polygon.isEmpty || historyIndex > 0 }
    public var canRedo: Bool { historyIndex + 1 < history.count }
    var canGroup: Bool {
        guard mode != .hideAllGuessAll else { return false }
        return Set(document.shapes.filter { selection.contains($0.id) && !$0.isLabel }.map { $0.data.number }).count > 1
    }
    var canUngroup: Bool {
        !selection.isDisjoint(with: ungroupableItemIDs)
    }
    /// Compute once for each canvas action list, then test each item's first ID.
    var ungroupableItemIDs: Set<UUID> {
        if mode == .hideAllGuessAll {
            let masks = document.shapes.filter { !$0.isLabel && $0.data.number > 0 }
            return masks.count > 1 ? Set(masks.map(\.id)) : []
        }
        return Set(document.items.filter { $0.count > 1 }.map { $0[0] })
    }
    var displayed: OcclusionDocument { preview ?? document }

    /// A retained host can own the writer independently of canvas appearance.
    /// Admission is checked before changing the document, field or history.
    public init(field: String, isEditing: Bool, startingHideAll: Bool = true, startingMode: MaskCardMode? = nil,
                acceptsWrite: @escaping (MaskEditorSession) -> Bool = { _ in true },
                write: ((String) -> Void)? = nil) {
        self.isEditing = isEditing
        self.field = field
        self.acceptsWrite = acceptsWrite
        writeField = write
        tool = isEditing ? .select : .rectangle
        load(field, isEditing: isEditing, startingMode: startingMode ?? (startingHideAll ? .hideAllGuessOne : .hideOneGuessOne))
    }

    /// Host changes (including field editing and collection undo) replace the
    /// source and clear the local history. Our own binding echo is ignored.
    public func receive(_ value: String, isEditing: Bool) {
        guard value != field else { return }
        inputRevision += 1
        load(value, isEditing: isEditing)
    }

    private func load(_ value: String, isEditing: Bool, startingMode: MaskCardMode = .hideAllGuessOne) {
        field = value; preview = nil; polygon = []; selection = []; errorKey = nil; readingError = nil
        sourceHasStaleGuessAllMarkers = false
        do {
            let codec = try OcclusionCodec(field: value)
            self.codec = codec
            var shapes = codec.shapes.map { OcclusionShape($0) }
            let masks = shapes.filter { !$0.isLabel && $0.data.number > 0 }
            let mode: MaskCardMode
            if value.isEmpty && !isEditing { mode = startingMode }
            else if !codec.hideAll { mode = .hideOneGuessOne }
            else if !masks.isEmpty && Set(masks.map { $0.data.number }).count == 1 &&
                masks.allSatisfy({ $0.data.unknownProperties.contains(Self.guessAllProperty) }) { mode = .hideAllGuessAll }
            else { mode = .hideAllGuessOne }
            sourceHasStaleGuessAllMarkers = mode != .hideAllGuessAll && masks.contains {
                $0.data.unknownProperties.contains(Self.guessAllProperty)
            }
            // Editor metadata stays at the codec boundary, outside shape history.
            for i in shapes.indices where !shapes[i].isLabel && shapes[i].data.number > 0 {
                shapes[i].data.unknownProperties.removeAll { $0 == Self.guessAllProperty }
            }
            document = .init(shapes: shapes, mode: mode)
            isReadable = true
        } catch {
            codec = nil; document = .init(); isReadable = false
            readingError = String(describing: error)
            errorKey = "io.editor.unreadable.generic"
        }
        initial = document; history = [document]; historyIndex = 0
    }

    public func setReferenceSizeIfNeeded(imageSize: CGSize, area: CGSize, displayScale: Double) {
        guard referenceSize == .zero else { return }
        referenceSize = Self.referenceSize(imageSize: imageSize, area: area, displayScale: displayScale)
    }

    /// O8 keeps the current document and tool, including source indexes. The
    /// canvas establishes its new reference size on the next layout update.
    public func resetForImageChange() {
        referenceSize = .zero; preview = nil; polygon = []; selection = []
        history = [document]; historyIndex = 0
        imageRevision += 1
        inputRevision += 1
    }

    public static func referenceSize(imageSize: CGSize, area: CGSize, displayScale: Double) -> CGSize {
        guard imageSize.width > 0, imageSize.height > 0, area.width > 0, area.height > 0,
              imageSize.width.isFinite, imageSize.height.isFinite, area.width.isFinite, area.height.isFinite,
              displayScale.isFinite, displayScale > 0 else { return .zero }
        let fit = min(area.width / imageSize.width, area.height / imageSize.height)
        var width = imageSize.width * fit * displayScale, height = imageSize.height * fit * displayScale
        let reduction = min(1, sqrt(16_777_216 / (width * height)))
        // A very thin image still needs a pixel on each axis: zero makes
        // reference-coordinate fractions undefined. Keep M1's area budget
        // even when raising the short axis to one pixel.
        width = min(16_777_216, max(1, floor(width * reduction)))
        height = min(16_777_216, max(1, floor(height * reduction)))
        return .init(width: width / displayScale, height: height / displayScale)
    }

    @discardableResult func commit(_ value: OcclusionDocument, removingNumbers: Bool = false) -> Bool {
        preview = nil
        guard isReadable, value != document, acceptsWrite(self) else { return false }
        guard let output = write(value) else { return false }
        history = Array(history.prefix(historyIndex + 1)); history.append(value); historyIndex += 1
        let removed = removingNumbers ? numberedMasks(in: document).subtracting(numberedMasks(in: value)) : []
        document = value
        normalizeSelection()
        publish(output)
        removedNumbers.formUnion(removed)
        if isEditing, !showedRetainedCardNotice, let number = removed.min() {
            showedRetainedCardNotice = true
            retainedCardNotice = min(number, 500)
        }
        return true
    }

    private func numberedMasks(in value: OcclusionDocument) -> Set<UInt16> {
        Set(value.shapes.filter { !$0.isLabel && $0.data.number > 0 }.map { $0.data.number })
    }

    private func write(_ value: OcclusionDocument) -> String? {
        guard let codec else { return nil }
        do {
            // History omits editor metadata; the original reading retains stale markers too.
            // Empty Add drafts must still use their chosen hide mode.
            let restoresSource = !initial.shapes.isEmpty && value.mode == initial.mode && value.shapes == initial.shapes
            let guessAll = value.mode == .hideAllGuessAll && numberedMasks(in: value).count == 1
            if !restoresSource && guessAll && value.shapes.contains(where: { shape in
                !shape.isLabel && shape.data.number > 0 && shape.data.unknownProperties.contains {
                    $0.key == Self.guessAllProperty.key && $0 != Self.guessAllProperty
                }
            }) {
                errorKey = "io.editor.unwritable"
                return nil
            }
            let shapes = value.shapes.map { shape in
                var data = shape.data
                if !shape.isLabel && data.number > 0 {
                    data.unknownProperties.removeAll { $0 == Self.guessAllProperty }
                }
                if guessAll && !shape.isLabel && data.number > 0 {
                    // Retain the original property order so undo can reuse source bytes.
                    let position = data.sourceIndex.flatMap { index in
                        codec.shapes.indices.contains(Int(index))
                            ? codec.shapes[Int(index)].unknownProperties.firstIndex(of: Self.guessAllProperty) : nil
                    } ?? data.unknownProperties.count
                    data.unknownProperties.insert(Self.guessAllProperty, at: min(position, data.unknownProperties.count))
                }
                return data
            }
            let output = try codec.write(shapes: restoresSource ? codec.shapes : shapes,
                                         hideAll: restoresSource ? codec.hideAll : value.hideAll,
                                         width: referenceSize.width, height: referenceSize.height)
            if sourceHasStaleGuessAllMarkers || (document.mode == .hideAllGuessAll) != (value.mode == .hideAllGuessAll) {
                // Marker changes can force otherwise untouched masks through F11's drop rules.
                // Parse only to validate marker rewrites, never as the new editing source.
                let emitted = try OcclusionCodec(field: output).shapes.compactMap { shape -> UInt16? in
                    if case .text = shape.kind { return nil }
                    return shape.number > 0 ? shape.number : nil
                }.sorted()
                let intended = value.shapes.filter { !$0.isLabel && $0.data.number > 0 }.map { $0.data.number }.sorted()
                guard emitted == intended else { errorKey = "io.editor.unwritable"; return nil }
            }
            return output
        } catch { errorKey = "io.editor.unwritable"; return nil }
    }

    private func publish(_ output: String) {
        errorKey = nil; field = output
        // Even an empty label can change the document without changing output.
        if let writeField { writeField(output) }
        else { onWrite?(output) }
    }

    public func undo() {
        if !polygon.isEmpty { polygon = []; return }
        restore(historyIndex - 1)
    }
    public func redo() { polygon = []; restore(historyIndex + 1) }
    private func restore(_ index: Int) {
        guard history.indices.contains(index), index != historyIndex, acceptsWrite(self),
              let output = write(history[index]) else { return }
        historyIndex = index; document = history[index]; preview = nil
        normalizeSelection(); publish(output)
    }

    // Keep the Bool entry point for existing callers choosing either Guess One mode.
    func setMode(_ hideAll: Bool) { setMode(hideAll ? .hideAllGuessOne : .hideOneGuessOne) }

    public func setMode(_ mode: MaskCardMode) {
        changeMode(mode)
    }

    private func changeMode(_ mode: MaskCardMode, ungrouping: Set<UUID> = []) {
        guard mode != document.mode, let codec else { return }
        do {
            var next = document
            if mode == .hideAllGuessAll {
                let ordinals: [UUID: UInt16] = Dictionary(uniqueKeysWithValues: document.shapes.compactMap {
                    !$0.isLabel && $0.data.number > 0 ? ($0.id, $0.data.number) : nil
                })
                next.guessOneOrdinals = ordinals.isEmpty ? nil : ordinals
                let selected = next.shapes.indices.filter {
                    !next.shapes[$0].isLabel && next.shapes[$0].data.number > 0
                }.map { UInt32($0) }
                let data = try codec.numbers(shapes: next.shapes.map(\.data), action: .group(selected: selected))
                for i in data.indices { next.shapes[i].data = data[i] }
            } else if document.mode == .hideAllGuessAll {
                if let ordinals = next.guessOneOrdinals {
                    var fresh: [Int] = []
                    var ungroupNumbers: Set<UInt16> = []
                    var originalCounts: [UInt16: Int] = [:]
                    for i in next.shapes.indices where !next.shapes[i].isLabel && next.shapes[i].data.number > 0 {
                        if let number = ordinals[next.shapes[i].id] {
                            next.shapes[i].data.number = number
                            originalCounts[number, default: 0] += 1
                            if ungrouping.contains(next.shapes[i].id) { ungroupNumbers.insert(number) }
                        } else {
                            // Reserve all surviving original ordinals before allocating new ones.
                            next.shapes[i].data.number = 0
                            fresh.append(i)
                        }
                    }
                    var data = next.shapes.map(\.data)
                    for i in fresh { data[i].number = try codec.allocate(shapes: data) }
                    for number in ungroupNumbers.sorted() where originalCounts[number, default: 0] > 1 {
                        data = try codec.numbers(shapes: data, action: .ungroup(number: number))
                    }
                    for i in data.indices { next.shapes[i].data = data[i] }
                } else if let number = numberedMasks(in: next).first,
                          next.shapes.filter({ !$0.isLabel && $0.data.number == number }).count > 1 {
                    let data = try codec.numbers(shapes: next.shapes.map(\.data), action: .ungroup(number: number))
                    for i in data.indices { next.shapes[i].data = data[i] }
                }
                next.guessOneOrdinals = nil
            }
            next.mode = mode
            commit(next, removingNumbers: true)
        } catch { errorKey = "io.editor.unwritable" }
    }

    private func normalizeSelection() {
        selection.formIntersection(Set(document.shapes.map(\.id)))
        guard mode != .hideAllGuessAll else { return }
        let numbers = Set(document.shapes.filter {
            selection.contains($0.id) && !$0.isLabel && $0.data.number > 0
        }.map { $0.data.number })
        selection.formUnion(document.shapes.filter {
            !$0.isLabel && $0.data.number > 0 && numbers.contains($0.data.number)
        }.map(\.id))
    }

    private func newMaskNumber() throws -> UInt16 {
        if mode == .hideAllGuessAll,
           let mask = document.shapes.first(where: { !$0.isLabel && $0.data.number > 0 }) { return mask.data.number }
        guard let codec else { throw CocoaError(.coderInvalidValue) }
        return try codec.allocate(shapes: document.shapes.map(\.data))
    }
    func select(_ id: UUID, extending: Bool = false) {
        let item = Set(document.item(containing: id))
        if extending {
            if item.isSubset(of: selection) { selection.subtract(item) } else { selection.formUnion(item) }
        } else if !item.isSubset(of: selection) { selection = item }
    }
    func selectAll() { selection = Set(document.shapes.map(\.id)) }
    /// The card of mask number `number`: every numbered mask with that number,
    /// a group included. An unknown number leaves the selection as it is.
    public func select(number: Int) {
        guard number > 0 else { return }
        let masks = document.shapes.filter { !$0.isLabel && Int($0.data.number) == number }
        guard !masks.isEmpty else { return }
        selection = Set(masks.map(\.id))
    }
    /// The one card number the selection's masks share; nil when nothing is
    /// selected, a label is selected or the masks make different cards.
    public var selectedNumber: Int? {
        let selected = document.shapes.filter { selection.contains($0.id) }
        guard !selected.isEmpty, !selected.contains(where: \.isLabel) else { return nil }
        let numbers = Set(selected.map(\.data.number))
        guard numbers.count == 1, let number = numbers.first, number > 0 else { return nil }
        return Int(number)
    }

    func canGroup(including ids: [UUID]) -> Bool {
        guard mode != .hideAllGuessAll,
              document.shapes.contains(where: { ids.contains($0.id) && !$0.isLabel }) else { return false }
        let included = selection.union(ids)
        return Set(document.shapes.filter { included.contains($0.id) && !$0.isLabel }.map { $0.data.number }).count > 1
    }
    func group(including ids: [UUID]) {
        guard canGroup(including: ids) else { return }
        selection.formUnion(ids)
        group()
    }

    /// Each native step is a completed five-degree rotation. A polygon stores
    /// its rotation in its vertices, so this is a delta, never an absolute angle.
    func rotateStep(increment: Bool) {
        commit(rotated(degrees: increment ? 5 : -5, finishing: true))
    }

    // Preview allocation uses the same codec rule without publishing an error
    // before release. Failure still follows addBox's ordinary error path.
    func boxPreviewNumber() -> UInt16? {
        guard codec != nil else { return nil }
        return try? newMaskNumber()
    }

    func addBox(from start: CGPoint, to end: CGPoint, ellipse: Bool = false, previewNumber: UInt16? = nil) {
        guard inside(start), codec != nil else { return }
        let box = CGRect(x: min(start.x, end.x), y: min(start.y, end.y),
                         width: abs(end.x - start.x), height: abs(end.y - start.y))
        guard box.width >= 5, box.height >= 5 else { return }
        do {
            let number = try previewNumber ?? newMaskNumber()
            let width = box.width / referenceSize.width, height = box.height / referenceSize.height
            add(.init(number: number, left: box.minX / referenceSize.width, top: box.minY / referenceSize.height,
                      kind: ellipse ? .ellipse(rx: width / 2, ry: height / 2) : .rect(width: width, height: height)))
        } catch { errorKey = "io.editor.unwritable" }
    }
    func add(_ data: OcclusionShapeData) {
        var shape = OcclusionShape(data)
        if mode == .hideAllGuessAll, data.number > 0,
           !shape.isLabel, let mask = document.shapes.first(where: { !$0.isLabel && $0.data.number > 0 }) {
            shape.data.number = mask.data.number
        }
        var next = document; next.shapes.append(shape)
        if commit(next) { selection = [shape.id] }
    }
    func addPolygonPoint(_ point: CGPoint, closingDistance: Double) {
        guard inside(point) else { return }
        if let first = polygon.first, hypot(point.x - first.x, point.y - first.y) <= closingDistance {
            closePolygon(); return
        }
        polygon.append(point)
    }
    func closePolygon() {
        let points = polygon
        polygon = []
        guard points.count >= 3, codec != nil,
              let minX = points.map(\.x).min(), let maxX = points.map(\.x).max(),
              let minY = points.map(\.y).min(), let maxY = points.map(\.y).max(),
              maxX - minX > 5, maxY - minY > 5 else { return }
        do {
            let number = try newMaskNumber()
            add(.init(number: number, left: minX / referenceSize.width, top: minY / referenceSize.height,
                      kind: .polygon(points: points.map { .init(x: $0.x / referenceSize.width, y: $0.y / referenceSize.height) })))
        } catch { errorKey = "io.editor.unwritable" }
    }
    func addLabel(at point: CGPoint) {
        guard inside(point) else { return }
        add(.init(number: 0, left: point.x / referenceSize.width, top: point.y / referenceSize.height,
                  kind: .text(text: "text", scale: 1, fs: 40 / referenceSize.height)))
        tool = .select
    }
    func editLabel(_ id: UUID, text: String) {
        guard !text.contains("}}") else { errorKey = "io.label.braces"; return }
        var next = document
        guard let i = next.shapes.firstIndex(where: { $0.id == id }),
              case let .text(_, scale, fs) = next.shapes[i].data.kind else { return }
        next.shapes[i].data.kind = .text(text: text, scale: scale, fs: fs); commit(next)
    }
    func rejectLabelBraces() { errorKey = "io.label.braces" }
    func deleteSelection() {
        var next = document; next.shapes.removeAll { selection.contains($0.id) }; commit(next, removingNumbers: true)
    }
    func fill(_ id: UUID, color: String) {
        var next = document
        guard let i = next.shapes.firstIndex(where: { $0.id == id }) else { return }
        let fallback = next.shapes[i].isLabel ? MaskAppearance.labelFill : MaskAppearance.defaultFill
        guard (next.shapes[i].data.fill ?? fallback).lowercased() != color else { return }
        next.shapes[i].data.fill = color == fallback ? nil : color; commit(next)
    }
    func duplicate() {
        guard let codec, !selection.isEmpty else { return }
        do {
            let indices = document.shapes.indices.filter { selection.contains(document.shapes[$0].id) }.map { UInt32($0) }
            var copies = try codec.numbers(shapes: document.shapes.map(\.data), action: .duplicate(selected: indices))
                .map { OcclusionShape($0) }
            let shared = mode == .hideAllGuessAll ? try newMaskNumber() : nil
            for i in copies.indices {
                if !copies[i].isLabel, let shared {
                    let source = document.shapes[Int(indices[i])]
                    copies[i].data.number = source.data.number == 0 ? 0 : shared
                }
                copies[i].move(dx: 10 / referenceSize.width, dy: 10 / referenceSize.height)
            }
            var next = document; next.shapes += copies
            if commit(next) { selection = Set(copies.map(\.id)) }
        } catch { errorKey = "io.editor.unwritable" }
    }
    func group() {
        guard canGroup else { return }
        numberChange(.group(selected: document.shapes.indices.filter { selection.contains(document.shapes[$0].id) }.map { UInt32($0) }))
    }
    func ungroup() {
        guard let codec, canUngroup else { return }
        if mode == .hideAllGuessAll {
            changeMode(.hideAllGuessOne, ungrouping: selection)
            return
        }
        do {
            var next = document
            let numbers = document.items.filter { $0.count > 1 && selection.contains($0[0]) }.compactMap { ids in
                document.shapes.first { $0.id == ids[0] }?.data.number
            }
            for number in numbers {
                let data = try codec.numbers(shapes: next.shapes.map(\.data), action: .ungroup(number: number))
                for i in data.indices { next.shapes[i].data = data[i] }
            }
            commit(next)
        } catch { errorKey = "io.editor.unwritable" }
    }
    private func numberChange(_ action: OcclusionNumberAction) {
        guard let codec else { return }
        do {
            let data = try codec.numbers(shapes: document.shapes.map(\.data), action: action)
            var next = document
            for i in data.indices { next.shapes[i].data = data[i] }
            commit(next, removingNumbers: true)
        } catch { errorKey = "io.editor.unwritable" }
    }

    func inside(_ p: CGPoint) -> Bool {
        p.x >= 0 && p.y >= 0 && p.x <= referenceSize.width && p.y <= referenceSize.height
    }

    func moved(dx: Double, dy: Double, finishing: Bool) -> OcclusionDocument {
        var next = document
        for item in document.items where selection.contains(item[0]) {
            let ids = Set(item)
            guard let box = document.bounds(of: ids, in: referenceSize) else { continue }
            var x = dx, y = dy
            if box.width <= referenceSize.width { x = min(max(x, -box.minX), referenceSize.width + 5 - box.maxX) }
            if box.height <= referenceSize.height { y = min(max(y, -box.minY), referenceSize.height + 5 - box.maxY) }
            for i in next.shapes.indices where ids.contains(next.shapes[i].id) {
                next.shapes[i].move(dx: x / referenceSize.width, dy: y / referenceSize.height)
            }
        }
        if finishing { bringBack(&next) }
        return next
    }

    func bringBack(_ next: inout OcclusionDocument) {
        for item in next.items where selection.contains(item[0]) {
            let ids = Set(item)
            guard let box = next.bounds(of: ids, in: referenceSize) else { continue }
            let dx = box.minX < 0 ? -box.minX : (box.minX > referenceSize.width ? referenceSize.width - box.maxX : 0)
            let dy = box.minY < 0 ? -box.minY : (box.minY > referenceSize.height ? referenceSize.height - box.maxY : 0)
            for i in next.shapes.indices where ids.contains(next.shapes[i].id) {
                next.shapes[i].move(dx: dx / referenceSize.width, dy: dy / referenceSize.height)
            }
        }
    }

    func align(_ alignment: MaskAlignment) {
        let items = document.items.filter { selection.contains($0[0]) }
        guard !items.isEmpty, let all = document.bounds(of: selection, in: referenceSize) else { return }
        let target = items.count == 1 ? CGRect(origin: .zero, size: referenceSize) : all
        var next = document
        for item in items {
            guard let box = document.bounds(of: Set(item), in: referenceSize) else { continue }
            var dx = 0.0, dy = 0.0
            switch alignment {
            case .left: dx = target.minX - box.minX
            case .center: dx = target.midX - box.midX
            case .right: dx = target.maxX - box.maxX
            case .top: dy = target.minY - box.minY
            case .middle: dy = target.midY - box.midY
            case .bottom: dy = target.maxY - box.maxY
            }
            for i in next.shapes.indices where item.contains(next.shapes[i].id) {
                next.shapes[i].move(dx: dx / referenceSize.width, dy: dy / referenceSize.height)
            }
        }
        commit(next)
    }
}
