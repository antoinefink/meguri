import Foundation
internal import MeguriCoreBindings

/// The Deck Preview below its window (`package/deck-preview`): an inspected
/// deck package read into memory once, then searched, described and
/// rendered without touching the open collection. Every read after the open
/// answers from memory.
public struct DeckPreviewDeck: Sendable, Hashable, Identifiable {
    public let id: Int64
    /// The full name, `::` between its parts.
    public let name: String
    public let leaf: String
    public let depth: Int
    public let cards: UInt64
    public init(id: Int64, name: String, leaf: String, depth: Int, cards: UInt64) {
        self.id = id; self.name = name; self.leaf = leaf; self.depth = depth; self.cards = cards
    }
}

public struct DeckPreviewNotetype: Sendable, Hashable, Identifiable {
    public let id: Int64
    public let name: String
    public let notes: UInt64
    public init(id: Int64, name: String, notes: UInt64) { self.id = id; self.name = name; self.notes = notes }
}

public struct DeckPreviewTag: Sendable, Hashable, Identifiable {
    public let name: String
    public let notes: UInt64
    public var id: String { name }
    public init(name: String, notes: UInt64) { self.name = name; self.notes = notes }
}

public struct DeckPreviewOverview: Sendable, Hashable {
    public let description: String
    public let decks: [DeckPreviewDeck]
    public let notetypes: [DeckPreviewNotetype]
    public let tags: [DeckPreviewTag]
    public let notesInCollection: UInt64
    public let sampleRows: [DeckPreviewRow]
    public let mediaNames: [String]
    /// The folder rendered cards read their media from.
    public let mediaDirectory: URL
    public init(description: String, decks: [DeckPreviewDeck], notetypes: [DeckPreviewNotetype], tags: [DeckPreviewTag],
                notesInCollection: UInt64, sampleRows: [DeckPreviewRow], mediaNames: [String], mediaDirectory: URL) {
        self.description = description; self.decks = decks; self.notetypes = notetypes; self.tags = tags
        self.notesInCollection = notesInCollection; self.sampleRows = sampleRows; self.mediaNames = mediaNames
        self.mediaDirectory = mediaDirectory
    }
}

/// One search (D3).
public struct DeckPreviewQuery: Sendable, Hashable {
    public var text: String
    public var deck: Int64?
    public var notetype: Int64?
    public var tag: String?
    public var notInCollection: Bool
    public var notes: Bool
    public init(text: String = "", deck: Int64? = nil, notetype: Int64? = nil, tag: String? = nil,
                notInCollection: Bool = false, notes: Bool = false) {
        self.text = text; self.deck = deck; self.notetype = notetype; self.tag = tag
        self.notInCollection = notInCollection; self.notes = notes
    }
}

public struct DeckPreviewRow: Sendable, Hashable, Identifiable {
    public let cardID: Int64
    public let noteID: Int64
    public let sortField: String
    /// The card's template name.
    public let card: String
    /// The number of the note's cards (Notes mode shows it).
    public let noteCards: Int
    /// The home deck's full name.
    public let deck: String
    public let notetype: String
    public let tags: String
    public let inCollection: Bool
    public var id: Int64 { cardID }
    public init(cardID: Int64, noteID: Int64, sortField: String, card: String, noteCards: Int = 1, deck: String,
                notetype: String, tags: String, inCollection: Bool) {
        self.cardID = cardID; self.noteID = noteID; self.sortField = sortField; self.card = card
        self.noteCards = noteCards; self.deck = deck; self.notetype = notetype; self.tags = tags
        self.inCollection = inCollection
    }
}

public struct DeckPreviewNote: Sendable, Hashable {
    public struct Field: Sendable, Hashable { public let name: String; public let value: String }
    public let noteID: Int64
    public let notetype: String
    public let deck: String
    public let card: String
    public let fields: [Field]
    public let tags: [String]
    public let inCollection: Bool
    public let cards: [Int64]
    public init(noteID: Int64, notetype: String, deck: String, card: String, fields: [(String, String)], tags: [String],
                inCollection: Bool, cards: [Int64]) {
        self.noteID = noteID; self.notetype = notetype; self.deck = deck; self.card = card
        self.fields = fields.map { Field(name: $0.0, value: $0.1) }; self.tags = tags
        self.inCollection = inCollection; self.cards = cards
    }
}

/// An open preview's reads. The session it came from keeps the staging.
public protocol DeckPreviewReading: Sendable {
    func search(_ query: DeckPreviewQuery) async throws(BridgeError) -> [DeckPreviewRow]
    func note(card: Int64) async throws(BridgeError) -> DeckPreviewNote?
    func render(card: Int64, platform: CardRenderPlatform) async throws(BridgeError) -> RenderedCard
    /// D7: the window closed; a media decode still running stops.
    func close() async
}

public struct DeckPreviewOpened: Sendable {
    public let reader: any DeckPreviewReading
    public let overview: DeckPreviewOverview
    public init(reader: any DeckPreviewReading, overview: DeckPreviewOverview) {
        self.reader = reader; self.overview = overview
    }
}

public protocol DeckPreviewService: Sendable {
    /// D1: the inspected `session` read into memory, as a job. `value()`
    /// throws a `DeckImportRefusal`.
    func open(_ session: DeckImportSession) -> DeckImportTask<DeckPreviewOpened>
}

