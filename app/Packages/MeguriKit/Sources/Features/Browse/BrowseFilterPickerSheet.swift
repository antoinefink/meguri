import AppModel
import CoreBridge
import DesignSystem
import SwiftUI

#if os(iOS)
/// The touch filter picker (`browser/workspace` V14.3, option D of
/// 2026-11-29; N21.10): one long kind's values (Deck, Tag, Note Type, Card
/// Type, Field), chosen several at a time, presented by the shell
/// (`SheetRoute.browseFilterPicker`). The kind's name is the title, Cancel
/// (`xmark`) leads and Done (`checkmark`) trails in the system's places;
/// Is / Is Not is a segmented control at the top, and the system's search
/// field filters the rows without taking the focus when the sheet opens.
/// Decks and tags show as a tree with the system's disclosure; a tap on a
/// row checks or unchecks it. On the iPhone the sheet opens at full height
/// and can be lowered to half height; beside the note page (the opened Duo)
/// it is a centred form, so the deck tree has more width than the list's
/// column.
public struct BrowseFilterPickerSheet: View {
    private let model: BrowseModel
    private let close: () -> Void
    /// The picker the sheet opened on: Done and Cancel let go of the model's
    /// while the sheet still animates away.
    @State private var picker: BrowseFilterPicker?

    public init(model: BrowseModel, close: @escaping () -> Void) {
        self.model = model
        self.close = close
        _picker = State(initialValue: model.filterPicker)
    }

    public var body: some View {
        if let picker {
            BrowseFilterPickerView(model: model, picker: picker, close: close)
                // Swiped away: nothing changes, as with Cancel.
                .onDisappear { model.cancelFilterPicker(picker) }
        } else {
            Color.clear.onAppear(perform: close)
        }
    }
}

private struct BrowseFilterPickerView: View {
    let model: BrowseModel
    @Bindable var picker: BrowseFilterPicker
    let close: () -> Void
    @Environment(\.locale) private var locale
    /// The opened Duo held wide, as the shell sees it now: it follows a fold or an unfold.
    @Environment(\.browseBesideNote) private var besideNote

