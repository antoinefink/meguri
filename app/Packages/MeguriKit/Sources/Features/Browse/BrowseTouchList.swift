import AppModel
import CoreBridge
import DesignSystem
import SwiftUI

extension EnvironmentValues {
    /// The opened Duo held wide (N21.7): Browse's list shows beside the note
    /// page, so a tap selects a row instead of pushing its page.
    @Entry public var browseBesideNote = false
}

#if os(iOS)
/// The touch Browse tab's bar (N21.10): Undo, the More menu (Cards / Notes,
/// Sort By, Select, Note Types) and the Add menu; in Select mode, Select All
/// and Done, with the selected count as the title (V14.2).
struct BrowseTouchToolbar: ToolbarContent {
    let model: BrowseModel
    let addMenu: AnyView?
    let undo: AnyView?
    let showNoteTypes: () -> Void
    @Environment(\.locale) private var locale
    @Environment(\.browseBesideNote) private var besideNote

    var body: some ToolbarContent {
        if model.selecting {
            ToolbarItem(placement: .topBarLeading) {
                Button { model.commands.selectAll() } label: { Text("browse.command.selectAll", bundle: .module) }
                    .disabled(!model.commands.canSelectAll)
                    .accessibilityIdentifier("browse.toolbar.selectAll")
            }
            ToolbarItem(placement: .principal) {
                Text(verbatim: BrowseTouchText.selected(model.results.selection.count, locale: locale)).font(.headline)
                    .accessibilityIdentifier("browse.toolbar.selected")
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button { model.stopSelecting() } label: { Text("browse.touch.done", bundle: .module) }
                    .fontWeight(.semibold)
                    .accessibilityIdentifier("browse.toolbar.done")
            }
            // Beside the note page the selected rows' commands are in the page's summary (V7, R13).
            if !besideNote {
                ToolbarItemGroup(placement: .bottomBar) {
                    BrowseSelectBar(model: model, locale: locale).items
                }
            }
        } else {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if let undo { undo }
                BrowseMoreMenu(model: model, showNoteTypes: showNoteTypes)
                if let addMenu { addMenu }
            }
        }
    }
}

/// N21.10: More (`ellipsis.circle`): Cards / Notes, Sort By, Select, Note Types.
private struct BrowseMoreMenu: View {
    let model: BrowseModel
    let showNoteTypes: () -> Void

    private var results: BrowseResults { model.results }

    var body: some View {
        Menu {
            Picker(selection: Binding(get: { model.mode }, set: { model.setMode($0) })) {
                Text("browse.mode.cards", bundle: .module).tag(BrowseMode.cards)
                Text("browse.mode.notes", bundle: .module).tag(BrowseMode.notes)
            } label: { Text("browse.mode.label", bundle: .module) }
            .pickerStyle(.inline)
            sortMenu
            Section {
                Button { model.startSelecting() } label: {
                    Label { Text("browse.touch.select", bundle: .module) } icon: { Image(systemName: "checkmark.circle") }
                }
                .disabled((results.list?.count ?? 0) == 0)
                .accessibilityIdentifier("browse.toolbar.select")
                Button(action: showNoteTypes) {
                    Label { Text("browse.touch.noteTypes", bundle: .module) } icon: { Image(systemName: "rectangle.stack") }
                }
                .accessibilityIdentifier("browse.toolbar.noteTypes")
            }
        } label: {
            Label { Text("browse.touch.more", bundle: .module) } icon: { Image(systemName: "ellipsis.circle") }
        }
        .accessibilityIdentifier("browse.toolbar.more")
    }

    /// Sort By: the sortable columns of the shown set, then Ascending and Descending.
    private var sortMenu: some View {
        let mode = results.list?.mode ?? model.mode
        let sort = results.list?.sort
        let keys = Self.sortKeys(set: results.columnSet?.columns(mode) ?? [], mode: mode)
        return Menu {
            Picker(selection: Binding(get: { sort?.key ?? "" }, set: { results.sort(by: $0) })) {
                ForEach(keys, id: \.self) { key in
                    Text(verbatim: BrowseStrings.column(key, mode: mode)).tag(key)
                }
            } label: { Text("browse.touch.sortBy", bundle: .module) }
            .pickerStyle(.inline)
            Picker(selection: Binding(get: { sort?.direction ?? .ascending }, set: { direction in
                guard let sort, sort.direction != direction else { return }
                // The same column again reverses it (V4.1).
                results.sort(by: sort.key)
            })) {
                Text("browse.touch.ascending", bundle: .module).tag(BrowseSortDirection.ascending)
                Text("browse.touch.descending", bundle: .module).tag(BrowseSortDirection.descending)
            } label: { Text("browse.touch.direction", bundle: .module) }
            .pickerStyle(.inline)
        } label: {
            Label { Text("browse.touch.sortBy", bundle: .module) } icon: { Image(systemName: "arrow.up.arrow.down") }
        }
        .accessibilityIdentifier("browse.toolbar.sortBy")
    }

