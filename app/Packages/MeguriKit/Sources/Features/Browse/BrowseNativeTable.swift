#if os(macOS)
import AppKit
import AppModel
import CoreBridge
import Observation
import SwiftUI

/// The Mac results table as AppKit's `NSTableView` (`BrowseTable` says why):
/// one row per index of the list, the cells of the rows on screen drawn from
/// `BrowseResults` when their page is read, empty until then.
struct BrowseNativeTable: NSViewRepresentable {
    let model: BrowseModel
    let list: BrowseResults.List?
    let selection: Set<Int>
    /// The whole list's rows are secondary while a search replaces them.
    let dimmed: Bool
    let scrollTarget: BrowseResults.ScrollTarget?
    let focusRequest: Int
    let locale: Locale

    func makeCoordinator() -> Coordinator { Coordinator(model: model) }

    func makeNSView(context: Context) -> NSScrollView {
        let table = BrowseTableView()
        table.style = .inset
        table.usesAlternatingRowBackgroundColors = true
        table.allowsMultipleSelection = true
        table.allowsEmptySelection = true
        // Rows are selected, never columns: a header click sorts, a header drag reorders.
        table.allowsColumnSelection = false
        table.allowsColumnReordering = true
        table.allowsColumnResizing = true
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        // The system's row height for the style, as SwiftUI's table had.
        table.rowSizeStyle = .default
        // Type-select would read the text of every row it passes (SwiftUI's table had none).
        table.allowsTypeSelect = false
        table.setAccessibilityIdentifier("browse.results.table")
        let coordinator = context.coordinator
        table.dataSource = coordinator
        table.delegate = coordinator
        table.target = coordinator
        table.doubleAction = #selector(Coordinator.doubleClicked(_:))
        table.coordinator = coordinator
        coordinator.table = table
        let scrollView = NSScrollView()
        scrollView.documentView = table
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.drawsBackground = false
        return scrollView
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.update(self)
    }

    static func dismantleNSView(_ scrollView: NSScrollView, coordinator: Coordinator) {
        coordinator.table = nil
    }

    // MARK: - Coordinator

    @MainActor final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        var model: BrowseModel
        weak var table: BrowseTableView?
        private var results: BrowseResults { model.results }
        private var list: BrowseResults.List?
        private var locale = Locale.current
        private var dimmed = false
        /// The columns drawn: their keys, mode, language and widths' revision.
        private var layout: Layout?
        private var lastTarget: BrowseResults.ScrollTarget?
        private var lastFocusRequest = 0
        /// The table's own selection and sort changes are not the person's while the
        /// model's are applied to it.
        private var applying = false
        /// Pages whose rows a cell drew, watched until they change.
        private var watched: Set<Int> = []
        private var watchedStore: ObjectIdentifier?
        private var reloadQueued = false

        struct Layout: Equatable {
            let columns: [String]
            let mode: BrowseMode
            let locale: String
            let widths: UInt64
        }

        init(model: BrowseModel) { self.model = model }

        func update(_ view: BrowseNativeTable) {
            model = view.model
            guard let table else { return }
            applying = true
            defer { applying = false }
            let previous = list, first = self.layout == nil
            list = view.list
            locale = view.locale
            let layout = Layout(columns: view.list?.columns ?? [], mode: view.list?.mode ?? .cards,
                                locale: view.locale.identifier, widths: results.widthsRevision)
            let drawn = table.tableColumns.dropFirst().map(\.identifier.rawValue)
            if layout != self.layout, let current = self.layout, drawn == layout.columns,
               Layout(columns: drawn, mode: current.mode, locale: current.locale, widths: current.widths) == layout {
                // The person dragged a header: the table already shows the new order.
                self.layout = layout
            } else if layout != self.layout {
                self.layout = layout
                buildColumns(table, layout)
                table.reloadData()
            } else if previous?.token != view.list?.token {
                table.reloadData()
            } else if previous?.count != view.list?.count {
                // A streaming list grows in place.
                table.noteNumberOfRowsChanged()
            }
            if view.dimmed != dimmed {
                dimmed = view.dimmed
                reloadVisible()
            }
            applySort(table)
            applySelection(table, view.selection)
            if first {
                // A new table: back at its kept row when the list was shown before (the
                // scroll reporter restores it, row 0 included); else at the row a new
                // list brought into view, once the table is laid out. Never a target
                // an earlier table already showed.
                lastTarget = view.scrollTarget
                lastFocusRequest = view.focusRequest
                if results.keptIndex == nil, let target = view.scrollTarget, target.token == view.list?.token {
                    DispatchQueue.main.async { [weak self] in
                        guard let self, self.lastTarget == target else { return }
                        self.scroll(to: target)
                    }
                }
                // A request made before this table was (Show in Browse from elsewhere).
                if results.tableFocusPending { takeFocus(tries: 10) }
            } else {
                if let target = view.scrollTarget, target != lastTarget {
                    lastTarget = target
                    scroll(to: target)
                }
                if view.focusRequest != lastFocusRequest {
                    lastFocusRequest = view.focusRequest
                    takeFocus(tries: 10)
                }
            }
        }