    var body: some View {
        NavigationStack(path: fieldPath) {
            list
                .navigationTitle(Text(verbatim: BrowseStrings.filterBy(picker.section, locale: locale)))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button(role: .cancel) {
                            model.cancelFilterPicker(picker)
                            close()
                        } label: {
                            Label { Text("browse.sheet.cancel", bundle: .module) } icon: { Image(systemName: "xmark") }
                        }
                        .accessibilityIdentifier("browse.filterPicker.cancel")
                    }
                    done
                }
                .searchable(text: $picker.searchText, placement: .navigationBarDrawer(displayMode: .always))
                .navigationDestination(for: String.self) { name in
                    BrowseFilterPickerFieldPage(model: model, picker: picker, name: name)
                        .toolbar { done }
                }
        }
        .modifier(BrowseFilterPickerSizing(wide: besideNote))
    }

    /// Done: the kind's token written; on the list of fields it waits for a field.
    private var done: some ToolbarContent {
        ToolbarItem(placement: .confirmationAction) {
            Button(role: .confirm) {
                model.finishFilterPicker(picker)
                close()
            } label: {
                Label { Text("browse.touch.done", bundle: .module) } icon: { Image(systemName: "checkmark") }
            }
            .disabled(!picker.canFinish)
            .accessibilityIdentifier("browse.filterPicker.done")
        }
    }

    /// The Field kind's page: pushed for a field name, popped back to the list of fields.
    private var fieldPath: Binding<[String]> {
        Binding(get: { picker.field.map { [$0] } ?? [] }, set: { path in
            if let name = path.last {
                model.openPickerField(name, joiner: " " + BrowseStrings.text("browse.token.or", locale: locale) + " ")
            } else {
                picker.closeField()
            }
        })
    }

    @ViewBuilder private var list: some View {
        let matches = picker.matches { BrowseStrings.value($0, flagNames: model.flagNames, locale: locale) }
        List {
            // Is / Is Not heads the first group, with no card of its own, so the rows start
            // right under it.
            if !picker.loaded {
                Section {
                    ProgressView().frame(maxWidth: .infinity)
                } header: { negation }
            } else if picker.isSearching {
                Section {
                    ForEach(matches) { row in BrowseFilterPickerRow(model: model, picker: picker, row: row, searching: true) }
                } header: { negation } footer: { footer }
            } else if !picker.fixedRows.isEmpty {
                Section {
                    ForEach(picker.fixedRows) { row in BrowseFilterPickerRow(model: model, picker: picker, row: row, searching: false) }
                } header: { negation }
                Section {
                    ForEach(picker.visibleRows) { row in
                        BrowseFilterPickerRow(model: model, picker: picker, row: row, searching: false)
                    }
                } footer: { footer }
            } else {
                Section {
                    ForEach(picker.visibleRows) { row in
                        BrowseFilterPickerRow(model: model, picker: picker, row: row, searching: false)
                    }
                } header: { negation } footer: { footer }
            }
        }
        .listStyle(.insetGrouped)
        .listSectionSpacing(.compact)
        // On one leaf: on the stack, the identifier would reach the controls inside it.
        .accessibilityIdentifier("browse.filterPicker.\(BrowseFilterPickerText.kindIdentifier(picker.section))")
        .overlay {
            if picker.failed {
                ContentUnavailableView {
                    Label { Text(verbatim: BrowseStrings.section(picker.section, locale: locale)) }
                        icon: { Image(systemName: picker.section.symbol) }
                } description: { Text("browse.filterPicker.failed", bundle: .module) }
            } else if picker.loaded, picker.isSearching, matches.isEmpty {
                ContentUnavailableView.search(text: picker.searchText)
            } else if picker.loaded, !picker.isSearching, picker.rows.isEmpty, picker.fixedRows.isEmpty {
                ContentUnavailableView {
                    Label { Text(verbatim: BrowseStrings.section(picker.section, locale: locale)) }
                        icon: { Image(systemName: picker.section.symbol) }
                } description: { Text("browse.filterPicker.empty", bundle: .module) }
            }
        }
    }

    /// Is / Is Not as the first group's header, across the group's width; the
    /// list of fields has none (each field's page has its own).
    @ViewBuilder private var negation: some View {
        if picker.section != .fields {
            BrowseFilterPickerNegation(picker: picker)
                .textCase(nil)
                .listRowInsets(EdgeInsets())
                .padding(.bottom, Spacing.xSmall)
        }
    }

    /// How many values are chosen (not on the list of fields, which chooses none).
    @ViewBuilder private var footer: some View {
        if picker.section != .fields {
            Text(verbatim: BrowseTouchText.selected(picker.selected.count, locale: locale))
                .accessibilityIdentifier("browse.filterPicker.selectedCount")
        }
    }
}

/// One row of the picker, whatever it shows: a list stays lazy only when
/// each `ForEach` element is statically one view (app/AGENTS.md), and a body
/// that is a bare `if` is zero or one view, so it is wrapped in a `ZStack`, as
/// the touch list's rows are. A field name opens that field's page; a tap on
/// a value toggles it, with the disclosure beside it in the deck and tag trees.
private struct BrowseFilterPickerRow: View {
    let model: BrowseModel
    let picker: BrowseFilterPicker
    let row: BrowseFilterPicker.Row
    let searching: Bool
    @Environment(\.locale) private var locale

    var body: some View {
        ZStack {
            if let field = row.field {
                NavigationLink(value: field) {
                    BrowseFilterPickerLabel(title: field, detail: BrowseStrings.notetypesDetail(row.notetypes, names: model.notetypes,
                                                                                               locale: locale),
                                            count: nil, selected: false)
                }
                .accessibilityIdentifier("browse.filterPicker.row.\(BrowseFilterPickerText.rowIdentifier(row))")
            } else if let value = row.value {
                let tree = !searching && (picker.section == .decks || picker.section == .tags) && !row.path.isEmpty
                HStack(spacing: 0) {
                    if tree {
                        BrowseFilterPickerDisclosure(picker: picker, row: row)
                    }
                    BrowseFilterPickerValueRow(model: model, picker: picker, row: row, value: value,
                                               title: title(value), detail: detail)
                }
                // Search results are flat: their depth in the tree is not drawn.
                .padding(.leading, CGFloat(tree ? row.depth : 0) * Spacing.medium)
            }
        }
    }

