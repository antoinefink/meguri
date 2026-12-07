import AppModel
import CoreBridge
import DesignSystem
import SwiftUI
#if os(macOS)
import AppKit
#endif

/// The results table (N21.3, `browser/workspace` V2.5, V5): AppKit's own
/// table view, the state column first, then the set's columns, system
/// selection and headers whose sort indicator is the order shown.
///
/// Exception to the native contract's SwiftUI `Table`, for performance (V17,
/// R1829; Antoine, 2026-12-06): SwiftUI's table took 0.5 to 2.5 s of the
/// main thread per frame when its scroll view moved across thousands of rows (a
/// scroller drag), whatever its cells drew, and grew slower the longer it
/// scrolled (`perf-ui` probe, 2026-12-06). `NSTableView` asks for the rows on
/// screen only and reuses a few cell views, as a person scrolling expects.
struct BrowseTable: View {
    let model: BrowseModel
    @Environment(\.locale) private var locale

    private var results: BrowseResults { model.results }

    var body: some View {
        let list = results.list
        #if os(macOS)
        BrowseNativeTable(model: model, list: list, selection: results.selection, dimmed: results.isDimmed,
                          scrollTarget: results.scrollTarget, focusRequest: results.tableFocusRequest, locale: locale)
            .background { BrowseScrollReporter(results: results, token: list?.token) }
            // U272: the header's column chooser, order and widths.
            .background {
                BrowseHeaderBridge(model: model, columns: list?.columns ?? [], token: list?.token, rows: list?.count ?? 0,
                                   locale: locale)
            }
            // Another handle shown is another table. Widths reset (Reset to Standard
            // Columns) lay the columns out again.
            .id(BrowseTableIdentity(token: list?.token ?? 0, widths: results.widthsRevision))
            .onAppear {
                // V1: back at the row it showed when Browse was left (the scroll
                // reporter restores it once the table holds it); else at the row a
                // new list brought into view (the table scrolls to its target).
                let kept = results.tableAppeared(), appearance = results.appearance
                guard let kept, kept > 0 else { return results.tableSettled(appearance: appearance) }
                Task { @MainActor in
                    // The table lays its rows out before it is back at its kept row.
                    await Task.yield()
                    try? await Task.sleep(for: .milliseconds(60))
                    results.tableSettled(appearance: appearance)
                }
            }
            .onDisappear {
                results.tableDisappeared()
                results.tableFocused = false
            }
        #endif
    }
}

/// Column widths and alignment (N21.3: text leading, numbers and dates
/// trailing). Widths are the system table's own until U272 keeps them.
/// The table's identity: its list, and the widths' layout.
nonisolated struct BrowseTableIdentity: Hashable {
    let token: UInt64
    let widths: UInt64
}

enum BrowseMetrics {
    static let stateColumn: CGFloat = 22
    /// Size Columns to Fit: room beside a title for the sort indicator,
    /// beside a cell for its insets, and the widest a column is fitted to.
    static let headerSlack: CGFloat = 24
    static let cellSlack: CGFloat = 12
    static let fittedMaximum: CGFloat = 360
    /// How near a header's edge a double click fits that column.
    static let edgeSlop: CGFloat = 4
    /// A media cell's symbols.
    static let mediaCell: CGFloat = 40

    static func trailing(_ key: String, mode: BrowseMode) -> Bool {
        // Notes mode's Cards column is a count (C8).
        if key == "template" { return mode == .notes }
        return switch key {
        case "cardDue", "cardEase", "cardIvl", "cardReps", "cardLapses", "noteCrt", "cardMod", "noteMod",
             "originalPosition", "stability", "difficulty", "retrievability":
            true
        default: false
        }
    }

    static func minimum(_ key: String) -> CGFloat {
        switch key {
        case "noteFld", "question", "answer": 120
        default: 48
        }
    }

    static func ideal(_ key: String) -> CGFloat {
        switch key {
        case "noteFld", "question", "answer": 260
        case "deck": 170
        case "template", "note", "noteTags": 110
        default: 80
        }
    }
}

/// V2.5: suspended, buried, else the flag, else nothing (the Mac table's
/// state column and the touch list's rows).
enum BrowseStateCell {
    struct Symbol {
        let name: String
        let color: Color
        let label: String
    }

