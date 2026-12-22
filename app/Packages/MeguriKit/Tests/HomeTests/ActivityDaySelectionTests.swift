import CoreBridge
import Foundation
import HeatmapKit
import Observation
import Synchronization
import SwiftUI
import Testing
@testable import Home
#if os(macOS)
import AppKit
#endif

@MainActor @Suite struct ActivityDaySelectionTests {
    private func days(_ schedulerDay: UInt32) -> ActivityDays {
        ActivityDays(generation: 1, schedulerDay: schedulerDay, nextDayAt: 0,
                     today: .init(year: 2026, month: 11, day: 14 + Int(schedulerDay) - 100, weekday: ((Int(schedulerDay) - 100 + 6) % 7) + 1),
                     counts: [UInt32](repeating: 1, count: 371))
    }

    #if os(macOS)
    private final class OverlayFrames {
        var container: CGRect = .zero
    }

    /// N14.11: exercise the overlay's actual modifier chain, including frame tracking.
    /// The placement function's own tests cannot see a modifier dropping the guides.
    @Test(arguments: [false, true])
    func theHostedCalloutReportsItsPlacedPanelFrame(rightToLeft: Bool) async throws {
        let selection = ActivityDaySelection()
        let days = days(100)
        let geometry = ActivityGrid.Geometry(width: 300, square: .mac)
        let grid = ActivityGrid(counts: days.counts, weeks: geometry.weeks,
                                todayWeekday: days.today.weekday, firstWeekday: 2)
        let selectedDay = 10
        selection.update(grid: grid, geometry: geometry, days: days)
        selection.select(selectedDay, in: days, pinned: true)
        let frames = OverlayFrames()
        let size = CGSize(width: 400, height: 700)
        let view = Color.clear
            .frame(width: geometry.width, height: geometry.height)
            .anchorPreference(key: ActivityDayGridPreference.self, value: .bounds) { $0 }
            .padding(.leading, 40)
            .padding(.top, 260)
            .frame(width: size.width, height: size.height, alignment: .topLeading)
            .accessibilityIdentifier("home.collection.screen")
            .activityDayDetails(selection, scope: .collection)
            .environment(\.layoutDirection, rightToLeft ? .rightToLeft : .leftToRight)
            .environment(\.locale, Locale(identifier: "en_GB"))
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frames.container = $0 }
        // Same off-screen host as ReviewLayoutTests; never order this window in.
        let window = NSWindow(contentRect: CGRect(origin: CGPoint(x: -30_000, y: -30_000), size: size),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let hosting = NSHostingView(rootView: view)
        hosting.frame = CGRect(origin: .zero, size: size)
        window.contentView = hosting
        // Yield only while the host delivers the first geometry reports; no assertion retries.
        for _ in 0..<100 {
            hosting.layoutSubtreeIfNeeded()
            if !frames.container.isEmpty && !selection.gridFrame.isEmpty && !selection.calloutFrame.isEmpty { break }
            try await Task.sleep(for: .milliseconds(10))
        }
        try #require(!frames.container.isEmpty && !selection.gridFrame.isEmpty && !selection.calloutFrame.isEmpty)
        let panel = selection.calloutFrame
        let day = grid.rect(daysAgo: selectedDay, geometry: geometry, rightToLeft: rightToLeft)
            .offsetBy(dx: selection.gridFrame.minX, dy: selection.gridFrame.minY)
        #expect(frames.container.contains(panel))
        #expect(panel.width < frames.container.width && panel.height < frames.container.height / 2)
        #expect(panel.minX >= selection.gridFrame.minX)
        #expect(panel.maxX <= selection.gridFrame.maxX)
        // Span the day's centre, or meet the grid edge on that side.
        #expect(panel.minX <= day.midX || abs(panel.minX - selection.gridFrame.minX) < 1)
        #expect(panel.maxX >= day.midX || abs(panel.maxX - selection.gridFrame.maxX) < 1)
        #expect(!panel.intersects(day))
        // Both sides have room: the Mac must choose below the whole grid.
        // With tracking between the guides and frame, the panel instead lands at the page origin.
        #expect(panel.minY > selection.gridFrame.maxY)
    }
    #endif

