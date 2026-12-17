#if os(macOS)
import AppKit
import AppModel
import CoreBridge
import SwiftUI

/// The Deck Preview's table on the Mac: an `NSTableView` that reads the rows
/// in place, so a search over tens of thousands of cards replaces them with
/// one reload instead of a diff of every row (D3's speed, as Browse's table).
struct DeckPreviewNativeTable: NSViewRepresentable {
    let model: DeckPreviewModel
    let rows: [DeckPreviewRow]
    let revision: UInt64
    let notesMode: Bool
    let selection: Int64?

    func makeCoordinator() -> Coordinator { Coordinator(model: model) }

    func makeNSView(context: Context) -> NSScrollView {
        let table = NSTableView()
        table.identifier = NSUserInterfaceItemIdentifier("deckPreview.table")
        table.setAccessibilityIdentifier("deckPreview.table")
        table.usesAlternatingRowBackgroundColors = true
        table.allowsMultipleSelection = false
        table.allowsEmptySelection = true
        table.style = .inset
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        for column in Column.allCases {
            let item = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(column.rawValue))
            item.title = column.title(notes: notesMode)
            item.minWidth = column.minimum
            item.width = column.ideal
            if column == .held {
                item.maxWidth = column.ideal
                item.headerToolTip = column.title(notes: notesMode)
                item.title = ""
            }
            table.addTableColumn(item)
        }
        table.dataSource = context.coordinator
        table.delegate = context.coordinator
        context.coordinator.table = table
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = false
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let coordinator = context.coordinator
        guard let table = coordinator.table else { return }
        var reloaded = false
        if coordinator.locale != context.environment.locale {
            coordinator.locale = context.environment.locale
            table.reloadData()
            reloaded = true
        }
        if coordinator.notesMode != notesMode {
            coordinator.notesMode = notesMode
            if let column = table.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier(Column.card.rawValue)) {
                column.title = Column.card.title(notes: notesMode)
            }
        }
        if coordinator.revision != revision {
            coordinator.revision = revision
            coordinator.rows = rows
            coordinator.index = Dictionary(rows.enumerated().map { ($1.cardID, $0) }, uniquingKeysWith: { first, _ in first })
            table.reloadData()
            reloaded = true
        }
        if reloaded || coordinator.selected != selection { coordinator.select(selection) }
    }

    enum Column: String, CaseIterable {
        case held, sortField, card, deck, tags
        func title(notes: Bool) -> String {
            switch self {
            case .held: String(localized: "deckPreview.column.held", bundle: .module)
            case .sortField: String(localized: "deckPreview.column.sortField", bundle: .module)
            case .card: notes ? String(localized: "deckPreview.column.cards", bundle: .module)
                : String(localized: "deckPreview.column.card", bundle: .module)
            case .deck: String(localized: "deckPreview.column.deck", bundle: .module)
            case .tags: String(localized: "deckPreview.column.tags", bundle: .module)
            }
        }
        /// Fixed widths: the held mark fits one symbol; the others start at
        /// what their text usually needs and resize with the window.
        var minimum: CGFloat {
            switch self { case .held: 20; case .sortField: 120; case .card: 60; case .deck: 80; case .tags: 60 }
        }
        var ideal: CGFloat {
            switch self { case .held: 20; case .sortField: 240; case .card: 110; case .deck: 180; case .tags: 140 }
        }
    }

    @MainActor final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        let model: DeckPreviewModel
        weak var table: NSTableView?
        var rows: [DeckPreviewRow] = []
        /// Card id to row, rebuilt with each new set of rows.
        var index: [Int64: Int] = [:]
        /// The selection last shown.
        var selected: Int64?
        var revision: UInt64 = .max
        var notesMode = false
        var locale = Locale.current
        private var applying = false

        init(model: DeckPreviewModel) { self.model = model }

        func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
            guard let tableColumn, rows.indices.contains(row), let column = Column(rawValue: tableColumn.identifier.rawValue) else {
                return nil
            }
            let value = rows[row]
            if column == .held {
                let id = NSUserInterfaceItemIdentifier("deckPreview.cell.held")
                let view = tableView.makeView(withIdentifier: id, owner: nil) as? NSImageView ?? {
                    let made = NSImageView()
                    made.identifier = id
                    made.contentTintColor = .secondaryLabelColor
                    made.image = NSImage(systemSymbolName: "checkmark.circle",
                                         accessibilityDescription: Column.held.title(notes: false))
                    return made
                }()
                view.isHidden = !value.inCollection
                view.toolTip = value.inCollection ? Column.held.title(notes: false) : nil
                return view
            }
            let id = NSUserInterfaceItemIdentifier("deckPreview.cell.text")
            let field = tableView.makeView(withIdentifier: id, owner: nil) as? NSTextField ?? {
                let made = NSTextField(labelWithString: "")
                made.identifier = id
                made.lineBreakMode = .byTruncatingTail
                made.cell?.truncatesLastVisibleLine = true
                return made
            }()
            switch column {
            case .sortField: field.stringValue = value.sortField; field.textColor = .labelColor
            case .card:
                field.stringValue = notesMode ? DeckPreviewText.cards(value.noteCards, locale: locale) : value.card
                field.textColor = .labelColor
            case .deck: field.stringValue = DeckPreviewText.deckPath(value.deck); field.textColor = .labelColor
            case .tags: field.stringValue = value.tags; field.textColor = .secondaryLabelColor
            case .held: break
            }
            return field
        }

        func tableViewSelectionDidChange(_ notification: Notification) {
            guard !applying, let table else { return }
            let row = table.selectedRow
            selected = rows.indices.contains(row) ? rows[row].cardID : nil
            model.selection = selected
        }

        /// The model's selection, shown and scrolled to without echoing back.
        func select(_ id: Int64?) {
            guard let table else { return }
            selected = id
            let row = id.flatMap { index[$0] } ?? -1
            guard table.selectedRow != row else { return }
            applying = true
            defer { applying = false }
            if row >= 0 {
                table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
                table.scrollRowToVisible(row)
            } else {
                table.deselectAll(nil)
            }
        }
    }
}

/// Names the hosting window, for the UI tests and the Dock's reopen rule,
/// and keeps it for `DeckPreviewWindowCloser`.
struct DeckPreviewWindowIdentifier: NSViewRepresentable {
    static let identifier = "deckPreview.window"
    let closer: DeckPreviewWindowCloser
    func makeNSView(context: Context) -> NSView { Probe(closer: closer) }
    func updateNSView(_ view: NSView, context: Context) {}

    private final class Probe: NSView {
        let closer: DeckPreviewWindowCloser
        init(closer: DeckPreviewWindowCloser) { self.closer = closer; super.init(frame: .zero) }
        required init?(coder: NSCoder) { nil }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.identifier = NSUserInterfaceItemIdentifier(DeckPreviewWindowIdentifier.identifier)
            window?.tabbingMode = .disallowed
            closer.window = window
        }
    }
}

/// Closes a preview's window once no sheet is attached to it: a close asked
/// while the import sheet is still leaving is otherwise lost. `dismiss` is
/// the scene's own (`dismissWindow`), so SwiftUI ends the window's scene.
@MainActor public final class DeckPreviewWindowCloser {
    weak var window: NSWindow?
    public init() {}
    public func close(_ dismiss: @escaping @MainActor () -> Void) {
        let window = window
        Task { @MainActor in
            for _ in 0..<40 where window?.attachedSheet != nil { try? await Task.sleep(for: .milliseconds(50)) }
            dismiss()
        }
    }
}
#endif
