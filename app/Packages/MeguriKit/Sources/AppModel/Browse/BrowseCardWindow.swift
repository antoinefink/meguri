import CardRendering
import CoreBridge
import Foundation
import Observation

/// The Mac Card Preview window (N21.12; Antoine's 1A, 2A, 3A of 2026-12-06):
/// one window that shows the card Browse's one selected row shows, as review
/// renders it, bigger than the inspector can. It follows the inspector's
/// note, so an edit saved there renders here too; Previous and Next move
/// Browse's selection. It never grades or edits.
///
/// - **Opening.** A double click on a row, Space in the table and View ›
///   Show Card Preview open it, or bring it forward on the selected card.
/// - **Following.** The inspector tells it each card it shows (a new row, a
///   sibling chosen, a save). Several rows or none leave the last card; a row
///   whose note cannot be read shows "Card Unavailable".
/// - **Its own side.** Front when opened; the chosen side stays across cards
///   and saves until the window closes (Antoine, 2026-12-20).
@Observable @MainActor
public final class BrowseCardWindow {
    /// What the window names: its title and subtitle.
    public nonisolated struct Shown: Equatable, Sendable {
        public let card: Int64
        public let note: Int64
        /// The note's first field (`NoteEditorDraft.windowTitleHTML`), as HTML.
        public let titleHTML: String?
        /// The card's template name, or nil for a cloze card (its number names it).
        public let template: String?
        /// The card's ordinal, from 0.
        public let ord: UInt32
        /// The deck's full name ("Languages::Spanish").
        public let deck: String?
        /// The note's cards, for "Card <i> of <k>" in Notes mode.
        public let cardIndex: Int
        public let cardCount: Int
    }

    public let preview = BrowseCardPreview(keepsSideOnCardChange: true)
    /// The window is open.
    public private(set) var isOpen = false
    /// Raised by each request to bring the window forward.
    public private(set) var raiseRequests: UInt64 = 0
    /// The card shown, kept while several rows or none are selected.
    public private(set) var shown: Shown?
    /// The one selected row's note could not be read (deleted, a failed read).
    public private(set) var unavailable = false
    /// The selected row's card, rendered before the inspector names it
    /// (`selectionChanged`), until the inspector does.
    private var ahead: Ahead?
    private struct Ahead: Equatable { let card: Int64, note: Int64 }

    /// "Card Unavailable" shows: the row could not be read, and the next
    /// row's card, rendered ahead, is not on screen yet.
    public var showsUnavailable: Bool {
        guard unavailable else { return false }
        guard let ahead else { return true }
        return preview.card != ahead.card
    }
    /// The card text's size (Zoom In, Zoom Out, Actual Size): 50 to 300 percent.
    public private(set) var zoom = CardZoom()
    public static let zoomStep: Double = 10

    /// Show in Browse: the main window shows Browse (set by the shell).
    @ObservationIgnored public var showBrowse: @MainActor () -> Void = {}
    /// Opens the workspace window when it was closed (set by the Mac shell).
    @ObservationIgnored public var openWorkspace: @MainActor () -> Void = {}
    /// Edit Template opens the template editor on a card (W17; set by the shell).
    @ObservationIgnored public var openTemplate: @MainActor (TemplateEditorFlow.Target) -> Void = { _ in }
    /// The main window takes Browse commands now: no review, no sheet (set
    /// by the shell, as the menu bar's Browse items check).
    @ObservationIgnored public var actionsAvailable: @MainActor () -> Bool = { true }

    @ObservationIgnored private let results: BrowseResults
    @ObservationIgnored private let inspector: BrowseInspector
    @ObservationIgnored private let commands: BrowseCommands

    /// The card whose question the window's page has on screen (tests replace it).
    @ObservationIgnored var displayedCard: @MainActor () -> Int64? = { nil }

    init(results: BrowseResults, inspector: BrowseInspector, commands: BrowseCommands) {
        self.results = results
        self.inspector = inspector
        self.commands = commands
        displayedCard = { [preview] in preview.card }
    }

    // MARK: Opening and closing