    @Test func aRolloverKeepsTheAbsoluteSchedulerDay() {
        let selection = ActivityDaySelection()
        let today = days(100), tomorrow = days(101)
        let geometry = ActivityGrid.Geometry(width: 34, square: .mac)
        let grid = ActivityGrid(counts: today.counts, weeks: geometry.weeks, todayWeekday: today.today.weekday, firstWeekday: 2)
        selection.update(grid: grid, geometry: geometry, days: today)
        selection.select(3, in: today, pinned: true)
        let title = selection.details(locale: Locale(identifier: "en_GB"))?.title
        #expect(selection.absoluteDay == 97)
        let next = ActivityGrid(counts: tomorrow.counts, weeks: geometry.weeks, todayWeekday: tomorrow.today.weekday, firstWeekday: 2)
        selection.update(grid: next, geometry: geometry, days: tomorrow)
        #expect(selection.daysAgo(in: tomorrow) == 4)
        #expect(selection.details(locale: Locale(identifier: "en_GB"))?.title == title)
        #expect(selection.pinned)
    }

    @Test func aResizeDropsADayThatIsNoLongerShown() {
        let selection = ActivityDaySelection()
        let days = days(100)
        selection.select(20, in: days, pinned: true)
        let geometry = ActivityGrid.Geometry(width: 34, square: .mac)
        let grid = ActivityGrid(counts: days.counts, weeks: geometry.weeks, todayWeekday: 7, firstWeekday: 2)
        selection.update(grid: grid, geometry: geometry, days: days)
        #expect(selection.absoluteDay == nil && !selection.pinned)
        selection.select(2, in: days, pinned: true)
        selection.update(grid: grid, geometry: geometry, days: days)
        #expect(selection.daysAgo(in: days) == 2 && selection.pinned)
    }

    @Test(arguments: [false, true])
    func theFirstAdjustmentSelectsTodayThenMovesAndStopsAtTheEnds(older: Bool) {
        let selection = ActivityDaySelection()
        let days = days(100)
        let grid = ActivityGrid(counts: days.counts, weeks: 3, todayWeekday: 7, firstWeekday: 2)
        selection.adjust(older: older, in: days, grid: grid)
        #expect(selection.daysAgo(in: days) == 0)
        #expect(selection.pinned && selection.adjusted)
        selection.adjust(older: true, in: days, grid: grid)
        #expect(selection.daysAgo(in: days) == 1)
        selection.adjust(older: false, in: days, grid: grid)
        selection.adjust(older: false, in: days, grid: grid)
        #expect(selection.daysAgo(in: days) == 0)
        for _ in 0...grid.oldestDaysAgo { selection.adjust(older: true, in: days, grid: grid) }
        #expect(selection.daysAgo(in: days) == grid.oldestDaysAgo)
    }

    @Test func aHoverDoesNotStartAnAdjustmentButAPinDoes() {
        let selection = ActivityDaySelection()
        let days = days(100)
        let grid = ActivityGrid(counts: days.counts, weeks: 3, todayWeekday: 7, firstWeekday: 2)
        selection.select(4, in: days, pinned: false)
        selection.adjust(older: true, in: days, grid: grid)
        #expect(selection.daysAgo(in: days) == 0 && selection.adjusted && selection.pinned)
        selection.select(4, in: days, pinned: true)
        selection.adjust(older: true, in: days, grid: grid)
        #expect(selection.daysAgo(in: days) == 5 && selection.adjusted && selection.pinned)
    }

    @Test func aWeekStartChangeMovesTheAnchorRowAndKeepsTheDate() throws {
        let selection = ActivityDaySelection()
        let days = days(100)
        let geometry = ActivityGrid.Geometry(width: 100, square: .mac)
        let first = ActivityGrid(counts: days.counts, weeks: geometry.weeks, todayWeekday: days.today.weekday, firstWeekday: 2)
        selection.update(grid: first, geometry: geometry, days: days)
        selection.select(0, in: days, pinned: true)
        let second = ActivityGrid(counts: days.counts, weeks: geometry.weeks, todayWeekday: days.today.weekday, firstWeekday: 7)
        selection.update(grid: second, geometry: geometry, days: days)
        let current = try #require(selection.grid)
        #expect(current == second && current.todayRow != first.todayRow)
        #expect(selection.daysAgo(in: days) == 0 && selection.pinned)
        #expect(current.rect(daysAgo: 0, geometry: geometry).minY != first.rect(daysAgo: 0, geometry: geometry).minY)
    }