    private func title(_ value: FilterValue) -> String {
        row.path.isEmpty ? BrowseStrings.value(value, flagNames: model.flagNames, locale: locale) : row.name
    }

    /// A card type's note types; in search results, a deck's or tag's path.
    private var detail: String? {
        if !row.notetypes.isEmpty { return BrowseStrings.notetypesDetail(row.notetypes, names: model.notetypes, locale: locale) }
        guard searching, row.path.count > 1 else { return nil }
        return row.path.joined(separator: " › ")
    }
}

/// Is / Is Not, the token's state. Is Not is not offered while Untagged is
/// chosen (T10): it is never in an is-not token.
private struct BrowseFilterPickerNegation: View {
    @Bindable var picker: BrowseFilterPicker

    var body: some View {
        Picker(selection: Binding(get: { picker.negated }, set: { picker.setNegated($0) })) {
            Text("browse.filterPicker.is", bundle: .module).tag(false)
            Text("browse.filterPicker.isNot", bundle: .module).tag(true)
        } label: {
            Text("browse.filterPicker.negation", bundle: .module)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .disabled(!picker.canNegate)
        .accessibilityIdentifier("browse.filterPicker.negated")
    }
}

/// A value's row: its name, a detail line, its count trailing in the
/// secondary style and a checkmark while it is chosen; a tap toggles it.
private struct BrowseFilterPickerValueRow: View {
    let model: BrowseModel
    let picker: BrowseFilterPicker
    let row: BrowseFilterPicker.Row
    let value: FilterValue
    let title: String
    let detail: String?

    var body: some View {
        let selected = picker.isSelected(value)
        Button { picker.toggle(value) } label: {
            BrowseFilterPickerLabel(title: title, detail: detail, count: model.count(of: value), selected: selected)
                .frame(minHeight: ControlMetrics.minimumTarget)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
        }
        // A row, not a link: the name in the primary colour; and its own control,
        // apart from the disclosure beside it.
        .buttonStyle(.plain)
        .disabled(!selected && !picker.canSelect(value))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("browse.filterPicker.row.\(BrowseFilterPickerText.rowIdentifier(row))")
    }
}

private struct BrowseFilterPickerLabel: View {
    let title: String
    let detail: String?
    let count: UInt64?
    let selected: Bool

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: Spacing.xxSmall) {
                Text(verbatim: title)
                if let detail {
                    Text(verbatim: detail).font(.subheadline).foregroundStyle(.secondary)
                }
            }
            Spacer()
            if let count {
                Text(count, format: .number).monospacedDigit().foregroundStyle(.secondary)
            }
            Image(systemName: "checkmark")
                .fontWeight(.semibold)
                .foregroundStyle(.tint)
                .opacity(selected ? 1 : 0)
                .accessibilityHidden(true)
        }
        .accessibilityElement(children: .combine)
    }
}

/// The system's disclosure indicator, drawn only, under a touch target of
/// its own: disclosure and choosing stay two controls (app/AGENTS.md, as
/// the deck list's rows, N14.7). A row without children keeps the room, so
/// names line up.
private struct BrowseFilterPickerDisclosure: View {
    let picker: BrowseFilterPicker
    let row: BrowseFilterPicker.Row

    private var expanded: Binding<Bool> {
        Binding(get: { picker.isExpanded(row) }, set: { picker.setExpanded(row, $0) })
    }