        /// Only as far as brings the row into view: a row already shown stays put.
        /// The clip view's insets hold the header: the rows under it are not in view, and
        /// the table's top is at minus the top inset. Once the table is laid out in a
        /// window (a new table is not yet).
        private func scroll(to target: BrowseResults.ScrollTarget, tries: Int = 10) {
            guard let table, target.token == list?.token, target.index < table.numberOfRows,
                  let scrollView = table.enclosingScrollView else { return }
            let clip = scrollView.contentView
            guard table.window != nil, clip.bounds.height > 0 else {
                if tries > 0 {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
                        // A newer target replaced it meanwhile: that one is shown.
                        guard let self, self.lastTarget == target else { return }
                        self.scroll(to: target, tries: tries - 1)
                    }
                }
                return
            }
            let row = table.rect(ofRow: target.index), insets = clip.contentInsets
            let top = clip.bounds.minY + insets.top, bottom = clip.bounds.maxY - insets.bottom
            guard row.minY < top || row.maxY > bottom else { return }
            let wanted = row.minY < top ? row.minY - insets.top : row.maxY - clip.bounds.height + insets.bottom
            let highest = max(table.frame.height - clip.bounds.height + insets.bottom, -insets.top)
            clip.scroll(to: NSPoint(x: clip.bounds.origin.x, y: min(max(wanted, -insets.top), highest)))
            scrollView.reflectScrolledClipView(clip)
        }

        /// The focus moves to the table once it is in a window; a request it cannot
        /// take within half a second ends there: no later table takes it.
        private func takeFocus(tries: Int) {
            guard results.tableFocusPending, let table else { return }
            if let window = table.window, window.makeFirstResponder(table) {
                results.tableFocusTaken()
            } else if tries > 0 {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.takeFocus(tries: tries - 1) }
            } else {
                results.tableFocusTaken()
            }
        }

        // MARK: Columns

        private func buildColumns(_ table: NSTableView, _ layout: Layout) {
            for column in table.tableColumns { table.removeTableColumn(column) }
            let state = NSTableColumn(identifier: Self.stateColumn)
            state.title = ""
            state.width = BrowseMetrics.stateColumn
            state.minWidth = BrowseMetrics.stateColumn
            state.maxWidth = BrowseMetrics.stateColumn
            state.resizingMask = []
            table.addTableColumn(state)
            for key in layout.columns {
                let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(key))
                column.title = BrowseStrings.column(key, mode: layout.mode, locale: locale)
                column.minWidth = BrowseMetrics.minimum(key)
                column.width = results.width(of: key).map { CGFloat($0) } ?? BrowseMetrics.ideal(key)
                if BrowseMetrics.trailing(key, mode: layout.mode) { column.headerCell.alignment = .right }
                // Sortable columns sort through the core (V4.1); the others show no sort
                // affordance (`browser/sorting` S1).
                if BrowseColumns.sortable(key, mode: layout.mode) {
                    column.sortDescriptorPrototype = NSSortDescriptor(key: key, ascending: BrowseColumns.firstDirection(key) == .ascending)
                }
                table.addTableColumn(column)
            }
        }

        /// The order shown: the header's indicator is the list's sort, never a sort of its own.
        private func applySort(_ table: NSTableView) {
            let sort = list?.sort
            for column in table.tableColumns {
                let image: NSImage? = sort.flatMap { $0.key == column.identifier.rawValue ? $0 : nil }.map {
                    NSImage(named: $0.direction == .ascending ? "NSAscendingSortIndicator" : "NSDescendingSortIndicator")
                } ?? nil
                if table.indicatorImage(in: column) !== image { table.setIndicatorImage(image, in: column) }
            }
            table.highlightedTableColumn = nil
            let descriptors = sort.map { [NSSortDescriptor(key: $0.key, ascending: $0.direction == .ascending)] } ?? []
            if table.sortDescriptors != descriptors { table.sortDescriptors = descriptors }
        }

        func tableView(_ tableView: NSTableView, sortDescriptorsDidChange oldDescriptors: [NSSortDescriptor]) {
            guard !applying, let key = tableView.sortDescriptors.first?.key, let sort = list?.sort else { return }
            let ascending = tableView.sortDescriptors.first?.ascending ?? true
            // A click asks the core for a sort; the header shows it once its rows do.
            if key != sort.key || ascending != (sort.direction == .ascending) { results.sort(by: key) }
            applying = true
            applySort(tableView)
            applying = false
        }

        // MARK: Selection

        private func applySelection(_ table: NSTableView, _ selection: Set<Int>) {
            let shown = table.selectedRowIndexes
            guard shown.count != selection.count || !selection.allSatisfy(shown.contains) else { return }
            var indexes = IndexSet()
            for index in selection where index < table.numberOfRows { indexes.insert(index) }
            table.selectRowIndexes(indexes, byExtendingSelection: false)
        }

        func tableViewSelectionDidChange(_ notification: Notification) {
            guard !applying, let table else { return }
            results.select(Set(table.selectedRowIndexes))
        }

        // MARK: Rows

        func numberOfRows(in tableView: NSTableView) -> Int { list?.count ?? 0 }

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
            guard let tableColumn else { return nil }
            let shown = results.row(at: row)
            watch(row)
            if tableColumn.identifier == Self.stateColumn {
                let cell = tableView.makeView(withIdentifier: Self.stateCell, owner: nil) as? BrowseStateCellView ?? BrowseStateCellView()
                cell.identifier = Self.stateCell
                cell.configure(shown, index: row)
                return cell
            }
            let key = tableColumn.identifier.rawValue
            let cell = tableView.makeView(withIdentifier: Self.textCell, owner: nil) as? BrowseTextCellView ?? BrowseTextCellView()
            cell.identifier = Self.textCell
            let index = list?.columns.firstIndex(of: key)
            let value = index.flatMap { shown?.cells.indices.contains($0) == true ? shown?.cells[$0] : nil }
            cell.configure(value, row: shown, key: key, mode: list?.mode ?? .cards, dimmed: dimmed, locale: locale)
            return cell
        }

        /// The page a drawn row belongs to is watched: once its rows are read (or read
        /// again, or the store is replaced), the rows on screen are drawn again.
        private func watch(_ row: Int) {
            let store = ObjectIdentifier(results.store)
            if store != watchedStore {
                watchedStore = store
                watched = []
            }
            let page = row / BrowseRowStore.pageSize
            guard watched.insert(page).inserted else { return }
            withObservationTracking {
                _ = results.row(at: row)
            } onChange: { [weak self] in
                Task { @MainActor in self?.pageChanged(page) }
            }
        }

        /// A page off screen is drawn when it comes back on screen (and watched again then).
        private func pageChanged(_ page: Int) {
            watched.remove(page)
            guard let table else { return }
            let rows = table.rows(in: table.visibleRect)
            let pageRows = (page * BrowseRowStore.pageSize)..<((page + 1) * BrowseRowStore.pageSize)
            guard rows.length > 0, pageRows.overlaps(rows.location..<(rows.location + rows.length)) else { return }
            reloadVisible()
        }

        /// The rows on screen drawn again, once per turn of the main queue.
        private func reloadVisible() {
            guard !reloadQueued else { return }
            reloadQueued = true
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.reloadQueued = false
                guard let table = self.table, table.numberOfColumns > 0 else { return }
                let rows = table.rows(in: table.visibleRect)
                guard rows.length > 0 else { return }
                table.reloadData(forRowIndexes: IndexSet(integersIn: rows.location..<(rows.location + rows.length)),
                                 columnIndexes: IndexSet(integersIn: 0..<table.numberOfColumns))
            }
        }

        // MARK: Actions

        /// N21.12 (3A, 2026-12-06): a double click on a row opens the Card Preview window.
        @objc func doubleClicked(_ sender: Any?) {
            guard let table, table.clickedRow >= 0 else { return }
            model.cardWindow.open()
        }

        /// N21.3, N21.12: Return shows the inspector (over the table while narrow).
        func returnPressed() { model.inspector.show() }

        /// N21.12: Space opens or closes the Card Preview, as Quick Look does in Finder.
        func spacePressed() { model.cardWindow.toggle() }

        func focusChanged(_ focused: Bool) { results.tableFocused = focused }

        /// N21.5: the commands on the rows the menu is opened on: the selection, or a
        /// row outside it (which the table outlines).
        func menu(forRow row: Int) -> NSMenu? {
            guard let table, row >= 0 else { return nil }
            let rows: Set<Int> = table.selectedRowIndexes.contains(row) ? Set(table.selectedRowIndexes) : [row]
            return NSHostingMenu(rootView: BrowseRowMenu(model: model, rows: rows).environment(\.locale, locale))
        }

        static let stateColumn = NSUserInterfaceItemIdentifier("browse.column.state")
        static let stateCell = NSUserInterfaceItemIdentifier("browse.cell.state")
        static let textCell = NSUserInterfaceItemIdentifier("browse.cell.text")
    }
}