    @Test func returnIsConsumedForEveryPinnedDay() {
        let selection = ActivityDaySelection()
        let days = days(100)
        let geometry = ActivityGrid.Geometry(width: 100, square: .mac)
        let grid = ActivityGrid(counts: [0, 3], weeks: geometry.weeks, todayWeekday: 7, firstWeekday: 2)
        let interaction = ActivityGridInteraction(grid: grid, geometry: geometry, days: days, selection: selection)
        #expect(interaction.handleReturn() == .ignored)
        selection.select(1, in: days, pinned: false)
        #expect(interaction.handleReturn() == .ignored)
        for day in [0, 1] {
            selection.select(day, in: days, pinned: true)
            #expect(interaction.handleReturn() == .handled)
            #expect(selection.daysAgo(in: days) == day && selection.pinned)
        }
        selection.clear()
        #expect(interaction.handleReturn() == .ignored)
    }

    @Test(arguments: [false, true])
    func arrowKeysPinAndSpeakTheDayAndClearingRestoresTheSummary(initiallyPinned: Bool) throws {
        let selection = ActivityDaySelection()
        let days = days(100)
        let geometry = ActivityGrid.Geometry(width: 100, square: .mac)
        let grid = ActivityGrid(counts: days.counts, weeks: geometry.weeks, todayWeekday: days.today.weekday, firstWeekday: 2)
        selection.update(grid: grid, geometry: geometry, days: days)
        let interaction = ActivityGridInteraction(grid: grid, geometry: geometry, days: days, selection: selection)
        selection.select(14, in: days, pinned: initiallyPinned)
        #expect(!selection.adjusted)
        #expect(interaction.move(.left) == .handled)
        #expect(selection.daysAgo(in: days) == 21)
        #expect(selection.pinned && selection.adjusted)
        let first = try #require(selection.details(locale: Locale(identifier: "en_US")))
        #expect(first.spoken == "Sat, Oct 24, 2026: 1 review, 0 new, 0 learning, 1 review")
        #expect(interaction.move(.down) == .handled)
        #expect(selection.daysAgo(in: days) == 20)
        #expect(selection.pinned && selection.adjusted)
        #expect(selection.details(locale: Locale(identifier: "en_US"))?.spoken
                == "Sun, Oct 25, 2026: 1 review, 0 new, 0 learning, 1 review")
        selection.clear()
        #expect(!selection.pinned && !selection.adjusted)
        #expect(interaction.handleReturn() == .ignored)
        #expect(interaction.move(.up) == .handled)
        #expect(selection.daysAgo(in: days) == 0 && selection.adjusted && selection.pinned)
        selection.select(2, in: days, pinned: true)
        #expect(!selection.adjusted)
    }

    @Test func pendingPagesKeepTheirOwnIdentifiers() {
        let collection = HomePendingPage(grouped: false)
        let today = HomePendingPage(grouped: true, identifier: "home.today.pending")
        #expect(collection.identifier == "home.collection.pending")
        #expect(collection.progressIdentifier == "home.collection.pending.progress")
        #expect(today.identifier == "home.today.pending")
        #expect(today.progressIdentifier == "home.today.pending.progress")
    }

    @Test(arguments: [false, true])
    func pageKeysActOnlyOnPinnedDays(rightToLeft: Bool) {
        let selection = ActivityDaySelection()
        let days = days(100)
        let geometry = ActivityGrid.Geometry(width: 100, square: .mac)
        let grid = ActivityGrid(counts: days.counts, weeks: geometry.weeks, todayWeekday: 7, firstWeekday: 2)
        selection.update(grid: grid, geometry: geometry, days: days)
        let keys: [KeyEquivalent] = [.leftArrow, .rightArrow, .upArrow, .downArrow, .escape, .return, "s"]
        for hoveredDay in [nil, 14] as [Int?] {
            selection.select(hoveredDay, in: days, pinned: false)
            for key in keys {
                #expect(selection.handleKey(key, rightToLeft: rightToLeft) == .ignored)
                #expect(selection.daysAgo(in: days) == hoveredDay && !selection.pinned && !selection.adjusted)
            }
        }
        selection.select(14, in: days, pinned: true)
        #expect(selection.handleKey(.leftArrow, rightToLeft: rightToLeft) == .handled)
        #expect(selection.daysAgo(in: days) == (rightToLeft ? 7 : 21))
        #expect(selection.pinned && selection.adjusted)
        #expect(selection.handleKey(.rightArrow, rightToLeft: rightToLeft) == .handled)
        #expect(selection.daysAgo(in: days) == 14)
        #expect(selection.handleKey(.upArrow, rightToLeft: rightToLeft) == .handled)
        #expect(selection.daysAgo(in: days) == 15)
        #expect(selection.handleKey(.downArrow, rightToLeft: rightToLeft) == .handled)
        #expect(selection.daysAgo(in: days) == 14)
        #expect(selection.handleKey(.return, rightToLeft: rightToLeft) == .handled)
        #expect(selection.daysAgo(in: days) == 14 && selection.pinned && selection.adjusted)
        #expect(selection.handleKey("s", rightToLeft: rightToLeft) == .ignored)
        #expect(selection.handleKey(.escape, rightToLeft: rightToLeft) == .handled)
        #expect(selection.absoluteDay == nil && !selection.pinned && !selection.adjusted)
        #expect(selection.handleKey(.return, rightToLeft: rightToLeft) == .ignored)
    }

    @Test(arguments: [
        (CGPoint(x: 150, y: 170), false),
        (CGPoint(x: 1, y: 121), false),
        (CGPoint(x: 299, y: 219), false),
        (CGPoint(x: 160, y: 310), false),
        (CGPoint(x: 41, y: 251), false),
        (CGPoint(x: 279, y: 369), false),
        (CGPoint(x: 160, y: 235), true),
        (CGPoint(x: 39, y: 310), true),
        (CGPoint(x: 281, y: 310), true),
        (CGPoint(x: 160, y: 371), true),
        (CGPoint(x: 301, y: 170), true),
        (CGPoint(x: 150, y: 119), true)
    ])
    func onlyTapsOutsideTheGridAndCalloutReleaseAPinnedDay(point: CGPoint, unpins: Bool) {
        let selection = ActivityDaySelection()
        let days = days(100)
        selection.updateGridFrame(CGRect(x: 0, y: 120, width: 300, height: 100))
        selection.updateCalloutFrame(CGRect(x: 40, y: 250, width: 240, height: 120))
        selection.select(3, in: days, pinned: true)
        selection.dismissIfOutside(at: point)
        #expect(selection.pinned == !unpins)
        #expect(selection.daysAgo(in: days) == (unpins ? nil : 3))
    }

    @Test func anOutsideTapLeavesAHoverAloneAndAClearedCalloutProtectsNoArea() {
        let selection = ActivityDaySelection()
        let days = days(100)
        let point = CGPoint(x: 160, y: 310)
        selection.select(3, in: days, pinned: false)
        selection.dismissIfOutside(at: point)
        #expect(selection.daysAgo(in: days) == 3 && !selection.pinned)
        selection.updateCalloutFrame(CGRect(x: 40, y: 250, width: 240, height: 120))
        selection.clear()
        #expect(selection.calloutFrame == .zero)
        selection.select(3, in: days, pinned: true)
        selection.dismissIfOutside(at: point)
        #expect(selection.absoluteDay == nil && !selection.pinned)
    }

    @Test func hitFramesAndScrollPhaseDoNotInvalidateSelectionObservers() {
        let selection = ActivityDaySelection()
        let changed = Mutex(false)
        withObservationTracking {
            _ = selection.gridFrame
            _ = selection.calloutFrame
            _ = selection.scrolling
        } onChange: {
            changed.withLock { $0 = true }
        }
        selection.updateGridFrame(CGRect(x: 0, y: 120, width: 300, height: 100))
        selection.updateCalloutFrame(CGRect(x: 40, y: 250, width: 240, height: 120))
        selection.scrolling = true
        #expect(!changed.withLock { $0 })
    }
}
