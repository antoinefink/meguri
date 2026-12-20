import CoreBridge
import Foundation
import Observation

/// The reads Edit Template makes to find a card's note type and card type.
/// Production is `CoreTemplateEditorBackend`; tests give their own. Pure reads.
@MainActor public protocol TemplateEditorBackend: AnyObject {
    func note(_ id: Int64) async throws -> NoteRecord
    func notetype(_ id: Int64) async throws -> NotetypeRecord
    /// The note's cards by ordinal, then id.
    func cards(ofNote id: Int64) async throws -> [NoteCard]
}

@MainActor public final class CoreTemplateEditorBackend: TemplateEditorBackend {
    private let notes = CoreNoteService()
    private let notetypes = CoreNotetypeService()
    public init() {}
    public func note(_ id: Int64) async throws -> NoteRecord { try await notes.readNote(id: id) }
    public func notetype(_ id: Int64) async throws -> NotetypeRecord { try await notetypes.readNotetype(id: id) }
    public func cards(ofNote id: Int64) async throws -> [NoteCard] { try await notes.noteCards(noteId: id) }
}

/// Edit Template (`notetypes/workspace` W17; native-interface-contract N34):
/// the template editor opened from a card where it shows (Card Preview,
/// Browse, review). It opens on that card's note type, its card type, the
/// side the card showed and that note in the preview. On the Mac it is a
/// window of its own; on iPhone and iPad it covers the app.
///
/// The editor is a second view of the Note Types workspace: the same draft,
/// the same Save and the same preview (`NoteTypesModel`), so the two never
/// disagree. While it shows, the Note Types section's own preview steps aside.
@Observable @MainActor
public final class TemplateEditorFlow {
    /// The card the editor opens on.
    public nonisolated struct Target: Sendable, Hashable {
        public let note: Int64
        /// Nil: the note's first card (Notes mode names no card).
        public let card: Int64?
        public let side: CardRenderSide
        public init(note: Int64, card: Int64?, side: CardRenderSide) {
            self.note = note
            self.card = card
            self.side = side
        }
    }

    /// The editor shows (its window is open, or its cover is up).
    public private(set) var isPresented = false
    /// Raised by each request to show the editor or bring its window forward.
    public private(set) var presentRequests: UInt64 = 0
    /// The card's note and note type are being read.
    public private(set) var opening = false
    /// The card's note could not be read (it was deleted meanwhile).
    public var openFailed = false
    /// The note type's Save sheet shows over the editor (D4), not over the main window.
    public var questionShown = false
    /// Closing asks first: the draft has changes (Save, Don't Save, Cancel).
    public var closeAsked = false
    /// Save was chosen while closing: the editor closes once the save ends with nothing left to save.
    public private(set) var closesAfterSave = false
    /// The note type whose save the close waits for.
    @ObservationIgnored private var closeSaving: Int64?
    /// Raised to make the editor close itself (after Save or Don't Save while closing).
    public private(set) var closeRequests: UInt64 = 0
    /// Open in Note Types is closing the editor: no question is asked.
    @ObservationIgnored private var handingOff = false

    public let noteTypes: NoteTypesModel
    @ObservationIgnored let backend: any TemplateEditorBackend
    /// Shows the editor (set by the shell: the Mac window, or the touch cover).
    @ObservationIgnored public var present: @MainActor () -> Void = {}
    /// A card's template may be opened now: the collection is ready (set by the shell).
    @ObservationIgnored public var available: @MainActor () -> Bool = { true }
    @ObservationIgnored private var openToken: UInt64 = 0

    public init(noteTypes: NoteTypesModel, backend: any TemplateEditorBackend = CoreTemplateEditorBackend()) {
        self.noteTypes = noteTypes
        self.backend = backend
    }

    /// The note type the editor shows: the Note Types workspace's selection.
    public var notetype: Int64? { noteTypes.selection }

    // MARK: Opening and closing

