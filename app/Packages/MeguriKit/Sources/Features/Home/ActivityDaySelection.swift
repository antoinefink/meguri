import Activity
import AppModel
import CoreBridge
import DesignSystem
import HeatmapKit
import SwiftUI

/// Kept by each page, below the shell's layout switch. A rollover keeps the selected day.
@Observable @MainActor
final class ActivityDaySelection {
    private(set) var absoluteDay: Int?
    private(set) var pinned = false
    private(set) var adjusted = false
    @ObservationIgnored private(set) var gridFrame: CGRect = .zero
    @ObservationIgnored private(set) var calloutFrame: CGRect = .zero
    @ObservationIgnored var scrolling = false
    private(set) var grid: ActivityGrid?
    private(set) var geometry: ActivityGrid.Geometry?
    private(set) var days: ActivityDays?

    func daysAgo(in days: ActivityDays) -> Int? { absoluteDay.map { Int(days.schedulerDay) - $0 } }

    func select(_ daysAgo: Int?, in days: ActivityDays, pinned: Bool, adjusted: Bool = false) {
        absoluteDay = daysAgo.map { Int(days.schedulerDay) - $0 }
        self.pinned = daysAgo != nil && pinned
        self.adjusted = daysAgo != nil && adjusted
    }

    func clear() { absoluteDay = nil; pinned = false; adjusted = false }

    func updateGridFrame(_ frame: CGRect) {
        if gridFrame != frame { gridFrame = frame }
    }

    func updateCalloutFrame(_ frame: CGRect) {
        if calloutFrame != frame { calloutFrame = frame }
    }

    func adjust(older: Bool, in days: ActivityDays, grid: ActivityGrid) {
        let current = pinned ? daysAgo(in: days) : nil
        let next = current.map { min(grid.oldestDaysAgo, max(0, $0 + (older ? 1 : -1))) } ?? 0
        select(next, in: days, pinned: true, adjusted: true)
    }

    func browseDay(in days: ActivityDays, grid: ActivityGrid) -> Int? {
        guard pinned, let day = daysAgo(in: days), (0...grid.oldestDaysAgo).contains(day),
              grid.count(daysAgo: day) > 0 else { return nil }
        return day
    }

    func update(grid: ActivityGrid?, geometry: ActivityGrid.Geometry, days: ActivityDays?) {
        if let previous = self.days, let days, previous.generation != days.generation { clear() }
        self.grid = grid
        self.geometry = geometry
        self.days = days
        guard let days, let grid, grid.total > 0 else { clear(); return }
        if let day = daysAgo(in: days), !(0...grid.oldestDaysAgo).contains(day) { clear() }
    }

    func details(locale: Locale) -> ActivityDayDetails? {
        guard let days, let grid, let day = daysAgo(in: days), (0...grid.oldestDaysAgo).contains(day),
              let date = ActivityDayDetails.date(year: days.today.year, month: days.today.month, day: days.today.day, daysAgo: day)
        else { return nil }
        let split = days.splits[day] ?? .none
        return ActivityDayDetails(date: date, daysAgo: day, total: Int(grid.count(daysAgo: day)),
                                  new: Int(split.new), learning: Int(split.learning), locale: locale)
    }
}

extension View {
    func activityDayDetails(_ selection: ActivityDaySelection, scope: ActivityScope,
                            showInBrowse: ((ActivityScope, Int, ActivityDays) -> Void)?) -> some View {
        modifier(ActivityDayDetailsOverlay(selection: selection, scope: scope, showInBrowse: showInBrowse))
    }
}

/// No anchor is contributed until a day is selected.
nonisolated struct ActivityDayGridPreference: PreferenceKey {
    static var defaultValue: Anchor<CGRect>? { nil }

    static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
        value = nextValue() ?? value
    }
}

private struct ActivityDayDetailsOverlay: ViewModifier {
    let selection: ActivityDaySelection
    let scope: ActivityScope
    let showInBrowse: ((ActivityScope, Int, ActivityDays) -> Void)?
    @Environment(\.locale) private var locale
    @Environment(\.layoutDirection) private var layoutDirection

    func body(content: Content) -> some View {
        content
            .overlayPreferenceValue(ActivityDayGridPreference.self) { bounds in
                if let bounds {
                    GeometryReader { proxy in
                        if selection.absoluteDay != nil, let details = selection.details(locale: locale), let days = selection.days,
                           let day = selection.daysAgo(in: days), let grid = selection.grid, let geometry = selection.geometry {
                            let container = proxy.size
                            let localGrid = proxy[bounds]
                            let rect = grid.rect(daysAgo: day, geometry: geometry, rightToLeft: layoutDirection == .rightToLeft)
                                .offsetBy(dx: localGrid.minX, dy: localGrid.minY)
                            ActivityDayCallout(details: details, showInBrowse: action(day: day, days: days, count: details.total),
                                               maximumWidth: max(0, container.width - 2 * Spacing.xSmall))
                                .environment(\.layoutDirection, layoutDirection)
                                .fixedSize(horizontal: false, vertical: true)
                                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { selection.updateCalloutFrame($0) }
                                .alignmentGuide(.leading) { dimensions in
                                    -Self.origin(day: rect, grid: localGrid, callout: CGSize(width: dimensions.width, height: dimensions.height),
                                            container: container).x
                                }
                                .alignmentGuide(.top) { dimensions in
                                    -Self.origin(day: rect, grid: localGrid, callout: CGSize(width: dimensions.width, height: dimensions.height),
                                            container: container).y
                                }
                                .allowsHitTesting(selection.pinned)
                                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        }
                    }
                    .onGeometryChange(for: CGRect.self) { proxy in
                        let page = proxy.frame(in: .global)
                        return proxy[bounds].offsetBy(dx: page.minX, dy: page.minY)
                    } action: { selection.updateGridFrame($0) }
                    .environment(\.layoutDirection, .leftToRight)
                }
            }
            .onKeyPress(.escape) {
                guard selection.absoluteDay != nil else { return .ignored }
                selection.clear()
                return .handled
            }
            .simultaneousGesture(SpatialTapGesture(coordinateSpace: .global).onEnded { value in
                guard selection.pinned, !selection.gridFrame.contains(value.location),
                      !selection.calloutFrame.contains(value.location) else { return }
                selection.clear()
            }, including: selection.pinned ? .all : .subviews)
            .onScrollPhaseChange { _, phase in
                selection.scrolling = phase != .idle
                if phase != .idle { selection.clear() }
            }
            .onChange(of: scope) { _, _ in selection.clear() }
            .onDisappear { selection.clear(); selection.scrolling = false }
    }

    private func action(day: Int, days: ActivityDays, count: Int) -> (() -> Void)? {
        guard selection.pinned, count > 0, let showInBrowse else { return nil }
        return { showInBrowse(scope, day, days) }
    }

    nonisolated private static func origin(day: CGRect, grid: CGRect, callout: CGSize, container: CGSize) -> CGPoint {
        #if os(macOS)
        let preferred = ActivityCalloutPlacement.Side.below
        #else
        let preferred = ActivityCalloutPlacement.Side.above
        #endif
        return ActivityCalloutPlacement.origin(day: day, grid: grid, callout: callout, container: container,
                                               preferred: preferred, margin: Spacing.xSmall)
    }
}