/// The table view: Return, the context menu and focus reach the coordinator.
final class BrowseTableView: NSTableView {
    weak var coordinator: BrowseNativeTable.Coordinator?

    override func keyDown(with event: NSEvent) {
        let plain = event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty
        if plain, event.charactersIgnoringModifiers == "\r" || event.charactersIgnoringModifiers == "\u{3}" {
            coordinator?.returnPressed()
            return
        }
        if plain, event.charactersIgnoringModifiers == " " {
            // Once per press: a held Space would close and open the preview again.
            if !event.isARepeat { coordinator?.spacePressed() }
            return
        }
        super.keyDown(with: event)
    }

    /// The table's own path, so it outlines a clicked row outside the selection.
    override func menu(for event: NSEvent) -> NSMenu? {
        let row = self.row(at: convert(event.locationInWindow, from: nil))
        menu = coordinator?.menu(forRow: row)
        return super.menu(for: event)
    }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        if became { coordinator?.focusChanged(true) }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let lost = super.resignFirstResponder()
        if lost { coordinator?.focusChanged(false) }
        return lost
    }
}

/// V2.5: the state column's symbol, and the row's identifier
/// (`browse.table.row.<id>`, a placeholder until the row is read).
final class BrowseStateCellView: NSTableCellView {
    private let symbol = NSImageView()

