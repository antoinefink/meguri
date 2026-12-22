import Activity
import CoreBridge
import HeatmapKit
import SwiftUI

/// One hit area; selecting a day never rebuilds the squares.
struct ActivityGridInteraction: View {
    let grid: ActivityGrid
    let geometry: ActivityGrid.Geometry
    let days: ActivityDays
    let selection: ActivityDaySelection
    @Environment(\.layoutDirection) private var layoutDirection
    #if !os(macOS)
    @FocusState private var focused: Bool
    #endif
    @State private var slide = ActivitySlideSelection()
    #if os(macOS)
    @State private var hoverPoint: CGPoint?
    #endif

    var body: some View {
        Rectangle().fill(.clear).contentShape(Rectangle())
            .onContinuousHover(coordinateSpace: .local) { phase in
                #if os(macOS)
                switch phase {
                case let .active(point):
                    let moved = hoverPoint != point
                    hoverPoint = point
                    guard moved else { return }
                case .ended: hoverPoint = nil
                }
                #endif
                guard !selection.pinned, !selection.scrolling else { return }
                switch phase {
                case let .active(point): selection.select(day(at: point), in: days, pinned: false)
                case .ended: selection.clear()
                }
            }
            .onTapGesture(coordinateSpace: .local) { point in
                let day = day(at: point)
                selection.select(selection.pinned && day == selection.daysAgo(in: days) ? nil : day, in: days, pinned: true)
                #if !os(macOS)
                if selection.pinned { focused = true }
                #endif
            }
            #if os(iOS)
            .gesture(ActivitySlideGesture(changed: { point in
                if let day = slide.changed(day(at: point), current: selection.daysAgo(in: days)) {
                    selection.select(day, in: days, pinned: false)
                }
            }, ended: { point in
                selection.select(slide.finish(day(at: point), current: selection.daysAgo(in: days)), in: days, pinned: true)
                if selection.pinned { focused = true }
            }, cancelled: {
                selection.select(slide.finish(current: selection.daysAgo(in: days)), in: days, pinned: true)
                if selection.pinned { focused = true }
            }))
            #endif
            #if os(macOS)
            .focusable(interactions: .activate)
            #else
            .focusable()
            .focused($focused)
            #endif
            .onKeyPress(.leftArrow) { move(.left) }
            .onKeyPress(.rightArrow) { move(.right) }
            .onKeyPress(.upArrow) { move(.up) }
            .onKeyPress(.downArrow) { move(.down) }
            .onKeyPress(.escape) {
                guard selection.absoluteDay != nil else { return .ignored }
                selection.clear()
                return .handled
            }
            .onKeyPress(.return) { handleReturn() }
            .accessibilityHidden(true)
    }

    func handleReturn() -> KeyPress.Result {
        selection.pinned ? .handled : .ignored
    }

    private func day(at point: CGPoint) -> Int? {
        grid.daysAgo(at: point, geometry: geometry, rightToLeft: layoutDirection == .rightToLeft)
    }

    func move(_ key: ActivityGrid.Key) -> KeyPress.Result {
        selection.move(key, in: days, grid: grid, rightToLeft: layoutDirection == .rightToLeft)
    }
}

/// Reads only the selection, separately from the 371 squares.
struct ActivityGridSelectionMark: View {
    let grid: ActivityGrid
    let geometry: ActivityGrid.Geometry
    let days: ActivityDays
    let selection: ActivityDaySelection
    let rightToLeft: Bool

    var body: some View {
        if let day = selection.daysAgo(in: days), (0...grid.oldestDaysAgo).contains(day) {
            let rect = grid.rect(daysAgo: day, geometry: geometry, rightToLeft: rightToLeft)
            RoundedRectangle(cornerRadius: geometry.square.cornerRadius + 1)
                .strokeBorder(.primary, lineWidth: 2)
                .frame(width: geometry.side + 4, height: geometry.side + 4)
                .offset(x: rect.minX - 2, y: rect.minY - 2)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
    }
}