    /// Opens the editor on `target`'s card, or brings it forward on it.
    /// Nothing opens when the card's note cannot be read.
    @discardableResult
    public func open(_ target: Target) async -> Bool {
        guard available() else { return false }
        openToken &+= 1
        let token = openToken
        opening = true
        defer { if token == openToken { opening = false } }
        guard let place = try? await locate(target), token == openToken, available() else {
            if token == openToken { openFailed = true }
            return false
        }
        // A new card starts afresh: a question or a close pending for the last one goes.
        openFailed = false
        closeAsked = false
        closesAfterSave = false
        closeSaving = nil
        handingOff = false
        noteTypes.focusTemplate(place.notetype, row: place.row, side: target.side, note: target.note, clozeNumber: place.clozeNumber)
        noteTypes.templateEditorShown = true
        isPresented = true
        presentRequests &+= 1
        present()
        return true
    }

    /// Where a card's template is: its note type, the card type's row in the
    /// draft (its ordinal) and, for a cloze card, its cloze number.
    struct Place: Equatable {
        let notetype: Int64
        let row: Int
        let clozeNumber: UInt32?
    }

    func locate(_ target: Target) async throws -> Place {
        let note = try await backend.note(target.note)
        let notetype = try await backend.notetype(note.notetypeId)
        let cards = try await backend.cards(ofNote: target.note)
        let card = target.card.flatMap { id in cards.first { $0.id == id } } ?? cards.first
        let ord = card?.ord ?? 0
        // A cloze note type has one card type; the card's ordinal is its cloze number less one.
        if notetype.kind == 1 { return Place(notetype: notetype.id, row: 0, clozeNumber: ord + 1) }
        return Place(notetype: notetype.id, row: Int(ord), clozeNumber: nil)
    }

    /// The collection went or was replaced: the editor closes, as its drafts went.
    public func invalidate() {
        openToken &+= 1
        opening = false
        let shown = isPresented
        closed()
        if shown { closeRequests &+= 1 }
    }

    /// Open in Note Types: the editor closes without asking, as the draft
    /// stays in the section, which shows it next.
    public func handOff() {
        closeAsked = false
        closesAfterSave = false
        closeSaving = nil
        handingOff = true
        closeRequests &+= 1
    }

    /// The window closed, or the cover went: the workspace gets its preview back.
    public func closed() {
        guard isPresented else { return }
        // A card still being read when the editor closed opens nothing.
        openToken &+= 1
        opening = false
        isPresented = false
        handingOff = false
        closeAsked = false
        closesAfterSave = false
        closeSaving = nil
        questionShown = false
        noteTypes.templateEditorShown = false
    }

    // MARK: Closing with changes

    /// The draft holds changes the editor would leave unsaved.
    public var hasChanges: Bool { notetype.map(noteTypes.isEdited) ?? false }

    /// Close (the window's close button, ⌘W, Cancel): asks first when the
    /// draft has changes; true when the editor may close now.
    public func requestClose() -> Bool {
        guard hasChanges, !handingOff else { return true }
        closeAsked = true
        return false
    }

    /// Save, from the close question: the editor closes once the draft is saved.
    public func saveAndClose() {
        closeAsked = false
        guard let id = notetype, noteTypes.canSave(id) else { return }
        closesAfterSave = true
        closeSaving = id
        noteTypes.save(id)
    }

    /// Don't Save: the draft goes back to the saved note type, and the editor closes.
    public func discardAndClose() {
        closeAsked = false
        if let id = notetype { noteTypes.revert(id) }
        // A save under way keeps the draft: nothing is discarded, and the editor stays.
        guard !hasChanges else { return }
        closeRequests &+= 1
    }

    /// Cancel, from the close question: the editor stays.
    public func keepEditing() { closeAsked = false }

    /// The workspace moved on (a save ended, a question closed): the editor
    /// closes after Save once nothing is left to save; a save that failed or
    /// was cancelled keeps it open.
    public func saveStateChanged() {
        guard closesAfterSave else { return }
        if noteTypes.progress != nil || noteTypes.question != nil || noteTypes.preparing != nil { return }
        closesAfterSave = false
        // Only that note type's save closes the editor, and only while it still shows it.
        guard let saved = closeSaving, saved == notetype, !noteTypes.isEdited(saved) else { closeSaving = nil; return }
        closeSaving = nil
        closeRequests &+= 1
    }
}