    /// The target's own width in the layout, with or without children, so it
    /// covers no name and every name starts at the same place.
    var body: some View {
        ZStack {
            if row.hasChildren {
                triangle
                Button { expanded.wrappedValue.toggle() } label: { Color.clear }
                    .buttonStyle(.plain)
                    .frame(width: ControlMetrics.minimumTarget, height: ControlMetrics.minimumTarget)
                    .contentShape(Rectangle())
                    .accessibilityLabel(Text(verbatim: row.path.joined(separator: " › ")))
                    .accessibilityValue(expanded.wrappedValue ? Text("browse.filterPicker.expanded", bundle: .module)
                        : Text("browse.filterPicker.collapsed", bundle: .module))
                    .accessibilityIdentifier("browse.filterPicker.disclosure.\(BrowseFilterPickerText.rowIdentifier(row))")
            } else {
                triangle.hidden()
            }
        }
        .frame(width: ControlMetrics.minimumTarget, height: ControlMetrics.minimumTarget)
    }

    private var triangle: some View {
        DisclosureGroup(isExpanded: expanded) { EmptyView() } label: { EmptyView() }
            .fixedSize()
            .allowsHitTesting(false)
            // One element first: hidden alone, the group still exports its own small indicator button.
            .accessibilityRepresentation { EmptyView() }
    }
}

/// The Field kind's page for one field: Contains, Is Empty and Has Content,
/// and Is / Is Not; Done writes the field's token (T3, T10).
private struct BrowseFilterPickerFieldPage: View {
    let model: BrowseModel
    @Bindable var picker: BrowseFilterPicker
    let name: String

    var body: some View {
        Form {
            Section { BrowseFilterPickerNegation(picker: picker) }
            Section {
                TextField(text: $picker.containsText) { Text("browse.token.containsMenu", bundle: .module) }
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .accessibilityIdentifier("browse.filterPicker.contains")
                Toggle(isOn: $picker.isEmpty) { Text("browse.token.isEmptyMenu", bundle: .module) }
                    .accessibilityIdentifier("browse.filterPicker.isEmpty")
                Toggle(isOn: $picker.hasContent) { Text("browse.token.hasContentMenu", bundle: .module) }
                    .accessibilityIdentifier("browse.filterPicker.hasContent")
            }
        }
        .navigationTitle(Text(verbatim: name))
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// N21.10: on the iPhone a full-height sheet, which can be lowered to half
/// height to see the list under it; a centred form-size sheet beside the
/// note page (the opened Duo), where a bottom sheet would span both halves
/// and the fold.
private struct BrowseFilterPickerSizing: ViewModifier {
    let wide: Bool
    @State private var detent: PresentationDetent = .large

    func body(content: Content) -> some View {
        if wide {
            content.presentationSizing(.form)
        } else {
            content.presentationDetents([.medium, .large], selection: $detent)
        }
    }
}
#endif

/// The picker's identifiers (`area.screen.element.id`, R1964).
enum BrowseFilterPickerText {
    /// The kind in the sheet's identifier: `browse.filterPicker.deck`.
    static func kindIdentifier(_ section: FilterSection) -> String { BrowseFilterMenuText.kindIdentifier(section) }

    /// A row's identifier part (`deck-12`, `tag-orrin_3a__3a_tavel`): the
    /// kind, `-`, then the name with ASCII letters, digits and `-` as they
    /// are and every other scalar as `_<hex>_`, so two names never share one.
    static func rowIdentifier(_ row: BrowseFilterPicker.Row) -> String { rowIdentifier(row.id) }

    static func rowIdentifier(_ id: String) -> String {
        let kind = id.firstIndex(of: ":")
        let prefix = kind.map { String(id[..<$0]) + "-" } ?? ""
        let name = kind.map { id[id.index(after: $0)...] } ?? id[...]
        return prefix + name.unicodeScalars.map { scalar -> String in
            let kept = ("a"..."z").contains(scalar) || ("A"..."Z").contains(scalar) || ("0"..."9").contains(scalar) || scalar == "-"
            return kept ? String(scalar) : "_" + String(scalar.value, radix: 16) + "_"
        }.joined()
    }
}
