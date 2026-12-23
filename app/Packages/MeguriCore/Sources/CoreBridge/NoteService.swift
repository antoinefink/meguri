import Foundation
import Instrumentation
internal import MeguriCoreBindings

public struct AddNoteRequest: Sendable, Hashable {
    public let notetypeId: Int64
    public let fields: [String]
    public let tags: [String]
    public let deckId: Int64
    public let guid: String?
    public let updateAddDefaults: Bool
    public init(notetypeId: Int64, fields: [String], tags: [String], deckId: Int64, guid: String?, updateAddDefaults: Bool) {
        self.notetypeId = notetypeId
        self.fields = fields
        self.tags = tags
        self.deckId = deckId
        self.guid = guid
        self.updateAddDefaults = updateAddDefaults
    }
    init(_ value: MeguriCoreBindings.AddNoteRequest) {
        notetypeId = value.notetypeId
        fields = value.fields
        tags = value.tags
        deckId = value.deckId
        guid = value.guid
        updateAddDefaults = value.updateAddDefaults
    }
    var raw: MeguriCoreBindings.AddNoteRequest { .init(notetypeId: notetypeId, fields: fields, tags: tags, deckId: deckId, guid: guid, updateAddDefaults: updateAddDefaults) }
}

/// Capture the draft's generation and the note type used for its final field
/// check before presenting cloze consent. On refusal keep the flushed draft;
/// refresh/reselect under D5 and require another user Add. Never auto-retry.
public struct AddScreenNoteRequest: Sendable, Hashable {
    public let expectedGeneration: UInt64
    public let notetype: NotetypeRecord
    public let fields: [String]
    public let tags: [String]
    public let deckId: Int64

    public init(expectedGeneration: UInt64, notetype: NotetypeRecord, fields: [String], tags: [String], deckId: Int64) {
        self.expectedGeneration = expectedGeneration
        self.notetype = notetype
        self.fields = fields
        self.tags = tags
        self.deckId = deckId
    }

    var raw: MeguriCoreBindings.AddScreenNoteRequest {
        .init(expectedGeneration: expectedGeneration, notetypeId: notetype.id, kind: notetype.kind,
              fieldLayout: notetype.fields.map { .init(ord: $0.ord, id: $0.id, name: $0.name) },
              notetypeBase: Data(notetype.base), fields: fields, tags: tags, deckId: deckId)
    }
}

public struct UpdateNoteRequest: Sendable, Hashable {
    public let id: Int64
    public let fields: [String]
    public let tags: [String]
    public init(id: Int64, fields: [String], tags: [String]) {
        self.id = id
        self.fields = fields
        self.tags = tags
    }
    init(_ value: MeguriCoreBindings.UpdateNoteRequest) {
        id = value.id
        fields = value.fields
        tags = value.tags
    }
    var raw: MeguriCoreBindings.UpdateNoteRequest { .init(id: id, fields: fields, tags: tags) }
}

/// `editor/field-html` S2: the note type and field layout as the editor
/// loaded them, the (ordinal, value) pairs it changed and the whole tag list
/// only when it changed. Core refuses with `noteNotFound`, `stale` or
/// `invalidArgument` and then writes nothing.
public struct NoteFieldPatch: Sendable, Hashable {
    public let id: Int64
    public let notetype: NotetypeRecord
    public let fields: [Int: String]
    public let tags: [String]?
    /// The generation the editor loaded the note in (the core refuses another).
    public let generation: UInt64?
    public init(id: Int64, notetype: NotetypeRecord, fields: [Int: String], tags: [String]? = nil, generation: UInt64? = nil) {
        self.generation = generation
        self.id = id
        self.notetype = notetype
        self.fields = fields
        self.tags = tags
    }
    var isEmpty: Bool { fields.isEmpty && tags == nil }
    /// Nil when an ordinal cannot be a field ordinal at all (negative or
    /// past `UInt32`); the core checks representable ordinals against the layout.
    var raw: MeguriCoreBindings.NotePatchRequest? {
        var pairs: [MeguriCoreBindings.NoteFieldValue] = []
        for (ord, html) in fields.sorted(by: { $0.key < $1.key }) {
            guard let ord = UInt32(exactly: ord) else { return nil }
            pairs.append(.init(ord: ord, html: html))
        }
        return .init(expectedGeneration: generation, id: id, notetypeId: notetype.id,
                     fieldLayout: notetype.fields.map { .init(ord: $0.ord, id: $0.id, name: $0.name) },
                     fields: pairs, tags: tags)
    }
}