    override init(frame: NSRect) {
        super.init(frame: frame)
        symbol.translatesAutoresizingMaskIntoConstraints = false
        symbol.symbolConfiguration = NSImage.SymbolConfiguration(scale: .small)
        addSubview(symbol)
        NSLayoutConstraint.activate([
            symbol.centerXAnchor.constraint(equalTo: centerXAnchor),
            symbol.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        setAccessibilityElement(true)
        setAccessibilityRole(.cell)
    }

    required init?(coder: NSCoder) { nil }

    func configure(_ row: BrowseShownRow?, index: Int) {
        let shown = BrowseStateCell.symbol(row)
        symbol.image = shown.flatMap { NSImage(systemSymbolName: $0.name, accessibilityDescription: $0.label) }
        symbol.contentTintColor = shown.map { $0.name == "flag.fill" ? NSColor($0.color) : .secondaryLabelColor }
        setAccessibilityLabel(shown?.label ?? "")
        setAccessibilityIdentifier(row?.id.map { "browse.table.row.\($0)" } ?? "browse.table.placeholder.\(index)")
    }
}

class SingleLineTableCellView: NSTableCellView {
    let label = NSTextField(labelWithString: "")

    override init(frame: NSRect) {
        super.init(frame: frame)
        label.translatesAutoresizingMaskIntoConstraints = false
        label.lineBreakMode = .byTruncatingTail
        label.cell?.truncatesLastVisibleLine = true
        label.maximumNumberOfLines = 1
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        addSubview(label)
        textField = label
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor),
            label.trailingAnchor.constraint(equalTo: trailingAnchor),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    required init?(coder: NSCoder) { nil }
}

/// One cell (V3, V5): text leading, values trailing in tabular figures, a deck
/// as its name and its parent path, secondary text for a suspended or buried
/// row. The help tag gives the whole text the column cuts.
final class BrowseTextCellView: SingleLineTableCellView {
    func configure(_ cell: BrowseShownCell?, row: BrowseShownRow?, key: String, mode: BrowseMode, dimmed: Bool, locale: Locale) {
        let secondary = dimmed || row?.isDimmed == true
        let color: NSColor = secondary ? .secondaryLabelColor : .labelColor
        let trailing = BrowseMetrics.trailing(key, mode: mode)
        label.alignment = trailing ? .right : .left
        label.baseWritingDirection = .natural
        label.font = Self.body
        label.textColor = color
        label.toolTip = nil
        label.setAccessibilityLabel(nil)
        switch cell {
        case .text(let text):
            label.stringValue = text
            label.font = Self.font(key, row: row)
            label.toolTip = text
            if key == "noteFld", row?.sortFieldRightToLeft == true {
                label.baseWritingDirection = .rightToLeft
                label.alignment = .right
            }
        case .value(let text):
            label.stringValue = text
            label.font = Self.digits
        case .deck(let name, let parent, let full):
            // V5.1: the parent path, secondary, is cut first, from its end; then the name.
            let text = NSMutableAttributedString(string: name, attributes: [.foregroundColor: color])
            if let parent {
                text.append(NSAttributedString(string: " " + parent, attributes: [.foregroundColor: NSColor.secondaryLabelColor]))
            }
            label.attributedStringValue = text
            label.toolTip = full
            label.setAccessibilityLabel(full)
        case .noField:
            label.stringValue = "–"
            label.textColor = .secondaryLabelColor
        case .media(let sound, let image):
            let text = NSMutableAttributedString()
            if image { text.append(Self.symbol("photo", label: String(localized: "browse.cell.image", bundle: .module, locale: locale))) }
            if sound {
                if text.length > 0 { text.append(NSAttributedString(string: " ")) }
                text.append(Self.symbol("speaker.wave.2", label: String(localized: "browse.cell.sound", bundle: .module, locale: locale)))
            }
            label.attributedStringValue = text
        case .pending, .empty, nil:
            label.stringValue = ""
        }
    }

    /// C6: the template's browser font, for the cell-font columns (C2); a size
    /// alone keeps the system family.
    private static func font(_ key: String, row: BrowseShownRow?) -> NSFont {
        guard ["noteFld", "question", "answer"].contains(key), let font = row?.font, font.name != nil || font.size != nil else {
            return body
        }
        // The person's own template font (card data), as the template names it.
        let size = font.size.map { CGFloat($0) } ?? body.pointSize
        return font.name.flatMap { NSFont(name: $0, size: size) } ?? NSFont(descriptor: body.fontDescriptor, size: size) ?? body
    }

    /// The system's body style, and the same with tabular figures.
    static let body = NSFont.preferredFont(forTextStyle: .body)
    static let digits = NSFont(descriptor: body.fontDescriptor.addingAttributes([
        .featureSettings: [[NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
                            NSFontDescriptor.FeatureKey.selectorIdentifier: kMonospacedNumbersSelector]],
    ]), size: 0) ?? body

    private static func symbol(_ name: String, label: String) -> NSAttributedString {
        let attachment = NSTextAttachment()
        attachment.image = NSImage(systemSymbolName: name, accessibilityDescription: label)
        return NSAttributedString(attachment: attachment)
    }
}
#endif
