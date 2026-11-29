import CoreBridge
import Foundation
import Observation

/// The touch filter picker (`browser/workspace` V14.3, option D of
/// 2026-11-29): one long kind's values in a sheet (Deck, Tag, Note Type,
/// Card Type, Field), chosen several at a time with Is or Is Not, written
/// to that kind's token only on Done. Nothing here changes the query until
/// then; Cancel leaves it as it was.
@Observable @MainActor
public final class BrowseFilterPicker {
    /// One row of the sheet: a value (a deck and a tag also as a node of
    /// their tree), or a field name, which opens that field's page.
    public nonisolated struct Row: Identifiable, Hashable, Sendable {
        public let id: String
        /// The value a tap selects; nil for a field name.
        public let value: FilterValue?
        /// A field name's row (the Field kind).
        public let field: String?
        /// The name shown in the tree: a deck's or tag's last level(s).
        public let name: String
        /// A deck's or tag's levels; one item for the other kinds.
        public let path: [String]
        /// The note types that have a card type or field (its detail).
        public let notetypes: [Int64]
        /// The levels above it in the tree.
        public let depth: Int
        public let parent: String?
        public internal(set) var hasChildren = false
    }

    /// The kinds whose values are long lists, which open this sheet.
    public nonisolated static let sections: [FilterSection] = [.decks, .tags, .notetypes, .cardTypes, .fields]

    public let section: FilterSection
    /// Current Deck, Untagged: first, in their own group.
    public private(set) var fixedRows: [Row] = []
    /// The names, in the tree's order (each node before its children).
    public private(set) var rows: [Row] = []
    public private(set) var loaded = false
    public private(set) var failed = false
    /// The values Done writes, in their order: the token's own first, new ones after.
    public private(set) var selected: [FilterValue]
    public private(set) var negated: Bool
    public var searchText = ""
    /// The tree's open nodes, by row id.
    public private(set) var expanded: Set<String> = []
    // The Field kind's page.
    /// The field whose page shows; nil on the list of fields.
    public private(set) var field: String?
    /// The field's Contains text: its token's Contains values joined as
    /// shown; Done replaces them all with it once it is edited.
    public var containsText = ""
    /// What `containsText` showed when the page opened.
    @ObservationIgnored private var containsShown = ""
    public var isEmpty = false
    public var hasContent = false
    @ObservationIgnored private var fieldValues: [FilterValue] = []

    init(section: FilterSection, query: FilterQuery) {
        self.section = section
        let token = Self.kind(of: section).flatMap { kind in query.tokens.first { $0.kind == kind } }
        if case .value(let values, let negated)? = token {
            selected = values
            self.negated = negated
        } else {
            selected = []
            negated = false
        }
    }

    /// The token kind the sheet writes; nil for Field, whose kind is the
    /// field shown.
    nonisolated static func kind(of section: FilterSection) -> FilterKind? {
        switch section {
        case .decks: .deck
        case .tags: .tag
        case .notetypes: .notetype
        case .cardTypes: .cardType
        default: nil
        }
    }

    /// The kind Done writes: the section's, or the field's whose page shows.
    public var kind: FilterKind? {
        if section == .fields { return field.map { .field($0) } }
        return Self.kind(of: section)
    }

    // MARK: Rows