public struct NoteMutation: Sendable, Hashable {
    public let summary: MutationSummary
    public let id: Int64
    public let cards: [Int64]
    public let written: Bool
    public init(summary: MutationSummary, id: Int64, cards: [Int64], written: Bool) {
        self.summary = summary
        self.id = id
        self.cards = cards
        self.written = written
    }
    init(_ value: MeguriCoreBindings.NoteMutation) {
        summary = MutationSummary(value.summary)
        id = value.id
        cards = value.cards
        written = value.written
    }
}

/// One card of a note: its ordinal and the deck it is in now; for a card in
/// a filtered deck, its home deck (0 otherwise).
public struct NoteCard: Sendable, Hashable {
    public let id: Int64
    public let ord: UInt32
    public let deckId: Int64
    public let originalDeckId: Int64
    public init(id: Int64, ord: UInt32, deckId: Int64, originalDeckId: Int64) {
        self.id = id
        self.ord = ord
        self.deckId = deckId
        self.originalDeckId = originalDeckId
    }
    init(_ value: MeguriCoreBindings.NoteCard) {
        self.init(id: value.id, ord: value.ord, deckId: value.deckId, originalDeckId: value.originalDeckId)
    }
}

public struct NoteRecord: Sendable, Hashable {
    public let id: Int64
    public let notetypeId: Int64
    public let fields: [String]
    public let tags: [String]
    public let guid: String
    public init(id: Int64, notetypeId: Int64, fields: [String], tags: [String], guid: String) {
        self.id = id
        self.notetypeId = notetypeId
        self.fields = fields
        self.tags = tags
        self.guid = guid
    }
    init(_ value: MeguriCoreBindings.NoteRecord) {
        id = value.id
        notetypeId = value.notetypeId
        fields = value.fields
        tags = value.tags
        guid = value.guid
    }
}

public struct FieldCheck: Sendable, Hashable {
    public let state: FieldState
    public let duplicates: [Int64]
    public init(state: FieldState, duplicates: [Int64]) {
        self.state = state
        self.duplicates = duplicates
    }
    init(_ value: MeguriCoreBindings.FieldCheck) {
        state = FieldState(value.state)
        duplicates = value.duplicates
    }
}

public struct NoteDeletion: Sendable, Hashable {
    public let summary: MutationSummary?
    public let count: UInt64
    /// The review's new head, when its session deleted the note (C13.1).
    public let headDiff: ReviewHeadDiff?
    public init(summary: MutationSummary?, count: UInt64, headDiff: ReviewHeadDiff? = nil) {
        self.summary = summary
        self.count = count
        self.headDiff = headDiff
    }
    init(_ value: MeguriCoreBindings.NoteDeletion) {
        summary = value.summary.map(MutationSummary.init)
        count = value.count
        headDiff = value.headDiff.map(ReviewHeadDiff.init)
    }
}

/// The review's Delete Note: its session and the number of cards counted
/// before. The core refuses with `stale` when either no longer holds.
public struct ReviewNoteDeletion: Sendable, Hashable {
    public let sessionID: UInt64
    public let confirmedCards: UInt64
    public init(sessionID: UInt64, confirmedCards: UInt64) {
        self.sessionID = sessionID
        self.confirmedCards = confirmedCards
    }
    var raw: MeguriCoreBindings.ReviewNoteDeletion { .init(sessionId: sessionID, confirmedCards: confirmedCards) }
}

/// What a delete question states: the cards that go with the note and its
/// Sort Field text (`browser/workspace` V8.2).
public struct NoteDeletionFacts: Sendable, Hashable {
    public let cards: UInt64
    public let sortField: String
    public init(cards: UInt64, sortField: String) {
        self.cards = cards
        self.sortField = sortField
    }
    init(_ value: MeguriCoreBindings.NoteDeletionFacts) {
        self.init(cards: value.cards, sortField: value.sortField)
    }
}

