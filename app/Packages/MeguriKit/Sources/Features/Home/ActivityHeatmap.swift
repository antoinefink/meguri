import Activity
import AppModel
import CoreBridge
import DesignSystem
import HeatmapKit
import SwiftUI

/// The heatmap rows' content widths, kept above the views (`AppNavigation.featureState`):
/// a page drawn again (a pushed deck page, a layout switch, a row the list made again)
/// knows its width, so its height and week count are right from its first frame.
@Observable
@MainActor
final class ActivityRowWidths {
    /// Each list has its own row insets, so each keeps its own width.
    enum Page: Hashable { case today, deckList, deck }
    private var rows: [Page: CGFloat] = [:]
    @ObservationIgnored private var lists: [Page: CGFloat] = [:]
    /// Rows of the page on screen now. Two can overlap while one page replaces another
    /// (a pushed deck page, a fold), and their appear and disappear calls come in any order.
    @ObservationIgnored private var mounted: [Page: Int] = [:]

    func row(_ page: Page) -> CGFloat { rows[page] ?? 0 }

    func measuredRow(_ page: Page, _ width: CGFloat) {
        if rows[page] != width { rows[page] = width }
    }

    func rowAppeared(_ page: Page) { mounted[page, default: 0] += 1 }
    func rowLeft(_ page: Page) { mounted[page] = max(0, mounted[page, default: 0] - 1) }

    /// The hosting list's width. When it changes while no row of the page is on screen
    /// (hidden, or the page left), the row's last width no longer holds and the row
    /// measures again when it next shows.
    func measuredList(_ page: Page, _ width: CGFloat) {
        defer { lists[page] = width }
        guard let previous = lists[page], previous != width, mounted[page, default: 0] == 0 else { return }
        rows[page] = nil
    }
}

extension AppNavigation {
    var activityRowWidths: ActivityRowWidths { featureState(ActivityRowWidths.self) { ActivityRowWidths() } }
}

/// The activity heatmap's group (contract N14.11): a header, the grid and one line.
/// It draws only what the store already holds; the page that hosts it loads the scope
/// (`activityLoading`), so the page never waits and a hidden group still refreshes.
struct ActivityHeatmapSection: View {
    let store: ActivityHeatmapStore
    let scope: ActivityScope
    let widths: ActivityRowWidths
    let page: ActivityRowWidths.Page
    let selection: ActivityDaySelection
    var showInBrowse: ((Int, ActivityDays) -> Void)? = nil
    @Environment(\.calendar) private var calendar
    @Environment(\.locale) private var locale
    @Environment(\.layoutDirection) private var layoutDirection
    /// This row's own measurement. The shared width only seeds a new row's first frame:
    /// while two rows of one page overlap (a fold, a layout switch), the one leaving must
    /// not resize the one that stays.
    @State private var measured: CGFloat?

    /// N14.11's fixed squares; Mac Home reveals older weeks as its row grows.
    #if os(macOS)
    static let square = ActivityGrid.Square.mac
    #else
    static let square = ActivityGrid.Square.touch
    #endif
    /// N24.6: the grid and its month labels start at the row's leading edge, under the
    /// header and in line with the summary; the unused width, less than one pitch, trails.
    static let gridAlignment = Alignment.leading

    /// Shared by the view and focused resize checks, including a hidden section's
    /// remeasurement and bounded legacy service coverage.
    struct Presentation {
        let geometry: ActivityGrid.Geometry
        let grid: ActivityGrid?
        let shown: Bool
        let visible: Bool

        init(days: ActivityDays?, width: CGFloat, firstWeekday: Int) {
            let geometry: ActivityGrid.Geometry
            #if os(macOS)
            // A legacy injected service can still return only the bounded window.
            let limit: Int? = days == nil || days?.history != nil ? nil : ActivityGrid.maximumWeeks
            geometry = ActivityGrid.Geometry(width: width, square: ActivityHeatmapSection.square, maximumWeeks: limit)
            #else
            geometry = ActivityGrid.Geometry(width: width, square: ActivityHeatmapSection.square)
            #endif
            self.geometry = geometry
            let grid = days.map {
                if let history = $0.history {
                    ActivityGrid(history: history, weeks: geometry.weeks, todayWeekday: $0.today.weekday,
                                 firstWeekday: firstWeekday)
                } else {
                    ActivityGrid(counts: $0.counts, weeks: geometry.weeks, todayWeekday: $0.today.weekday,
                                 firstWeekday: firstWeekday)
                }
            }
            self.grid = grid
            shown = grid != nil && geometry.weeks > 0
            // Hidden once a result says the days shown hold no review (AH8); until the first
            // result the group keeps its height, so nothing moves when the squares arrive.
            // Before its width is known the row shows only to measure it, and only when the
            // scope has a review anywhere in the queried history: a scope known to be empty never
            // flashes its header.
            visible = if width == 0 {
                days.map { $0.history?.values.contains { $0 > 0 } ?? $0.counts.contains { $0 > 0 } } ?? true
            } else {
                grid?.total != 0
            }
        }
    }