    /// The kind's rows as the core lists them (T12.1's value list).
    func load(_ values: [FilterSuggestionRow]) {
        var fixed: [Row] = [], named: [(row: Row, path: [String])] = []
        for value in values {
            switch value {
            case .value(let value):
                if let path = Self.path(value) {
                    named.append((Self.row(value, path: path), path))
                } else {
                    fixed.append(Row(id: Self.id(value), value: value, field: nil, name: "", path: [], notetypes: [], depth: 0,
                                     parent: nil))
                }
            case .cardType(let value, let notetypes):
                guard case .cardType(let name) = value else { continue }
                named.append((Row(id: Self.id(value), value: value, field: nil, name: name, path: [name], notetypes: notetypes,
                                  depth: 0, parent: nil), [name]))
            case .field(let name, let notetypes):
                named.append((Row(id: "field:\(name)", value: nil, field: name, name: name, path: [name], notetypes: notetypes,
                                  depth: 0, parent: nil), [name]))
            default:
                continue
            }
        }
        fixedRows = fixed
        rows = Self.tree(named)
        // A deck or note type chosen is the value as the core reads it now (a deck's
        // subdecks and name, a note type's name), by its id; one no row offers stays.
        var current: [String: FilterValue] = [:]
        for row in fixed + named.map(\.row) {
            if let value = row.value { current[Self.id(value)] = value }
        }
        selected = selected.map { current[Self.id($0)] ?? $0 }
        // The values chosen stay in sight: their nodes' parents start open.
        let parents = Dictionary(rows.map { ($0.id, $0.parent) }, uniquingKeysWith: { first, _ in first })
        for value in selected {
            var parent = parents[Self.id(value)] ?? nil
            while let id = parent {
                expanded.insert(id)
                parent = parents[id] ?? nil
            }
        }
        loaded = true
    }

    func loadFailed() {
        failed = true
        loaded = true
    }

    /// A deck's levels or a tag's; a note type's name; nil for Current
    /// Deck and Untagged, which are not names.
    private nonisolated static func path(_ value: FilterValue) -> [String]? {
        switch value {
        case .deck(_, let native, _): native.components(separatedBy: "\u{1F}")
        case .tag(let name): name.components(separatedBy: "::")
        case .notetype(_, let name): [name]
        case .cardType(let name): [name]
        default: nil
        }
    }

    private nonisolated static func row(_ value: FilterValue, path: [String]) -> Row {
        Row(id: id(value), value: value, field: nil, name: path.last ?? "", path: path, notetypes: [], depth: 0, parent: nil)
    }

    nonisolated static func id(_ value: FilterValue) -> String {
        switch value {
        case .deck(let id, _, _): "deck:\(id)"
        case .currentDeck: "currentDeck"
        case .tag(let name): "tag:\(name)"
        case .untagged: "untagged"
        case .notetype(let id, _): "notetype:\(id)"
        case .cardType(let name): "cardType:\(name)"
        default: "\(value)"
        }
    }

    /// The names as a tree, in the core's order: a node's parent is the
    /// longest of its leading levels that is a name too (a level with no
    /// name of its own stays in the child's name), and each node comes
    /// before its children.
    private nonisolated static func tree(_ named: [(row: Row, path: [String])]) -> [Row] {
        let byPath = Dictionary(named.enumerated().map { ($0.element.path, $0.offset) }, uniquingKeysWith: { first, _ in first })
        var parent: [Int: Int] = [:], children: [Int: [Int]] = [:], roots: [Int] = []
        for (index, item) in named.enumerated() {
            let found = (1..<max(item.path.count, 1)).reversed().lazy.compactMap { byPath[Array(item.path.prefix($0))] }.first
            if let found, found != index {
                parent[index] = found
                children[found, default: []].append(index)
            } else {
                roots.append(index)
            }
        }
        var out: [Row] = []
        func visit(_ index: Int, depth: Int) {
            let item = named[index]
            let above = parent[index].map { named[$0].path.count } ?? 0
            let kids = children[index] ?? []
            out.append(Row(id: item.row.id, value: item.row.value, field: item.row.field,
                           name: item.path.dropFirst(above).joined(separator: "::"), path: item.path, notetypes: item.row.notetypes,
                           depth: depth, parent: parent[index].map { named[$0].row.id }, hasChildren: !kids.isEmpty))
            kids.forEach { visit($0, depth: depth + 1) }
        }
        roots.forEach { visit($0, depth: 0) }
        return out
    }