    /// The set's sortable columns, and the touch rows' own (the due date) after them.
    static func sortKeys(set: [String], mode: BrowseMode) -> [String] {
        var keys: [String] = []
        for key in set + (BrowseTouchColumns.rows[mode] ?? []) where !keys.contains(key) && BrowseColumns.sortable(key, mode: mode) {
            keys.append(key)
        }
        return keys
    }
}

/// The filter bar on touch (N21.10): the query's tokens as the Mac bar's menu
/// buttons in one row that scrolls sideways, then Filter, which lists the
/// kinds and the saved searches, then Clear while the query has a token. It
/// always shows: with no sidebar, Filter is how a filter is added.
///
/// Exception to the native contract, for a functional need: the touch search
/// field leaves little room for text once it holds two tokens, so a query of
/// several filters could not be read or changed in place. The buttons, their
/// menus and the field stay the system's.
struct BrowseTouchFilterBar: View {
    let model: BrowseModel
    @Environment(\.browseBesideNote) private var besideNote

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: Spacing.xSmall) {
                ForEach(Array(model.query.tokens.enumerated()), id: \.offset) { index, token in
                    BrowseFilterChip(model: model, index: index, token: token)
                }
                filterMenu
                if !model.query.tokens.isEmpty {
                    Button { model.clearField() } label: { Text("browse.filterBar.clear", bundle: .module) }
                        .buttonStyle(.bordered)
                        .buttonBorderShape(.capsule)
                        .accessibilityIdentifier("browse.filterBar.clear")
                }
            }
            .padding(.horizontal)
            .padding(.vertical, Spacing.xSmall)
        }
        .scrollIndicators(.hidden)
        .disabled(model.selecting)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("browse.filterBar.label", bundle: .module))
        .accessibilityIdentifier("browse.touch.filterBar")
    }

    /// Filter (option D of 2026-11-29): the kinds in Filter By's order, then
    /// the saved searches. A short kind is a submenu of its values, checked
    /// while in its token; a long kind opens the picker sheet. Nothing here
    /// needs the search field or the keyboard.
    private var filterMenu: some View {
        Menu {
            Section {
                ForEach(BrowseFilterKinds.all, id: \.self) { section in
                    if BrowseFilterPicker.sections.contains(section) {
                        Button { model.startFilterPicker(section, wide: besideNote) } label: {
                            Label { Text(verbatim: BrowseStrings.filterBy(section)) } icon: { Image(systemName: section.symbol) }
                        }
                        .accessibilityIdentifier("browse.filterBar.kind.\(BrowseFilterMenuText.kindIdentifier(section))")
                    } else {
                        Menu {
                            ForEach(BrowseFilterMenuText.values(section), id: \.self) { value in
                                BrowseFilterMenuValue(model: model, value: value)
                            }
                        } label: {
                            Label { Text(verbatim: BrowseStrings.filterBy(section)) } icon: { Image(systemName: section.symbol) }
                        }
                        .accessibilityIdentifier("browse.filterBar.kind.\(BrowseFilterMenuText.kindIdentifier(section))")
                    }
                }
            }
            Section {
                Menu {
                    ForEach(FilterBuiltIn.allCases, id: \.self) { search in
                        Button { model.applySavedSearch(.builtIn(search)) } label: { Text(verbatim: BrowseStrings.builtIn(search)) }
                    }
                    if !model.savedSearches.isEmpty { Divider() }
                    ForEach(model.savedSearches, id: \.name) { search in
                        Button { model.applySavedSearch(.saved(search.name)) } label: { Text(verbatim: search.name) }
                    }
                } label: {
                    Label { Text("browse.section.savedSearches", bundle: .module) } icon: { Image(systemName: "magnifyingglass") }
                }
                .accessibilityIdentifier("browse.filterBar.savedSearches")
            }
        } label: {
            Label { Text("browse.filterBar.add", bundle: .module) } icon: { Image(systemName: "plus") }
                .labelStyle(.titleAndIcon)
        }
        .buttonStyle(.bordered)
        .buttonBorderShape(.capsule)
        .accessibilityIdentifier("browse.filterBar.add")
    }
}

