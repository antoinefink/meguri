import AppModel
import CoreBridge
import DesignSystem
import SwiftUI

/// Filter's kinds, in Filter By's order (T12.1), for the Mac's filter bar and the touch one.
enum BrowseFilterKinds {
    static let all: [FilterSection] = [.decks, .tags, .notetypes, .cardTypes, .cardState, .flag, .due, .added, .edited,
                                       .studied, .fields]
}

/// The touch Filter menu's short kinds (V14.3, option D of 2026-11-29):
/// each one's every value in T3's order, and the menu's identifiers
/// (`browse.filterBar.<kind>.<value>`, R1964).
enum BrowseFilterMenuText {
    static func values(_ section: FilterSection) -> [FilterValue] {
        switch section {
        case .cardState: FilterState.allCases.map { .state($0) }
        case .flag: (1...7).map { .flag(UInt8($0)) } + [.noFlag, .anyFlag]
        case .due: FilterDue.allCases.map { .due($0) }
        case .added: FilterPeriod.allCases.map { .added($0) }
        case .edited: FilterPeriod.allCases.map { .edited($0) }
        case .studied: FilterPeriod.allCases.map { .studied($0) }
        default: []
        }
    }

    /// A kind's identifier part: `deck`, `cardState`, `flag`.
    static func kindIdentifier(_ section: FilterSection) -> String {
        switch section {
        case .decks: "deck"
        case .tags: "tag"
        case .notetypes: "notetype"
        case .cardTypes: "cardType"
        case .fields: "field"
        default: "\(section)"
        }
    }

    /// A short kind's value: a flag by its number (No Flag 0, Any Flag
    /// `any`), the others by name (`new`, `today`, `last7Days`).
    static func valueIdentifier(_ value: FilterValue) -> String {
        switch value {
        case .state(let state): "\(state)"
        case .flag(let flag): "\(flag)"
        case .noFlag: "0"
        case .anyFlag: "any"
        case .due(let due): "\(due)"
        case .added(let period), .edited(let period), .studied(let period): "\(period)"
        default: "other"
        }
    }
}

#if os(macOS)

private extension VerticalAlignment {
    nonisolated enum FirstLineCentre: AlignmentID {
        static func defaultValue(in context: ViewDimensions) -> CGFloat { context[VerticalAlignment.center] }
    }
    nonisolated static let firstLineCentre = VerticalAlignment(FirstLineCentre.self)
}

/// The filter bar (N21.2 of 2026-11-24; `search/filter-tokens` T1, T10): the
/// query's tokens in their order, each a menu button with T10's menu, across
/// the table's width and on as many lines as they need; then Filter, which
/// opens a kind's value list in the search field, and at the trailing edge
/// Save Search… (T13) and Clear. It shows while the query has a token.
///
/// Exception to the native contract, for a functional need: macOS fixes the
/// width of the toolbar's search field, so its own tokens scroll out of sight
/// after the second. The tokens are system menu buttons here; the field, its
/// prompt and its suggestions stay the system's.
struct BrowseFilterBar: View {
    let model: BrowseModel