    /// Opens the window, or brings it forward, on the card of Browse's one
    /// selected row. A closed window opens only for one row.
    public func open() {
        if !isOpen {
            guard canOpen else { return }
            isOpen = true
            unavailable = inspector.content == .unavailable
            // Only a note already read for this selection: otherwise the
            // inspector's next card arrives through `follow`.
            if inspector.noteActionTarget() != nil, let note = inspector.note { follow(note, render: true) }
        }
        raiseRequests &+= 1
    }

    /// One row is selected (View › Show Card Preview, Space, a double click).
    public var canOpen: Bool { isOpen || results.selection.count == 1 }

    /// Space in the table: opens the window, or closes it when it is open.
    public func toggle() {
        if isOpen { close() } else { open() }
    }

    /// Edit Template (W17): the window's card has a template to open.
    public var canEditTemplate: Bool { isOpen && shown != nil && !showsUnavailable }

    /// Edit Template: the template editor on the card shown, on the side it shows.
    public func editTemplate() {
        guard canEditTemplate, let shown else { return }
        openTemplate(TemplateEditorFlow.Target(note: shown.note, card: shown.card, side: preview.side))
    }

    /// Try Again retries the requested card, even before the inspector names it.
    public func retryIfFailed() {
        guard isOpen, preview.failed, let card = preview.requested else { return }
        preview.show(card: card)
    }

    /// The window closed (its close button, ⌘W, Space in the table): its
    /// pages are let go until it opens again.
    public func close() {
        guard isOpen else { return }
        isOpen = false
        shown = nil
        unavailable = false
        selectionRead?.cancel(); selectionRead = nil
        ahead = nil
        zoom = CardZoom()
        preview.close()
        preview.setZoom(zoom)
    }

    /// The collection went or opened again.
    func reset() { close() }

    // MARK: Following the inspector

    /// The inspector shows `note`'s card: a new row, another of its cards, or
    /// a save (`render`), which renders the same card again with its side kept.
    /// A note the selection has left (`current` false: its save, a late page)
    /// renders again only when it is the card the window still shows.
    func follow(_ note: BrowseInspectorNote, render: Bool, current: Bool = true) {
        guard isOpen, let card = note.card else { return }
        if !current {
            guard render, let shown, shown.note == note.noteID, shown.card == card.id, preview.requested == card.id else { return }
        }
        let next = Shown(card: card.id, note: note.noteID, titleHTML: note.draft.windowTitleHTML,
                         template: note.notetype.kind == 1 ? nil : note.notetype.templates.first { $0.ord == card.ord }?.name,
                         ord: card.ord, deck: inspector.decks.first { $0.id == card.deckId }?.fullName,
                         cardIndex: note.cardIndex, cardCount: note.cards.count)
        if shown != next { shown = next }
        unavailable = false
        ahead = nil
        preview.setZoom(zoom)
        // The selection's own render (`selectionChanged`) may already be under way.
        if render || preview.needsShow(card: card.id) { preview.show(card: card.id) }
    }

    /// Browse's selection changed. In Cards mode the row names its card, so
    /// the window renders it now, before the inspector has saved the note it
    /// leaves and opened the new one's fields; `follow` then names it.
    /// Previous and Next feel instant, as Quick Look's arrows do.
    func selectionChanged() {
        selectionRead?.cancel(); selectionRead = nil
        guard isOpen else { return }
        guard results.selection.count == 1, let index = results.selection.first else {
            // No row to render ahead: the page goes back to the card the title names.
            ahead = nil
            if let shown {
                if !unavailable, preview.requested != shown.card { preview.show(card: shown.card) }
            } else {
                preview.clear()
            }
            return
        }
        // Notes mode: a note row names no card; the inspector names it. A card
        // still rendering ahead from Cards mode gives way to the card the title names.
        guard results.list?.mode == .cards else {
            if let ahead, preview.requested == ahead.card, let shown, shown.card != ahead.card, !unavailable {
                preview.show(card: shown.card)
            }
            ahead = nil
            return
        }
        let selection = results.selection
        selectionRead = Task { [weak self] in
            guard let self, let ids = await results.rowIDs(at: index), let card = ids.card, !Task.isCancelled,
                  isOpen, results.selection == selection else { return }
            ahead = Ahead(card: card, note: ids.note)
            guard preview.needsShow(card: card) else { return }
            preview.setZoom(zoom)
            preview.show(card: card)
        }
    }

