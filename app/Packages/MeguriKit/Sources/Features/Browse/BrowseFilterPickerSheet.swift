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
/// row checks or unchecks it. On the iPhone the sheet starts at half
/// height; beside the note page (the opened Duo) it is a centred form, so
/// the deck tree has more width than the list's column.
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
                .onDisappear { if model.filterPicker === picker { model.cancelFilterPicker() } }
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

    var body: some View {
        NavigationStack(path: fieldPath) {
            list
                .navigationTitle(Text(verbatim: BrowseStrings.filterBy(picker.section, locale: locale)))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button(role: .cancel) {
                            model.cancelFilterPicker()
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
        .modifier(BrowseFilterPickerSizing(wide: picker.wide))
        .accessibilityIdentifier("browse.filterPicker.\(BrowseFilterPickerText.kindIdentifier(picker.section))")
    }

    /// Done: the kind's token written; on the list of fields it waits for a field.
    private var done: some ToolbarContent {
        ToolbarItem(placement: .confirmationAction) {
            Button(role: .confirm) {
                model.finishFilterPicker()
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
            if let name = path.last { model.openPickerField(name) } else { picker.closeField() }
        })
    }

    @ViewBuilder private var list: some View {
        let matches = picker.matches { BrowseStrings.value($0, flagNames: model.flagNames, locale: locale) }
        List {
            if picker.section != .fields {
                Section { BrowseFilterPickerNegation(picker: picker) }
            }
            if !picker.loaded {
                ProgressView().frame(maxWidth: .infinity)
            } else if picker.isSearching {
                Section {
                    ForEach(matches) { row in rowView(row, searching: true) }
                } footer: { footer }
            } else {
                if !picker.fixedRows.isEmpty {
                    Section {
                        ForEach(picker.fixedRows) { row in rowView(row, searching: false) }
                    }
                }
                Section {
                    ForEach(picker.visibleRows) { row in rowView(row, searching: false) }
                } footer: { footer }
            }
        }
        .listStyle(.insetGrouped)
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

    /// How many values are chosen (not on the list of fields, which chooses none).
    @ViewBuilder private var footer: some View {
        if picker.section != .fields {
            Text(verbatim: BrowseTouchText.selected(picker.selected.count, locale: locale))
                .accessibilityIdentifier("browse.filterPicker.selectedCount")
        }
    }

    @ViewBuilder private func rowView(_ row: BrowseFilterPicker.Row, searching: Bool) -> some View {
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
                                           title: title(row, value), detail: detail(row, searching: searching))
            }
            // Search results are flat: their depth in the tree is not drawn.
            .padding(.leading, CGFloat(tree ? row.depth : 0) * Spacing.medium)
        }
    }

    private func title(_ row: BrowseFilterPicker.Row, _ value: FilterValue) -> String {
        row.path.isEmpty ? BrowseStrings.value(value, flagNames: model.flagNames, locale: locale) : row.name
    }

    /// A card type's note types; in search results, a deck's or tag's path.
    private func detail(_ row: BrowseFilterPicker.Row, searching: Bool) -> String? {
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

    var body: some View {
        if row.hasChildren {
            triangle
                .overlay {
                    Button { expanded.wrappedValue.toggle() } label: { Color.clear }
                        .buttonStyle(.plain)
                        .frame(width: ControlMetrics.minimumTarget, height: ControlMetrics.minimumTarget)
                        .contentShape(Rectangle())
                        .accessibilityLabel(Text(verbatim: row.path.joined(separator: " › ")))
                        .accessibilityValue(expanded.wrappedValue ? Text("browse.filterPicker.expanded", bundle: .module)
                            : Text("browse.filterPicker.collapsed", bundle: .module))
                        .accessibilityIdentifier("browse.filterPicker.disclosure.\(BrowseFilterPickerText.rowIdentifier(row))")
                }
                .zIndex(1)
        } else {
            triangle.hidden()
        }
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

/// N21.10: a half-height sheet that grows to full height on the iPhone; a
/// centred form-size sheet beside the note page (the opened Duo), where the
/// half-height sheet would span both halves and the fold.
private struct BrowseFilterPickerSizing: ViewModifier {
    let wide: Bool

    func body(content: Content) -> some View {
        if wide {
            content.presentationSizing(.form)
        } else {
            content.presentationDetents([.medium, .large])
        }
    }
}
#endif

/// The picker's identifiers (`area.screen.element.id`, R1964).
enum BrowseFilterPickerText {
    /// The kind in the sheet's identifier: `browse.filterPicker.deck`.
    static func kindIdentifier(_ section: FilterSection) -> String { BrowseFilterMenuText.kindIdentifier(section) }

    /// A row's identifier part: letters, digits, `_` and `-` only (`deck-12`, `tag-orrin--tavel`).
    static func rowIdentifier(_ row: BrowseFilterPicker.Row) -> String {
        String(row.id.unicodeScalars.map { scalar -> Character in
            if scalar == ":" { return "-" }
            let allowed = ("a"..."z").contains(scalar) || ("A"..."Z").contains(scalar) || ("0"..."9").contains(scalar)
                || scalar == "_" || scalar == "-"
            return allowed ? Character(scalar) : "_"
        })
    }
}