    var body: some View {
        // A shared width cleared by a resize while no row showed (hidden or away) clears
        // this row's too: it shows again to measure, rather than judge by an old width.
        let shared = widths.row(page)
        let width = shared == 0 ? 0 : measured ?? shared
        let days = store.days(scope)
        let presentation = Presentation(days: days, width: width, firstWeekday: calendar.firstWeekday)
        let geometry = presentation.geometry
        let grid = presentation.grid
        let shown = presentation.shown
        if presentation.visible {
            Section {
                VStack(alignment: .leading, spacing: Spacing.xSmall) {
                    // AH9: the months' row. A caption line's height, kept from the first frame
                    // whether or not a label is drawn yet, so the squares never move down.
                    Text(verbatim: "Nov")
                        .font(.caption)
                        .hidden()
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .overlay(alignment: Self.gridAlignment) {
                            if let grid, let days, geometry.weeks > 0 {
                                // The labels run over the grid's own width, not the row's.
                                MonthLabelsView(grid: grid, geometry: geometry, today: days.today)
                                    .frame(width: geometry.width)
                            }
                        }
                    // Only this clear view sizes the row, and it reports the width offered.
                    // The squares sit in its overlay at the geometry's natural width,
                    // so an old width (taken before a fold or in another column) can never
                    // feed itself.
                    Color.clear
                        .frame(maxWidth: .infinity)
                        .frame(height: geometry.height)
                        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: {
                            measured = $0
                            widths.measuredRow(page, $0)
                        }
                        .overlay(alignment: Self.gridAlignment) {
                            if let grid, let days {
                                ActivityGridSquares(grid: grid, geometry: geometry)
                                    .equatable()
                                    .environment(\.layoutDirection, layoutDirection)
                                    .overlay {
                                        ActivityGridInteraction(grid: grid, geometry: geometry, days: days, selection: selection,
                                                                showInBrowse: showInBrowse)
                                            .environment(\.layoutDirection, layoutDirection)
                                    }
                                    .overlay(alignment: .topLeading) {
                                        ActivityGridSelectionMark(grid: grid, geometry: geometry, days: days, selection: selection,
                                                                  rightToLeft: layoutDirection == .rightToLeft)
                                    }
                                    .environment(\.layoutDirection, .leftToRight)
                                    .anchorPreference(key: ActivityDayGridPreference.self, value: .bounds) {
                                        selection.absoluteDay == nil ? nil : $0
                                    }
                            }
                        }
                    summary(grid, weeks: geometry.weeks)
                        .font(.footnote)
                        .quietText()
                        .fixedSize(horizontal: false, vertical: true)
                        .opacity(shown ? 1 : 0)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .onAppear {
                    widths.rowAppeared(page)
                    selection.update(grid: grid, geometry: geometry, days: days)
                }
                .onChange(of: grid) { _, _ in selection.update(grid: grid, geometry: geometry, days: days) }
                .onChange(of: geometry) { _, _ in selection.update(grid: grid, geometry: geometry, days: days) }
                .onChange(of: days) { _, _ in selection.update(grid: grid, geometry: geometry, days: days) }
                .onDisappear { widths.rowLeft(page); selection.clear() }
                // One element: the grid's squares say nothing one by one (N14.11).
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text("Review activity", bundle: .module))
                .accessibilityValue(selection.adjusted ? selection.details(locale: locale).map { Text(verbatim: $0.spoken) }
                                    ?? summary(grid, weeks: geometry.weeks) : summary(grid, weeks: geometry.weeks))
                .accessibilityAdjustableAction { direction in
                    guard let grid, let days else { return }
                    switch direction {
                    case .decrement: selection.adjust(older: true, in: days, grid: grid)
                    case .increment: selection.adjust(older: false, in: days, grid: grid)
                    @unknown default: return
                    }
                }
                .accessibilityActions {
                    if let days, let grid, let day = selection.browseDay(in: days, grid: grid), let showInBrowse {
                        Button { showInBrowse(day, days) } label: { Text("Show in Browse", bundle: .module) }
                    }
                }
                .accessibilityIdentifier("home.activity.grid")
                .accessibilityHidden(!shown)
                .listRowSeparator(.hidden)
            } header: {
                // The secondary token on touch: the system's header grey nearly misses 4.5:1 on the
                // grouped background (accessibility audit).
                Text("Activity", bundle: .module)
                    .quietText()
                    .accessibilityIdentifier("home.activity.header")
                    // No empty header for VoiceOver while the grid is not drawn yet.
                    .accessibilityHidden(!shown)
            }
        }
    }

    private func summary(_ grid: ActivityGrid?, weeks: Int) -> Text {
        Text("\(grid?.total ?? 0) reviews in the last \(weeks) weeks", bundle: .module)
    }
}