    var body: some View {
        if !model.query.tokens.isEmpty {
            VStack(spacing: 0) {
                HStack(alignment: .firstLineCentre, spacing: Spacing.small) {
                    FlowLayout(spacing: Spacing.xSmall) {
                        ForEach(Array(model.query.tokens.enumerated()), id: \.offset) { index, token in
                            BrowseFilterChip(model: model, index: index, token: token)
                        }
                        addMenu
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Button { model.startSavingSearch() } label: { Text("browse.search.saveSearch", bundle: .module) }
                        .disabled(!model.canSaveSearch)
                        .accessibilityIdentifier("browse.filterBar.save")
                    Button { model.clearField() } label: { Text("browse.filterBar.clear", bundle: .module) }
                        .accessibilityIdentifier("browse.filterBar.clear")
                }
                .buttonStyle(.borderless)
                .controlSize(.small)
                .padding(.horizontal, Spacing.small)
                .padding(.vertical, Spacing.xSmall)
                Divider()
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel(Text("browse.filterBar.label", bundle: .module))
            .accessibilityIdentifier("browse.filterBar")
        }
    }

    private var addMenu: some View {
        Menu {
            ForEach(BrowseFilterKinds.all, id: \.self) { section in
                Button { model.startFilter(section) } label: {
                    Label { Text(verbatim: BrowseStrings.filterBy(section)) } icon: { Image(systemName: section.symbol) }
                }
            }
        } label: {
            Label { Text("browse.filterBar.add", bundle: .module) } icon: { Image(systemName: "plus") }
                .labelStyle(.titleAndIcon)
        }
        .menuStyle(.button)
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityIdentifier("browse.filterBar.add")
    }
}

#endif

/// One token as a menu button: the kind, "is not" after it when negated, then
/// the values; a flag's colour dot; an advanced token's text. Its menu is the
/// token's (T10).
struct BrowseFilterChip: View {
    let model: BrowseModel
    let index: Int
    let token: FilterToken

    var body: some View {
        Menu {
            BrowseTokenMenu(model: model, index: index, token: token)
        } label: {
            Label {
                title
            } icon: {
                if let flag {
                    Image(systemName: "circle.fill").foregroundStyle(BrowseStrings.flagColor(flag))
                }
            }
            .lineLimit(1)
        }
        .menuStyle(.button)
        .buttonStyle(.bordered)
        .buttonBorderShape(.capsule)
        .help(Text(verbatim: spoken))
        .accessibilityLabel(Text(verbatim: spoken))
        .accessibilityIdentifier("browse.search.token.\(index)")
    }

    private var title: Text {
        switch token {
        case .advanced(let text):
            return Text(verbatim: text).foregroundStyle(.secondary)
        case .value(let values, let negated):
            if let duplicates { return Text(verbatim: BrowseFindText.duplicates(field: duplicates.field, groups: duplicates.groups)) }
            guard let kind = token.kind else { return Text(verbatim: "") }
            var label = AttributedString(BrowseStrings.kindLabel(kind, negated: negated) + " ")
            label.foregroundColor = .secondary
            return Text(label + AttributedString(BrowseStrings.values(values, flagNames: model.flagNames)))
        }
    }

    private var flag: UInt8? {
        guard case .value(let values, _) = token else { return nil }
        return values.lazy.compactMap { value -> UInt8? in if case .flag(let flag) = value { flag } else { nil } }.first
    }

    /// The facts of the Duplicates token Find Duplicates made, when this is it (V10).
    private var duplicates: BrowseModel.Duplicates? {
        guard case .value(let values, _) = token, values.count == 1, case .duplicates(let ids) = values[0],
              let info = model.duplicates, info.noteIDs == ids else { return nil }
        return info
    }

    private var spoken: String {
        if let duplicates { return BrowseFindText.duplicates(field: duplicates.field, groups: duplicates.groups) }
        return BrowseStrings.accessibility(token, flagNames: model.flagNames)
    }
}

#if os(macOS)
/// Lays its subviews out leading to trailing and onto a new line when the
/// width is used up; each line's views share its vertical centre.
private struct FlowLayout: Layout {
    let spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(width: proposal.width ?? .infinity, subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let placed = arrange(width: bounds.width, subviews)
        for (subview, frame) in zip(subviews, placed.frames) {
            subview.place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.midY), anchor: .leading,
                          proposal: ProposedViewSize(frame.size))
        }
    }

    func explicitAlignment(of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize,
                           subviews: Subviews, cache: inout ()) -> CGFloat? {
        guard guide == .firstLineCentre, let first = arrange(width: bounds.width, subviews).frames.first else { return nil }
        return bounds.minY + first.midY
    }

    private func arrange(width: CGFloat, _ subviews: Subviews) -> (size: CGSize, frames: [CGRect]) {
        var frames: [CGRect] = [], line: [Int] = []
        var x: CGFloat = 0, y: CGFloat = 0, widest: CGFloat = 0
        func close() {
            let height = line.map { frames[$0].height }.max() ?? 0
            for index in line { frames[index].origin.y = y + (height - frames[index].height) / 2 }
            y += height
            line = []
        }
        for subview in subviews {
            // A view wider than the bar takes the bar's width and truncates.
            let size = subview.sizeThatFits(ProposedViewSize(width: width, height: nil))
            if x > 0, x + size.width > width {
                close()
                x = 0
                y += spacing
            }
            line.append(frames.count)
            frames.append(CGRect(origin: CGPoint(x: x, y: y), size: size))
            widest = max(widest, x + size.width)
            x += size.width + spacing
        }
        close()
        return (CGSize(width: widest, height: y), frames)
    }
}
#endif