    /// The tree's rows whose parents are all open.
    public var visibleRows: [Row] {
        var shown: [Row] = [], open: Set<String> = []
        for row in rows where row.parent.map({ open.contains($0) }) ?? true {
            shown.append(row)
            if expanded.contains(row.id) { open.insert(row.id) }
        }
        return shown
    }

    public func isExpanded(_ row: Row) -> Bool { expanded.contains(row.id) }

    public func setExpanded(_ row: Row, _ open: Bool) {
        if open { expanded.insert(row.id) } else { expanded.remove(row.id) }
    }

    /// The search field holds text: the rows show as a flat list of matches.
    public var isSearching: Bool { !searchText.trimmingCharacters(in: .whitespaces).isEmpty }

    /// The rows matching the search text: Current Deck and Untagged by
    /// `label`, the names by any of their levels, in the tree's order.
    public func matches(label: (FilterValue) -> String) -> [Row] {
        let text = searchText.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return [] }
        let fixed = fixedRows.filter { row in row.value.map { label($0).localizedStandardContains(text) } ?? false }
        return fixed + rows.filter { $0.path.joined(separator: "::").localizedStandardContains(text) }
    }

    // MARK: Choosing

    public func isSelected(_ value: FilterValue) -> Bool {
        selected.contains { $0.isSameValue(value) }
    }

    /// Untagged never stands in an is-not token (T10): while Is Not is
    /// chosen, it cannot be chosen.
    public func canSelect(_ value: FilterValue) -> Bool {
        !(negated && value.isOneSided)
    }

    /// A tap on a value's row: chosen, or no longer chosen.
    public func toggle(_ value: FilterValue) {
        if let index = selected.firstIndex(where: { $0.isSameValue(value) }) {
            selected.remove(at: index)
        } else if canSelect(value) {
            selected.append(value)
        }
    }

    /// T10: Is Not is disabled while Untagged is chosen.
    public var canNegate: Bool {
        !selected.contains { $0.isOneSided }
    }

    public func setNegated(_ negated: Bool) {
        guard !negated || canNegate else { return }
        self.negated = negated
    }

    /// The Field kind: the page of `name`, filled from its token when the
    /// query has one; its Contains values show joined by `joiner` (" or ").
    public func openField(_ name: String, in query: FilterQuery, joiner: String) {
        field = name
        if case .value(let values, let negated)? = query.tokens.first(where: { $0.kind == .field(name) }) {
            fieldValues = values
            self.negated = negated
        } else {
            fieldValues = []
            negated = false
        }
        containsText = fieldValues.compactMap { value -> String? in
            if case .field(_, .contains(let text)) = value { text } else { nil }
        }.joined(separator: joiner)
        containsShown = containsText
        isEmpty = fieldValues.contains(.field(name, .empty))
        hasContent = fieldValues.contains(.field(name, .hasContent))
    }

    /// Back from a field's page to the list of fields.
    public func closeField() {
        field = nil
        fieldValues = []
        negated = false
    }

    /// Done writes something: always, but on the list of fields, which has
    /// nothing chosen yet.
    public var canFinish: Bool { kind != nil }

    /// The values Done writes for the shown field: its token's, with Is Empty
    /// and Has Content as the toggles say. Contains: the token's own values
    /// while the text is as it showed them; once edited, the text replaces
    /// them all, as one Contains where the first stood (an empty text, which
    /// T3.1 refuses, removes them).
    private func fieldTokenValues(_ name: String) -> [FilterValue] {
        var values = fieldValues
        if containsText != containsShown {
            let text = containsText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "" : containsText
            let isContains: (FilterValue) -> Bool = { if case .field(_, .contains) = $0 { true } else { false } }
            let first = values.firstIndex(where: isContains)
            values.removeAll(where: isContains)
            if !text.isEmpty { values.insert(.field(name, .contains(text)), at: min(first ?? values.count, values.count)) }
        }
        for (test, on) in [(FilterFieldTest.empty, isEmpty), (.hasContent, hasContent)] {
            let value = FilterValue.field(name, test)
            if on, !values.contains(value) { values.append(value) }
            if !on { values.removeAll { $0 == value } }
        }
        return values
    }

    /// Done: `query` with this kind's token made of the values chosen and
    /// Is or Is Not, where the token stood (after the others when there was
    /// none); nothing chosen removes it. Every other token and the text stay.
    public func applied(to query: FilterQuery) -> FilterQuery {
        guard let kind else { return query }
        let values: [FilterValue] = if case .field(let name) = kind { fieldTokenValues(name) } else { selected }
        var next = query
        let index = next.tokens.firstIndex { $0.kind == kind }
        guard !values.isEmpty else {
            if let index { next.tokens.remove(at: index) }
            return next
        }
        let token = FilterToken.value(values, negated: negated && !values.contains { $0.isOneSided })
        if let index { next.tokens[index] = token } else { next.tokens.append(token) }
        return next
    }
}