    static func symbol(_ row: BrowseShownRow?) -> Symbol? {
        guard let row else { return nil }
        if row.status != .row { return Symbol(name: "exclamationmark.triangle", color: .secondary, label: "") }
        guard let state = row.state else { return nil }
        if state.suspended {
            return Symbol(name: "pause.circle", color: .secondary, label: BrowseStrings.state(.suspended))
        }
        if state.buried { return Symbol(name: "moon", color: .secondary, label: BrowseStrings.state(.buried)) }
        if (1...7).contains(state.flag) {
            return Symbol(name: "flag.fill", color: BrowseStrings.flagColor(state.flag), label: BrowseStrings.flagLabel(state.flag))
        }
        return nil
    }
}

/// The system body size, for a browser font that names only its family.
enum NSFontSize {
    #if os(macOS)
    static var body: CGFloat { NSFont.systemFontSize }
    static var systemName: String { NSFont.preferredFont(forTextStyle: .body).fontName }
    #else
    static var body: CGFloat { UIFont.preferredFont(forTextStyle: .body).pointSize }
    static var systemName: String { UIFont.preferredFont(forTextStyle: .body).fontName }
    #endif
}

#if os(macOS)
/// V1 on the Mac: the rows the results table's scroll view shows, read from
/// the table itself whenever its clip view moves. SwiftUI's appear and
/// disappear events of the table's cells did not follow a scroll in the VM
/// (2026-11-23), so the kept row came back at the top.
private struct BrowseScrollReporter: NSViewRepresentable {
    let results: BrowseResults
    /// The list this table shows.
    let token: UInt64?

    func makeNSView(context: Context) -> Reporter { Reporter(results: results) }
    func updateNSView(_ view: Reporter, context: Context) {
        view.results = results
        if view.token != token {
            view.token = token
            view.reattach()
        }
    }

    final class Reporter: NSView {
        var results: BrowseResults
        var token: UInt64?
        private weak var table: NSTableView?
        private var observer: NSObjectProtocol?
        private var liveObserver: NSObjectProtocol?

        init(results: BrowseResults) {
            self.results = results
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            reattach()
        }

        /// The list changed or the view moved: the table to watch is looked for again.
        func reattach() {
            if let observer { NotificationCenter.default.removeObserver(observer) }
            if let liveObserver { NotificationCenter.default.removeObserver(liveObserver) }
            observer = nil
            liveObserver = nil
            table = nil
            // No table reports its rows until one is found: its cells do meanwhile.
            results.rowsUnreported()
            guard window != nil else { return }
            attach(tries: 100)
        }

        /// The table view whose row count is the list's: SwiftUI swaps the
        /// table when a list arrives, and the old one never scrolls (VM trace,
        /// 2026-11-23). Retried until SwiftUI has made it.
        private func attach(tries: Int) {
            guard let window, table == nil, token != nil else { return }
            let rows = results.list?.count ?? 0
            table = window.contentView.flatMap { BrowseResponder.resultsTables(in: $0) }?
                .first { $0.window != nil && rows > 0 && $0.numberOfRows == rows }
            guard let clip = table?.enclosingScrollView?.contentView else {
                if tries == 0 { results.trace("no table found") }
                if tries > 0 {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { [weak self] in self?.attach(tries: tries - 1) }
                }
                return
            }
            clip.postsBoundsChangedNotifications = true
            // Delivered as the clip view moves (no queue), while the event that moved
            // it is still the application's current event: on the main queue it came
            // later, and no scroll was ever kept (VM trace, 2026-11-23).
            observer = NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: clip,
                                                              queue: nil) { [weak self] _ in
                MainActor.assumeIsolated {
                    // V17: the rows shown are read as the clip view moves, whatever moved it
                    // (its cells' appear events lag a fast scroll here).
                    self?.readShown()
                    // Only the user's scrolling moves the kept row: the clip view also
                    // moves while SwiftUI takes the table down for another section
                    // (a click in the sidebar), and that must not keep its top.
                    let event = NSApp.currentEvent
                    switch event?.type {
                    case .scrollWheel, .keyDown, .leftMouseDragged, .swipe, .periodic: self?.report()
                    // A click on the scroller's track pages the table: also the user's scroll.
                    case .leftMouseDown where self?.onScroller(event) == true, .leftMouseUp where self?.onScroller(event) == true:
                        self?.report()
                    default: self?.skipped(event?.type)
                    }
                }
            }
            // A gesture or a scroller drag ends with its own notice: that position is kept too.
            liveObserver = NotificationCenter.default.addObserver(forName: NSScrollView.didEndLiveScrollNotification,
                                                                  object: table?.enclosingScrollView, queue: nil) { [weak self] _ in
                MainActor.assumeIsolated { self?.report() }
            }
            results.trace("attached \(table.map { "\($0.numberOfRows) rows" } ?? "")")
            // A kept row to restore is reported once the table is back there.
            if results.pendingRestore == nil { readShown() }
            restore(tries: 20)
        }