public enum FieldState: Sendable, Hashable {
    case normal
    case empty
    case duplicate
    case missingCloze
    case notetypeNotCloze
    case fieldNotCloze
    init(_ value: MeguriCoreBindings.FieldState) {
        switch value {
        case .normal: self = .normal
        case .empty: self = .empty
        case .duplicate: self = .duplicate
        case .missingCloze: self = .missingCloze
        case .notetypeNotCloze: self = .notetypeNotCloze
        case .fieldNotCloze: self = .fieldNotCloze
        }
    }
}

/// Planning and queued writes observe cancellation. Once admitted by the
/// writer, restoration/deletion completes and preserves its committed result.
public final class CoreNoteDeletionJob: Sendable {
    public let job: CoreJob
    private let raw: MeguriCoreBindings.NoteDeletionJob
    init(job: CoreJob, raw: MeguriCoreBindings.NoteDeletionJob) { self.job = job; self.raw = raw }
    public func value() async throws(BridgeError) -> NoteDeletion {
        try await job.value()
        let raw = raw
        return try await MaintenanceLane.shared.call(.noteDeletionJobResult) {
            guard let result = try raw.result() else { throw BridgeError.internal("Successful job has no result") }
            return NoteDeletion(result)
        }
    }
}

public protocol NoteService: Sendable {
    func startAddNotes(_ requests: [AddNoteRequest]) async throws(BridgeError) -> CoreNoteAdditionJob
    func addNote(_ request: AddNoteRequest) async throws(BridgeError) -> NoteMutation
    func addNoteForScreen(_ request: AddScreenNoteRequest) async throws(BridgeError) -> NoteMutation
    func updateNote(_ request: UpdateNoteRequest) async throws(BridgeError) -> NoteMutation
    func patchNote(_ request: NoteFieldPatch, sessionID: UInt64?) async throws(BridgeError) -> NoteMutation
    func cardDeck(cardId: Int64) async throws(BridgeError) -> Int64
    func readNote(id: Int64) async throws(BridgeError) -> NoteRecord
    func checkNoteFields(notetypeId: Int64, fields: [String], ownNote: Int64?) async throws(BridgeError) -> FieldCheck
    func startDeleteNotes(ids: [Int64], review: ReviewNoteDeletion?) async throws(BridgeError) -> CoreNoteDeletionJob
}
extension NoteService {
    /// A patch that names no review session (Browse, the edit flows).
    public func patchNote(_ request: NoteFieldPatch) async throws(BridgeError) -> NoteMutation {
        try await patchNote(request, sessionID: nil)
    }
    /// A deletion that names no review session.
    public func startDeleteNotes(ids: [Int64]) async throws(BridgeError) -> CoreNoteDeletionJob {
        try await startDeleteNotes(ids: ids, review: nil)
    }
}
public actor CoreNoteService: NoteService {
    public init() {}
    public func addNote(_ request: AddNoteRequest) async throws(BridgeError) -> NoteMutation {
        try await InteractiveLane.shared.call(.addNote) { NoteMutation(try MeguriCoreBindings.addNote(request: request.raw)) }
    }
    /// staleGeneration identifies collection replacement; stale(notetypes, id)
    /// identifies changed kind/layout/aggregate; notFound and deckRefused keep
    /// missing selections and a filtered deck distinguishable locally.
    public func addNoteForScreen(_ request: AddScreenNoteRequest) async throws(BridgeError) -> NoteMutation {
        try await InteractiveLane.shared.call(.addNoteForScreen) {
            NoteMutation(try MeguriCoreBindings.addNoteForScreen(request: request.raw))
        }
    }
    public func updateNote(_ request: UpdateNoteRequest) async throws(BridgeError) -> NoteMutation {
        try await InteractiveLane.shared.call(.updateNote) { NoteMutation(try MeguriCoreBindings.updateNote(request: request.raw)) }
    }
    /// The editor's field patch: the same op and "Update Note" step as
    /// `updateNote`, on the interactive queue.
    /// `sessionID`: the open review session when the review's Edit Note saves
    /// (`review/edit-current` E2), so the step is that session's.
    public func patchNote(_ request: NoteFieldPatch, sessionID: UInt64?) async throws(BridgeError) -> NoteMutation {
        guard let raw = request.raw else { throw .invalidArgument("field ordinal out of range") }
        return try await InteractiveLane.shared.call(.patchNote) {
            NoteMutation(try MeguriCoreBindings.patchNote(request: raw, sessionId: sessionID))
        }
    }
    /// The deck the card is in now.
    public func cardDeck(cardId: Int64) async throws(BridgeError) -> Int64 {
        try await QueryLane.shared.call(.cardDeck) { try MeguriCoreBindings.cardDeck(cardId: cardId) }
    }
    /// The note's cards by ordinal, then id, each with its deck now
    /// (Browse's inspector, `browser/workspace` V7, V12). A pure read.
    public func noteCards(noteId: Int64) async throws(BridgeError) -> [NoteCard] {
        try await QueryLane.shared.call(.noteCards) { try MeguriCoreBindings.noteCards(noteId: noteId).map(NoteCard.init) }
    }
    /// One snapshot's facts for the review's Delete Note (A6). A pure read.
    public func noteDeletionFacts(noteId: Int64) async throws(BridgeError) -> NoteDeletionFacts {
        try await QueryLane.shared.call(.noteDeletionFacts) {
            NoteDeletionFacts(try MeguriCoreBindings.noteDeletionFacts(noteId: noteId))
        }
    }
    public func readNote(id: Int64) async throws(BridgeError) -> NoteRecord {
        try await QueryLane.shared.call(.readNote) { NoteRecord(try MeguriCoreBindings.readNote(id: id)) }
    }
    public func checkNoteFields(notetypeId: Int64, fields: [String], ownNote: Int64?) async throws(BridgeError) -> FieldCheck {
        try await InteractiveLane.shared.call(.checkNoteFields) { FieldCheck(try MeguriCoreBindings.checkNoteFields(notetypeId: notetypeId, fields: fields, ownNote: ownNote)) }
    }
    /// `review`: when the review deletes its card's note (one note), so the step
    /// is its session's and the result has its head.
    public func startDeleteNotes(ids: [Int64], review: ReviewNoteDeletion?) async throws(BridgeError) -> CoreNoteDeletionJob {
        try await CoreEventStream.shared.start()
        return try await MaintenanceLane.shared.call(.startDeleteNotes) {
            let raw = try MeguriCoreBindings.startDeleteNotes(ids: ids, review: review?.raw)
            return CoreNoteDeletionJob(job: try Jobs.track(raw.handle), raw: raw.result)
        }
    }
}
public struct AddedNote: Sendable, Hashable {
    public let id: Int64
    public let cards: [Int64]
    public init(id: Int64, cards: [Int64]) {
        self.id = id
        self.cards = cards
    }
    init(_ value: MeguriCoreBindings.AddedNote) {
        id = value.id
        cards = value.cards
    }
}