/// The touch filter bar's Filter menu and picker (V14.3, option D of
/// 2026-11-29): short kinds as submenus of their values, long kinds in the
/// picker sheet. Every change goes through the query's own rules (T2, T10).
extension BrowseModel {
    /// A short kind's submenu: the value shows checked while it is in its
    /// kind's token, is or is not.
    public func menuValueChecked(_ value: FilterValue) -> Bool {
        query.tokens.contains { token in
            guard case .value(let values, _) = token, token.kind == value.kind else { return false }
            return values.contains { $0.isSameValue(value) }
        }
    }

    /// A short kind's submenu item: the value leaves its kind's token when
    /// it is there (a token left empty goes); otherwise it joins it (is {v}
    /// when there is none). No Flag, Any Flag and Untagged into an is-not
    /// token make it is {v} (T10).
    public func toggleMenuValue(_ value: FilterValue) {
        pendingSearch = nil
        if let index = query.tokens.firstIndex(where: { $0.kind == value.kind }),
           case .value(let values, _) = query.tokens[index], values.contains(where: { $0.isSameValue(value) }) {
            toggle(value, in: index)
        } else {
            setQuery(query.adding(value))
        }
    }

    /// A long kind from Filter, or a chip's Add Another: the picker opens on
    /// the query's token of that kind, and its rows are read.
    public func startFilterPicker(_ section: FilterSection) {
        guard BrowseFilterPicker.sections.contains(section) else { return }
        let picker = BrowseFilterPicker(section: section, query: query)
        filterPicker = picker
        readRows(of: picker)
        presentFilterPicker?()
    }

    /// The picker's rows. A read that lands after the collection changed (a
    /// new epoch) is of the old one: the rows are read again for the current
    /// one while the sheet still shows that picker, so it never stays loading.
    private func readRows(of picker: BrowseFilterPicker) {
        let epoch = epoch, backend = backend
        Task {
            let rows = try? await backend.values(picker.section)
            guard filterPicker === picker else { return }
            guard self.epoch == epoch else { return readRows(of: picker) }
            if let rows { picker.load(rows) } else { picker.loadFailed() }
        }
    }

    /// The picker's Field page for `name`; `joiner` joins its Contains values as shown.
    public func openPickerField(_ name: String, joiner: String = ", ") {
        filterPicker?.openField(name, in: query, joiner: joiner)
    }

    /// Done on the sheet of `picker`: its kind's token written as it says.
    /// A sheet whose picker is no longer the model's (another one opened, the
    /// collection replaced) writes nothing.
    public func finishFilterPicker(_ picker: BrowseFilterPicker) {
        guard filterPicker === picker else { return }
        filterPicker = nil
        pendingSearch = nil
        let next = picker.applied(to: query)
        if next != query { setQuery(next) }
    }

    /// Cancel, or the sheet swiped away: nothing changes. Only the sheet of
    /// the model's own picker lets it go.
    public func cancelFilterPicker(_ picker: BrowseFilterPicker) {
        guard filterPicker === picker else { return }
        filterPicker = nil
    }
}