/// One value of a short kind in the Filter menu: its label and symbol (a
/// flag in its colour), checked while it is in its kind's token; choosing it
/// adds it to that token or takes it out (V14.3, T10).
private struct BrowseFilterMenuValue: View {
    let model: BrowseModel
    let value: FilterValue
    @Environment(\.locale) private var locale

    var body: some View {
        Toggle(isOn: Binding(get: { model.menuValueChecked(value) }, set: { _ in model.toggleMenuValue(value) })) {
            Label { Text(verbatim: BrowseStrings.value(value, flagNames: model.flagNames, locale: locale)) } icon: { icon }
        }
        .accessibilityIdentifier("browse.filterBar.\(BrowseFilterMenuText.kindIdentifier(value.kind.section ?? .filterBy))."
            + BrowseFilterMenuText.valueIdentifier(value))
    }

    /// The symbols the sidebar and the table draw for these values.
    @ViewBuilder private var icon: some View {
        switch value {
        case .state(.new): Image(systemName: "circle.fill").foregroundStyle(.token(.countNew))
        case .state(.learning): Image(systemName: "circle.fill").foregroundStyle(.token(.countLearn))
        case .state(.review): Image(systemName: "circle.fill").foregroundStyle(.token(.countDue))
        case .state(.suspended): Image(systemName: "pause.circle")
        case .state(.buried): Image(systemName: "moon")
        case .state(.leech): Image(systemName: "exclamationmark.triangle")
        case .flag(let flag): BrowseFlagSymbol(flag: flag)
        case .noFlag: Image(systemName: "flag.slash")
        case .anyFlag: Image(systemName: "flag")
        default: Image(systemName: (value.kind.section ?? .filterBy).symbol)
        }
    }
}

/// The touch results (V14.3): one list of two-line rows in the system's inset
/// grouped style, the count in its footer. A tap opens the row's note page;
/// beside the note page (the opened Duo) it selects the row. Swipe left:
/// Suspend or Unsuspend, Flag, Delete; touch and hold: the row's menu. Select
/// mode (V14.2) uses the list's own multiple selection.
struct BrowseTouchList: View {
    let model: BrowseModel
    let openNote: () -> Void
    @Environment(\.browseBesideNote) private var besideNote
    @Environment(\.locale) private var locale

    private var results: BrowseResults { model.results }

    var body: some View {
        let list = results.list
        ScrollViewReader { proxy in
            List(selection: selection) {
                Section {
                    ForEach(0..<(list?.count ?? 0), id: \.self) { index in
                        row(index, list: list)
                            .tag(index)
                    }
                } footer: {
                    if let list {
                        Text(verbatim: BrowseStrings.count(UInt64(list.count), mode: list.mode, locale: locale))
                            .frame(maxWidth: .infinity)
                            .accessibilityIdentifier("browse.touch.count")
                    }
                }
            }
            .listStyle(.insetGrouped)
            // The card starts just under the filter bar (Held tall 1).
            .contentMargins(.top, Spacing.xSmall, for: .scrollContent)
            .environment(\.editMode, .constant(model.selecting ? .active : .inactive))
            .id(list?.token ?? 0)
            .accessibilityIdentifier("browse.touch.list")
            .onChange(of: results.scrollTarget) {
                guard let target = results.scrollTarget, target.token == list?.token else { return }
                proxy.scrollTo(target.index)
            }
            .onAppear {
                if let kept = results.tableAppeared(), kept > 0 { proxy.scrollTo(kept, anchor: .center) }
                results.tableSettled()
            }
            .onDisappear { results.tableDisappeared() }
            .onChange(of: firstResultKey, initial: true) {
                if besideNote { model.showFirstResultBesideTheList() }
            }
        }
    }

    /// What decides whether the note page beside the list needs its default row.
    private var firstResultKey: String {
        "\(besideNote) \(model.selecting) \(results.list?.token ?? 0) \((results.list?.count ?? 0) > 0) \(results.selection.isEmpty)"
    }

    /// The list's selection: Select mode's several rows, the current row beside
    /// the note page; none in one column, where a tap opens the page.
    private var selection: Binding<Set<Int>>? {
        guard model.selecting || besideNote else { return nil }
        return Binding(get: { results.selection }, set: { next in
            if model.selecting {
                results.select(next)
            } else if let chosen = next.subtracting(results.selection).first ?? next.first {
                results.select([chosen])
                // Chosen beside the note page: pushed when the Duo folds (V14.1).
                openNote()
            }
        })
    }