/// Weeks as columns, the newest the grid's trailing column; days as rows from the locale's
/// first weekday. The row places the grid at its leading edge.
private struct ActivityGridSquares: View, Equatable {
    let grid: ActivityGrid
    let geometry: ActivityGrid.Geometry
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.colorScheme) private var colorScheme
    nonisolated static func == (lhs: Self, rhs: Self) -> Bool { lhs.grid == rhs.grid && lhs.geometry == rhs.geometry }

    var body: some View {
        HStack(alignment: .top, spacing: geometry.gap) {
            ForEach(0..<grid.weeks, id: \.self) { column in
                VStack(spacing: geometry.gap) {
                    ForEach(0..<7, id: \.self) { row in
                        if let daysAgo = grid.daysAgo(column: column, row: row) {
                            square(daysAgo)
                        } else {
                            // After today: not drawn, the place kept.
                            Color.clear.frame(width: geometry.side, height: geometry.side)
                        }
                    }
                }
            }
        }
    }

    private func square(_ daysAgo: Int) -> some View {
        let shape = RoundedRectangle(cornerRadius: geometry.square.cornerRadius)
        let level = grid.level(daysAgo: daysAgo)
        let increased = contrast == .increased
        return shape
            .fill(Self.style(level: level, increasedContrast: increased, dark: colorScheme == .dark))
            // N24.6: with Increase Contrast the steps lie over the empty day's own fill.
            .background { if increased && level > 0 { shape.fill(.fill.secondary) } }
            #if !os(macOS)
            .overlay {
                if daysAgo == 0 { shape.strokeBorder(.primary, lineWidth: 1) }
            }
            #endif
            .frame(width: geometry.side, height: geometry.side)
    }

    /// The secondary fill for no reviews; the system green at N24.6's fixed opacities for
    /// the levels (`ActivityGrid.opacity`). Green is a decided colour (Antoine, 2026-11-21),
    /// not the accent: it stays green whatever accent the person picks. The system colour
    /// itself adapts to dark mode and Increase Contrast; the opacities follow both too.
    static func style(level: Int, increasedContrast: Bool, dark: Bool) -> AnyShapeStyle {
        guard let opacity = ActivityGrid.opacity(level: level, increasedContrast: increasedContrast, dark: dark) else {
            return AnyShapeStyle(.fill.secondary)
        }
        return AnyShapeStyle(Color.green.opacity(opacity))
    }
}

/// AH9: the months above the grid, in caption secondary text. Drawn, not laid out: which
/// labels fit depends on their measured widths, and the row's height is kept by its
/// host from the first frame whether or not any label is drawn.
private struct MonthLabelsView: View {
    let grid: ActivityGrid
    let geometry: ActivityGrid.Geometry
    let today: ActivityDays.Day
    @Environment(\.locale) private var locale
    @Environment(\.layoutDirection) private var layoutDirection

    var body: some View {
        Canvas { context, size in
            var calendar = Calendar(identifier: .gregorian)
            calendar.locale = locale
            let names = calendar.shortStandaloneMonthSymbols
            guard names.count == 12 else { return }
            #if os(macOS)
            let resolved = names.map { context.resolve(Text(verbatim: $0).font(.caption).foregroundStyle(.secondary)) }
            #else
            let resolved = names.map { context.resolve(Text(verbatim: $0).font(.caption).foregroundStyle(.token(.textSecondary))) }
            #endif
            let labels = grid.monthLabels(year: today.year, month: today.month, day: today.day,
                                          pitch: geometry.pitch, width: size.width,
                                          rightToLeft: layoutDirection == .rightToLeft) {
                // Unbounded, so a label wider than the grid measures as drawn and is left out.
                resolved[$0 - 1].measure(in: CGSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)).width
            }
            // The canvas does not mirror itself; the label positions already are.
            for label in labels {
                context.draw(resolved[label.month - 1], at: CGPoint(x: label.x, y: 0), anchor: .topLeading)
            }
        }
    }
}

extension View {
    /// Loads the page's heatmap scope off the main actor whenever the store says a
    /// refresh is due, and not while a review covers the page. Leaving the page cancels
    /// the load; a page without a heatmap (`store` nil) loads nothing.
    /// It also tells `widths` the list's width, so a group that is not on screen learns of
    /// a rotation, a resize or a fold.
    func activityLoading(_ store: ActivityHeatmapStore?, scope: ActivityScope, active: Bool,
                         widths: ActivityRowWidths?, page: ActivityRowWidths.Page) -> some View {
        task(id: active ? store?.request(scope) : nil) {
            guard active, let store else { return }
            await store.load(store.request(scope))
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width in
            widths?.measuredList(page, width)
        }
    }
}

extension ReviewCollection {
    /// A review covering Home holds the heatmap's refreshes until it ends: its
    /// answers would otherwise ask again after every card. A launch holds them until
    /// its first deck tree: the core's query lane is serial, and a history scan queued
    /// first would delay the deck list (N27.5).
    var heatmapRefreshes: Bool { review == nil && navigation.review == nil && deckTreeRead }
}