public final class CoreDeckPreviewService: DeckPreviewService {
    public init() {}

    public func open(_ session: DeckImportSession) -> DeckImportTask<DeckPreviewOpened> {
        DeckImportTask { progress in
            guard let raw = session.raw else { throw DeckImportRefusal.sessionClosed }
            let cancellation = DeckImportCancellation()
            do {
                try await CoreEventStream.shared.start()
                return try await withTaskCancellationHandler {
                    let started = try await MaintenanceLane.shared.call(.deckImportSessionStartPreview) { try raw.startPreview() }
                    await CoreDeckPackageImportService.drain(started.handle, progress: progress, cancellation: cancellation)
                    let outcome = try await MaintenanceLane.shared.call(.deckPreviewOpenJobOutcome) { try started.result.outcome() }
                    switch outcome {
                    case .opened(let preview, let overview):
                        let names = RowNames(decks: overview.decks.map(\.name), notetypes: overview.notetypes.map(\.name))
                        return DeckPreviewOpened(reader: CoreDeckPreviewReader(raw: preview, names: names),
                                                 overview: Self.overview(overview, names: names))
                    case .refused(let refusal): throw DeckImportRefusal(refusal)
                    case nil:
                        if cancellation.requested { throw DeckImportRefusal.cancelled }
                        throw DeckImportRefusal.engine(.internal("Preview ended without an outcome"))
                    }
                } onCancel: { cancellation.cancel() }
            } catch let refusal as DeckImportRefusal { throw refusal
            } catch let error as BridgeError { throw DeckImportRefusal(error)
            } catch is CancellationError { throw DeckImportRefusal.cancelled
            } catch { throw DeckImportRefusal.engine(.internal("\(error)")) }
        }
    }

    static func overview(_ value: MeguriCoreBindings.DeckPreviewOverview, names: RowNames) -> DeckPreviewOverview {
        DeckPreviewOverview(
            description: value.description,
            decks: value.decks.map { DeckPreviewDeck(id: $0.id, name: $0.name, leaf: $0.leaf, depth: Int($0.depth), cards: $0.cards) },
            notetypes: value.notetypes.map { DeckPreviewNotetype(id: $0.id, name: $0.name, notes: $0.notes) },
            tags: value.tags.map { DeckPreviewTag(name: $0.name, notes: $0.notes) },
            notesInCollection: value.notesInCollection,
            sampleRows: value.sampleRows.map { row($0, names) },
            mediaNames: value.mediaNames,
            mediaDirectory: URL(fileURLWithPath: value.mediaDirectory, isDirectory: true))
    }
}

/// The overview's deck and note type names, which rows name by index.
struct RowNames: Sendable {
    let decks: [String]
    let notetypes: [String]
}

func row(_ value: MeguriCoreBindings.DeckPreviewRow, _ names: RowNames) -> DeckPreviewRow {
    let deck = Int(value.deck), notetype = Int(value.notetype)
    return DeckPreviewRow(cardID: value.cardId, noteID: value.noteId, sortField: value.sortField, card: value.card,
                          noteCards: Int(value.noteCards),
                          deck: names.decks.indices.contains(deck) ? names.decks[deck] : "",
                          notetype: names.notetypes.indices.contains(notetype) ? names.notetypes[notetype] : "",
                          tags: value.tags, inCollection: value.inCollection)
}

final class CoreDeckPreviewReader: DeckPreviewReading {
    private let raw: MeguriCoreBindings.DeckPreviewHandle
    private let names: RowNames
    init(raw: MeguriCoreBindings.DeckPreviewHandle, names: RowNames) { self.raw = raw; self.names = names }

    func search(_ query: DeckPreviewQuery) async throws(BridgeError) -> [DeckPreviewRow] {
        let raw = raw, names = names
        let value = MeguriCoreBindings.DeckPreviewQuery(text: query.text, deck: query.deck, notetype: query.notetype,
            tag: query.tag, notInCollection: query.notInCollection, notes: query.notes)
        return try await QueryLane.shared.call(.deckPreviewSearch) {
            try raw.search(query: value).map { row($0, names) }
        }
    }

    func note(card: Int64) async throws(BridgeError) -> DeckPreviewNote? {
        let raw = raw
        return try await QueryLane.shared.call(.deckPreviewNote) {
            try raw.note(cardId: card).map {
                DeckPreviewNote(noteID: $0.noteId, notetype: $0.notetype, deck: $0.deck, card: $0.card,
                                fields: $0.fields.map { ($0.name, $0.value) }, tags: $0.tags,
                                inCollection: $0.inCollection, cards: $0.cards)
            }
        }
    }

    func close() async {
        let raw = raw
        // The control lane: a render holding the query lane must see it at once.
        try? await ControlLane.shared.call(.deckPreviewClose) { try raw.close() }
    }

    func render(card: Int64, platform: CardRenderPlatform) async throws(BridgeError) -> RenderedCard {
        let raw = raw
        let rawPlatform: MeguriCoreBindings.RenderPlatform = platform == .mac ? .mac : .ios
        // The query lane: decoding a large media file never holds up review.
        return try await QueryLane.shared.call(.deckPreviewRender) {
            RenderedCard(try raw.render(cardId: card, platform: rawPlatform))
        }
    }
}