    /// A change committed elsewhere: a card rendered ahead of the inspector
    /// renders again when it touches that card (the inspector reloads only
    /// the note it shows, and then names the card again itself).
    func changesCommitted(_ changes: ChangeSet) {
        guard isOpen, let ahead, preview.requested == ahead.card else { return }
        let touched = changes.wholeCollection || !changes.notetypes.isEmpty || !changes.decks.isEmpty
            || changes.notes.contains { $0.id == ahead.note }
            || changes.cards.contains { $0.id == ahead.card }
        if touched { preview.show(card: ahead.card) }
    }
    @ObservationIgnored private var selectionRead: Task<Void, Never>?

    /// The one selected row could not be shown.
    func rowUnavailable() {
        guard isOpen else { return }
        unavailable = true
        ahead = nil
        preview.clear()
    }

    // MARK: Previous and Next (N21.12)

    /// The window's card is the card the inspector shows for Browse's one
    /// selected row, read for that selection, and the main window takes
    /// commands: Edit Note, Card Info and the card commands act on it.
    public var followsSelection: Bool { actionTarget != nil }

    /// The inspector's own admission of note actions (its binding to the
    /// selection), for the card the window shows.
    private var actionTarget: BrowseInspector.NoteActionTarget? {
        // The card on screen is the one named: a card still rendering lends nothing.
        guard let shown, !unavailable, !preview.failed, displayedCard() == shown.card, actionsAvailable(),
              let target = inspector.noteActionTarget(), inspector.note?.card?.id == shown.card else { return nil }
        return target
    }

    /// A card command (Flag, Suspend, Bury and their undoing) can run on the
    /// window's card: the inspector admits it, and in Cards mode only while the
    /// window shows the selected row's own card, never a sibling chosen with
    /// "Card <i> of <k>" (the commands act on the selected rows).
    public func canPerform(_ command: BrowseCommand) -> Bool {
        guard let target = actionTarget, inspector.admitsNoteAction(command, on: target),
              inspector.admitsNoteAction(.suspend, on: target) else { return false }
        return commands.state(command, on: target.target).enabled
    }

    /// Whether a command of a pair (Suspend or Unsuspend) applies to the window's card.
    public func shows(_ command: BrowseCommand) -> Bool {
        guard let target = actionTarget else { return commands.state(command).shown }
        return commands.state(command, on: target.target).shown
    }

    public func perform(_ command: BrowseCommand) {
        guard canPerform(command), let target = actionTarget else { return }
        inspector.performNoteAction(command, on: target)
    }

    /// "3 of 248": the row's place in the results, while it is the selection.
    public var position: (index: Int, count: Int)? {
        guard results.selection.count == 1, let index = results.selection.first, let count = results.list?.count,
              index < count else { return nil }
        return (index, count)
    }

    public func canStep(by offset: Int) -> Bool {
        results.selection.count == 1 && results.canStep(by: offset)
    }

    /// The row before or after, selected in Browse and brought into view there.
    public func step(by offset: Int) {
        guard canStep(by: offset) else { return }
        results.step(by: offset, reveal: true)
    }

    // MARK: Zoom

    public func zoomIn() { setZoom(zoom.percent + Self.zoomStep) }
    public func zoomOut() { setZoom(zoom.percent - Self.zoomStep) }
    public func actualSize() { setZoom(100) }
    public var canZoomIn: Bool { zoom.percent < 300 }
    public var canZoomOut: Bool { zoom.percent > 50 }

    private func setZoom(_ percent: Double) {
        let next = CardZoom(percent: percent)
        guard next != zoom else { return }
        zoom = next
        preview.setZoom(next)
    }
}