        /// V1: the kept row back at the table's middle, through the table itself
        /// (the scroll view reader's scroll did not move a SwiftUI table in the
        /// VM). Repeated until the table holds that row.
        private func restore(tries: Int) {
            guard let table, let scrollView = table.enclosingScrollView else { return }
            guard let row = results.pendingRestore, row < table.numberOfRows else {
                if tries == 0, let row = results.pendingRestore {
                    results.trace("restore \(row) gave up: \(table.numberOfRows) rows")
                    // The kept row is not in this table: its rows shown are read from now on.
                    results.restored()
                    readShown()
                }
                if tries > 0 {
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.restore(tries: tries - 1) }
                }
                return
            }
            let clip = scrollView.contentView
            let target = table.convert(table.rect(ofRow: row), to: clip.documentView ?? table)
            let insets = clip.contentInsets
            let visibleHeight = clip.bounds.height - insets.top - insets.bottom
            let top = target.midY - visibleHeight / 2 - insets.top
            let documentHeight = clip.documentView?.frame.height ?? table.frame.height
            let y = min(max(top, -insets.top), max(documentHeight - clip.bounds.height + insets.bottom, -insets.top))
            clip.scroll(to: NSPoint(x: clip.bounds.origin.x, y: y))
            scrollView.reflectScrolledClipView(clip)
            results.trace("restored \(row) of \(table.numberOfRows) to y \(Int(y)), now \(Int(clip.bounds.origin.y))")
            results.restored()
            readShown()
        }

        private var lastSkipped: NSEvent.EventType?? = .none
        /// Debug trace: the first bounds change of a run of non-scroll events.
        private func skipped(_ type: NSEvent.EventType?) {
            if case .some(let last) = lastSkipped, last == type { return }
            lastSkipped = .some(type)
            results.trace("moved on \(type.map { "\($0.rawValue)" } ?? "no event")")
        }

        /// The event lands on the table's vertical scroller.
        private func onScroller(_ event: NSEvent?) -> Bool {
            guard let event, let scroller = table?.enclosingScrollView?.verticalScroller, scroller.window === event.window else {
                return false
            }
            return scroller.convert(scroller.bounds, to: nil).contains(event.locationInWindow)
        }

        private func report() {
            guard let table = table ?? window?.contentView.flatMap(BrowseResponder.resultsTable(in:)),
                  let rows = Self.shownRows(table), let token else { return }
            results.tableScrolled(first: rows.lowerBound, last: rows.upperBound, token: token)
        }

        /// The attached table's rows on screen, to be read (V17).
        private func readShown() {
            // Not while the kept row is restored (the table is at its top until then),
            // nor for a table SwiftUI took down.
            guard results.pendingRestore == nil, let table, table.window != nil, let token,
                  let rows = Self.shownRows(table) else { return }
            results.rowsShown(first: rows.lowerBound, last: rows.upperBound, token: token)
        }

        /// The rows the table's clip view shows: not those under its insets (the toolbar, the header).
        private static func shownRows(_ table: NSTableView) -> ClosedRange<Int>? {
            guard let clip = table.enclosingScrollView?.contentView else { return nil }
            var shown = clip.documentVisibleRect
            shown.origin.y += clip.contentInsets.top
            shown.size.height -= clip.contentInsets.top + clip.contentInsets.bottom
            let rows = table.rows(in: table.convert(shown, from: clip.documentView ?? table))
            guard rows.length > 0 else { return nil }
            return rows.location...(rows.location + rows.length - 1)
        }
    }
}
#endif