    private func row(_ index: Int, list: BrowseResults.List?) -> some View {
        let content = BrowseTouchRowView(results: results, index: index, columns: list?.columns ?? [],
                                         mode: list?.mode ?? .cards, dimmed: results.isDimmed)
        // One view per row, whichever branch shows: a list makes only the rows on screen
        // when each element is one view whatever its state. A bare conditional made it
        // build every row of the collection to count them, at each open and each rebuild.
        return ZStack {
            if model.selecting || besideNote {
                content
            } else {
                Button {
                    results.select([index])
                    openNote()
                } label: { content }
                .buttonStyle(.plain)
            }
        }
        // V8.1: in Select mode a selected row's menu acts on the selection, as the Mac's does.
        .contextMenu { BrowseRowMenu(model: model, rows: Self.menuRows(index, selecting: model.selecting, selection: results.selection)) }
        .swipeActions(edge: .trailing, allowsFullSwipe: true) {
            if !model.selecting { swipes(index) }
        }
    }

    /// The rows a touch and hold's menu acts on: the selection in Select mode
    /// when the row pressed is in it, else that row alone.
    static func menuRows(_ index: Int, selecting: Bool, selection: Set<Int>) -> Set<Int> {
        selecting && selection.contains(index) ? selection : [index]
    }

    /// V14.3's swipe: Suspend or Unsuspend first (a full swipe does it), Flag, Delete.
    @ViewBuilder private func swipes(_ index: Int) -> some View {
        let commands = model.commands, rows: Set<Int> = [index]
        let target = commands.target(rows: rows)
        let suspendState = commands.state(.suspend, on: target), unsuspendState = commands.state(.unsuspend, on: target)
        let suspend = BrowseTouchSwipe.suspendCommand(suspend: suspendState, unsuspend: unsuspendState)
        Button { commands.perform(suspend, rows: rows) } label: {
            Label { Text(verbatim: BrowseCommandText.title(suspend, suspend == .suspend ? suspendState : unsuspendState, locale: locale)) }
                icon: { Image(systemName: BrowseTouchSwipe.symbol(suspend)) }
        }
        .tint(.gray)
        .accessibilityIdentifier("browse.swipe.\(BrowseCommandIdentifier.of(suspend))")
        let flagged = (results.row(at: index)?.state?.flag ?? 0) != 0
        Button { commands.perform(.flag(flagged ? 0 : 1), rows: rows) } label: {
            Label { Text("browse.command.flag", bundle: .module) } icon: { Image(systemName: flagged ? "flag.slash" : "flag") }
        }
        .tint(.orange)
        .accessibilityIdentifier("browse.swipe.flag")
        Button(role: .destructive) { commands.perform(.delete, rows: rows) } label: {
            Label { Text("browse.delete.delete", bundle: .module) } icon: { Image(systemName: "trash") }
        }
        .accessibilityIdentifier("browse.swipe.delete")
    }
}

/// One two-line row (V14.3), reading its row from the results when it has
/// been read, and asking for its page when it appears (H7).
private struct BrowseTouchRowView: View {
    let results: BrowseResults
    let index: Int
    let columns: [String]
    let mode: BrowseMode
    let dimmed: Bool
    @Environment(\.locale) private var locale

    var body: some View {
        let row = results.row(at: index)
        let text = row.map { BrowseTouchRowText(row: $0, columns: columns, mode: mode,
                                                cardCount: { BrowseTouchText.cards($0, locale: locale) }) }
        let symbol = BrowseStateCell.symbol(row)
        HStack(alignment: .firstTextBaseline, spacing: Spacing.small) {
            VStack(alignment: .leading, spacing: Spacing.xxSmall) {
                Text(verbatim: text?.title ?? " ")
                    .foregroundStyle(text?.dimmed == true || dimmed ? .secondary : .primary)
                    .environment(\.layoutDirection, row?.sortFieldRightToLeft == true ? .rightToLeft : .leftToRight)
                Text(verbatim: text?.subtitle ?? " ")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: Spacing.xxSmall) {
                if let symbol {
                    Image(systemName: symbol.name).foregroundStyle(symbol.color).imageScale(.small)
                        .accessibilityLabel(Text(verbatim: symbol.label))
                }
                Text(verbatim: text?.trailing ?? "").monospacedDigit()
            }
            .font(.subheadline)
            .foregroundStyle(.secondary)
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(row?.id.map { "browse.touch.row.\($0)" } ?? "browse.touch.placeholder.\(index)")
        .onAppear { results.rowAppeared(index) }
        .onDisappear { results.rowDisappeared(index) }
    }
}

/// V14.2's bar under the list in Select mode: Change Deck, Tags (Add Tags,
/// Remove Tags), Suspend (Unsuspend when every target is suspended), Flag,
/// and More with the other commands.
private struct BrowseSelectBar {
    let model: BrowseModel
    let locale: Locale