public struct BulkNoteAddition: Sendable, Hashable {
    public let summary: MutationSummary
    public let notes: [AddedNote]
    public init(summary: MutationSummary, notes: [AddedNote]) {
        self.summary = summary
        self.notes = notes
    }
    init(_ value: MeguriCoreBindings.BulkNoteAddition) {
        summary = MutationSummary(value.summary)
        notes = value.notes.map(AddedNote.init)
    }
}

public final class CoreNoteAdditionJob: Sendable {
    public let job: CoreJob
    private let raw: MeguriCoreBindings.NoteAdditionJob
    init(job: CoreJob, raw: MeguriCoreBindings.NoteAdditionJob) { self.job = job; self.raw = raw }
    public func value() async throws(BridgeError) -> BulkNoteAddition {
        try await job.value()
        let raw = raw
        return try await MaintenanceLane.shared.call(.noteAdditionJobResult) {
            guard let result = try raw.result() else { throw BridgeError.internal("Successful job has no result") }
            return BulkNoteAddition(result)
        }
    }
}
extension CoreNoteService {
    public func startAddNotes(_ requests: [AddNoteRequest]) async throws(BridgeError) -> CoreNoteAdditionJob {
        try await CoreEventStream.shared.start()
        return try await MaintenanceLane.shared.call(.startAddNotes) {
            let raw = try MeguriCoreBindings.startAddNotes(requests: requests.map(\.raw))
            return CoreNoteAdditionJob(job: try Jobs.track(raw.handle), raw: raw.result)
        }
    }
}
