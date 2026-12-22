import CoreBridge
import Foundation
import HeatmapKit
import Observation
import Synchronization
import SwiftUI
import Testing
@testable import Home

@MainActor @Suite struct ActivityDaySelectionTests {
    private func days(_ schedulerDay: UInt32) -> ActivityDays {
        ActivityDays(generation: 1, schedulerDay: schedulerDay, nextDayAt: 0,
                     today: .init(year: 2026, month: 11, day: 14 + Int(schedulerDay) - 100, weekday: ((Int(schedulerDay) - 100 + 6) % 7) + 1),
                     counts: [UInt32](repeating: 1, count: 371))
    }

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

    @Test func returnRequiresAPinnedDayWithReviews() {
        let selection = ActivityDaySelection()
        let days = days(100)
        let grid = ActivityGrid(counts: [0, 3], weeks: 3, todayWeekday: 7, firstWeekday: 2)
        #expect(selection.browseDay(in: days, grid: grid) == nil)
        selection.select(1, in: days, pinned: false)
        #expect(selection.browseDay(in: days, grid: grid) == nil)
        selection.select(1, in: days, pinned: true)
        #expect(selection.browseDay(in: days, grid: grid) == 1)
        selection.select(0, in: days, pinned: true)
        #expect(selection.browseDay(in: days, grid: grid) == nil)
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

    @Test func browseNeverUsesADayOutsideTheDrawnGrid() {
        let selection = ActivityDaySelection()
        let days = days(100)
        let grid = ActivityGrid(counts: days.counts, weeks: 3, todayWeekday: 7, firstWeekday: 2)
        for day in [-1, grid.oldestDaysAgo + 1] {
            selection.select(day, in: days, pinned: true)
            #expect(selection.browseDay(in: days, grid: grid) == nil)
        }
    }

    @Test func aPinnedEmptyDayConsumesReturnAndAReviewedDayOpensBrowseOnce() {
        let selection = ActivityDaySelection()
        let days = days(100)
        let geometry = ActivityGrid.Geometry(width: 100, square: .mac)
        let grid = ActivityGrid(counts: [0, 3], weeks: geometry.weeks, todayWeekday: 7, firstWeekday: 2)
        var opened: [Int] = []
        let interaction = ActivityGridInteraction(grid: grid, geometry: geometry, days: days, selection: selection,
                                                   showInBrowse: { day, _ in opened.append(day) })
        #expect(interaction.browseSelection() == .ignored)
        selection.select(0, in: days, pinned: true)
        #expect(interaction.browseSelection() == .handled)
        #expect(opened.isEmpty)
        selection.select(1, in: days, pinned: true)
        #expect(interaction.browseSelection() == .handled)
        #expect(opened == [1])
        let unavailable = ActivityGridInteraction(grid: grid, geometry: geometry, days: days, selection: selection,
                                                   showInBrowse: nil)
        #expect(unavailable.browseSelection() == .handled)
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
        selection.updateCalloutFrame(CGRect(x: 0, y: 240, width: 220, height: 100))
        selection.scrolling = true
        #expect(!changed.withLock { $0 })
    }
}