    private var commands: BrowseCommands { model.commands }

    @ViewBuilder var items: some View {
        let suspend = BrowseTouchSwipe.suspendCommand(suspend: commands.state(.suspend), unsuspend: commands.state(.unsuspend))
        Group {
            command(.changeDeck, symbol: "folder")
            Spacer()
            Menu {
                command(.addTags, symbol: "tag")
                command(.removeTags, symbol: "tag.slash")
            } label: {
                Label { Text("browse.inspector.tags", bundle: .module) } icon: { Image(systemName: "tag") }
            }
            .disabled(!commands.state(.addTags).enabled && !commands.state(.removeTags).enabled)
            .accessibilityIdentifier("browse.selectBar.tags")
            Spacer()
            command(suspend, symbol: BrowseTouchSwipe.symbol(suspend))
            Spacer()
            BrowseTouchFlagMenu(model: model, rows: nil)
                .disabled(!commands.state(.flag(1)).enabled)
                .accessibilityIdentifier("browse.selectBar.flag")
            Spacer()
            Menu {
                ForEach([BrowseCommand.bury, .unbury, .setDueDate, .forget, .findReplace, .delete], id: \.self) { command in
                    let state = commands.state(command)
                    if state.shown {
                        Button(role: command == .delete ? .destructive : nil) { commands.perform(command) } label: {
                            Text(verbatim: BrowseCommandText.title(command, state, locale: locale))
                        }
                        .disabled(!state.enabled)
                    }
                }
            } label: {
                Label { Text("browse.touch.more", bundle: .module) } icon: { Image(systemName: "ellipsis.circle") }
            }
            .accessibilityIdentifier("browse.selectBar.more")
        }
        .labelStyle(.iconOnly)
    }

    private func command(_ command: BrowseCommand, symbol: String) -> some View {
        BrowseTouchCommandButton(model: model, command: command, rows: nil, symbol: symbol, place: "browse.selectBar")
    }
}

/// A command as a touch menu or bar item, on `rows` (nil: the selection).
struct BrowseTouchCommandButton: View {
    let model: BrowseModel
    let command: BrowseCommand
    let rows: Set<Int>?
    let symbol: String
    let place: String
    @Environment(\.locale) private var locale

    var body: some View {
        let state = model.commands.state(command, rows: rows)
        Button { model.commands.perform(command, rows: rows) } label: {
            Label { Text(verbatim: BrowseCommandText.title(command, state, locale: locale)) } icon: { Image(systemName: symbol) }
        }
        .disabled(!state.enabled)
        .accessibilityIdentifier("\(place).\(BrowseCommandIdentifier.of(command))")
    }
}

/// Flag ▸: No Flag, then the seven flags in their colours, on `rows` (nil: the selection).
struct BrowseTouchFlagMenu: View {
    let model: BrowseModel
    let rows: Set<Int>?
    @Environment(\.locale) private var locale

    var body: some View {
        Menu {
            ForEach(Array(UInt8(0)...7), id: \.self) { flag in
                Button { model.commands.perform(.flag(flag), rows: rows) } label: {
                    BrowseFlagLabel(flag: flag, names: model.flagNames, locale: locale)
                }
                .disabled(!model.commands.state(.flag(flag), rows: rows).enabled)
            }
        } label: {
            Label { Text("browse.command.flag", bundle: .module) } icon: { Image(systemName: "flag") }
        }
    }
}
#endif

/// The touch screens' words (V16).
enum BrowseTouchText {
    static func cards(_ count: Int, locale: Locale = .current) -> String {
        let shown = count.formatted(.number.locale(locale))
        return String(localized: "browse.touch.cardCount", defaultValue: "\(count) \(shown)", bundle: .module, locale: locale)
    }

    static func selected(_ count: Int, locale: Locale = .current) -> String {
        let shown = count.formatted(.number.locale(locale))
        return String(localized: "browse.touch.selected", defaultValue: "\(shown) Selected", bundle: .module, locale: locale)
    }
}

enum BrowseTouchSwipe {
    static func suspendCommand(suspend: BrowseCommandState, unsuspend: BrowseCommandState) -> BrowseCommand {
        unsuspend.shown && !suspend.shown ? .unsuspend : .suspend
    }

    static func symbol(_ suspend: BrowseCommand) -> String {
        suspend == .suspend ? "pause.circle" : "play.circle"
    }
}
