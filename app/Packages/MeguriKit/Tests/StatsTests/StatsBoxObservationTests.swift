import AppModel
import CoreBridge
import Foundation
import Observation
import SwiftUI
import Testing

@testable import Stats

/// R2078 (the owner's report of 2026-11-23, scrolling the drawn page): each box's view observes
/// its own box. A hover over one chart, a part that another box reads or a progress tick for a
/// loading box never invalidates the views of the boxes it leaves unchanged.
@MainActor
@Suite struct StatsBoxObservationTests {
    let base = StatsPageModelTests()

    /// Whether reading `read` registered an observation that `change` then fired.
    private func fires(_ read: () -> Void, after change: () -> Void) -> Bool {
        let fired = Fired()
        withObservationTracking(read) { fired.value = true }
        change()
        return fired.value
    }

    @Test func aSelectionInOneBoxLeavesTheOtherBoxesUnobserved() {
        let model = base.model()
        let read = { _ = model.box(.retention); _ = model.selection(for: .retention) }
        #expect(!fires(read) { model.select(StatsChartSelection(bin: 2), in: .forgotten) })
        #expect(fires(read) { model.select(StatsChartSelection(bin: 2), in: .retention) })
        #expect(model.selection(for: .retention) == StatsChartSelection(bin: 2))
        #expect(model.selections[.retention] == StatsChartSelection(bin: 2))
    }

    /// A refresh over kept results that reads the same values redraws no box: only the request's
    /// state (`updating`, the source's time) changes, which no box's view reads (R2078).
    @Test func aRefreshThatReadsTheSameValuesRedrawsNoBox() async throws {
        base.kept.open(collection: "collection-a")
        base.kept.keep(Fixture.set(history: .allHistory))
        let model = base.model(StatsPageSelection(deck: nil, period: .all))
        let fired = Fired(), status = Fired()
        withObservationTracking { for id in StatsBoxID.allCases { _ = model.drawn(id) } } onChange: { fired.value = true }
        withObservationTracking { _ = model.box(.retention) } onChange: { status.value = true }
        model.appear()
        let request = try await base.request(1)
        #expect(StatsBoxID.allCases.allSatisfy { model.box($0).updating })
        #expect(status.value, "the request's state is still observable")
        base.service.answer(request, StatsPart.allCases)
        await settle { StatsBoxID.allCases.allSatisfy { !model.box($0).updating } }
        #expect(StatsBoxID.allCases.allSatisfy { !model.box($0).updating })
        #expect(!fired.value)
    }

    @Test func aRefreshThatReadsANewValueRedrawsItsBox() async throws {
        base.kept.open(collection: "collection-a")
        base.kept.keep(Fixture.set(history: .allHistory))
        let model = base.model(StatsPageSelection(deck: nil, period: .all))
        let counts = Fired(), retention = Fired()
        withObservationTracking { _ = model.drawn(.cardCounts) } onChange: { counts.value = true }
        withObservationTracking { _ = model.drawn(.retention) } onChange: { retention.value = true }
        model.appear()
        let request = try await base.request(1)
        base.service.answer(request, [.cardCounts], values: [.cardCounts: .cardCounts(Fixture.cardCounts(new: 77_777))])
        await settle { counts.value }
        #expect(counts.value)
        #expect(!retention.value)
        #expect(model.drawn(.cardCounts).detail == model.box(.cardCounts).detail)
    }

    /// R2079: a period change reaches the boxes in sight at once and the others in their turn,
    /// or as they come into sight; nothing out of sight is drawn while the page moves.
    @Test func boxesOutOfSightAreDrawnInTheirTurn() async throws {
        base.kept.open(collection: "collection-a")
        base.kept.keep(Fixture.set())
        let model = base.model(StatsPageSelection(deck: nil, period: .oneMonth))
        let hidden: [StatsBoxID] = [.cardsOverTime, .addedAndStarted, .retention]
        model.setNear(false, hidden)
        model.setScrolls(true)
        let before = model.drawn(.cardsOverTime)
        model.selectPeriod(.oneYear)
        #expect(model.drawn(.reviewsOverTime).data == model.box(.reviewsOverTime).data)
        #expect(model.box(.cardsOverTime).data != before.data)
        #expect(model.drawn(.cardsOverTime) == before)
        try await Task.sleep(for: StatsPageModel.drawPause * 3)
        #expect(model.drawn(.cardsOverTime) == before, "the page moves")
        model.setNear(true, [.cardsOverTime])
        #expect(model.drawn(.cardsOverTime).data == model.box(.cardsOverTime).data, "it came into sight")
        #expect(model.drawn(.addedAndStarted).data != model.box(.addedAndStarted).data)
        model.setScrolls(false)
        for _ in 0..<100 where !hidden.allSatisfy({ model.drawn($0).data == model.box($0).data }) {
            try await Task.sleep(for: StatsPageModel.drawPause)
        }
        #expect(hidden.allSatisfy { model.drawn($0).data == model.box($0).data })
    }

    @Test func aPartRedrawsOnlyTheBoxesThatReadIt() async throws {
        let model = base.model()
        model.appear()
        let request = try await base.request(1)
        let present = { _ = model.box(.cardCounts) }
        let log = { _ = model.box(.reviewsOverTime) }
        let presentFired = Fired(), logFired = Fired()
        withObservationTracking(present) { presentFired.value = true }
        withObservationTracking(log) { logFired.value = true }
        base.service.answer(request, base.tier1)
        await settle { model.box(.cardCounts).phase == .ready }
        #expect(presentFired.value)
        #expect(!logFired.value)
        #expect(model.box(.reviewsOverTime).isLoading)
    }

    @Test func everyChangeOfTheBoxesIsHeard() async throws {
        let model = base.model()
        let before = model.boxesVersion
        model.appear()
        let request = try await base.request(1)
        await base.complete(request, model)
        #expect(model.boxesVersion > before)
        #expect(StatsBoxID.allCases.allSatisfy { model.box($0) == model.boxes[$0] })
    }
}

nonisolated private final class Fired: @unchecked Sendable {
    nonisolated(unsafe) var value = false
}

/// S4's monthly bins keep every chart small at All (R2078): on the sample collection of three
/// years, every box filled, each chart draws at most 400 marks, counted as `StatsChartPlot`
/// draws them (a stacked segment with a value, a bar, a line point).
@MainActor
@Suite struct StatsMarkCountTests {
    @Test func everyChartDrawsAFewHundredMarksAtMostAtAll() async {
        let model = StatsPageModel(service: StatsSampleService(tierDelay: .zero), kept: StatsKeptResults(directory: nil),
                                   store: StatsSelectionStore(defaults: nil),
                                   selection: StatsPageSelection(deck: nil, period: .all))
        model.collectionOpened(identity: "sample")
        model.decksChanged(StatsSampleService.decks)
        model.appear()
        await settle { StatsBoxID.allCases.allSatisfy { model.box($0).phase == .ready } }
        var counts: [String] = []
        for id in StatsBoxID.allCases {
            let data = model.box(id).data
            let stacked = data.stackedSegments().filter { $0.upper > $0.lower }.count
            let single = data.series.filter { !$0.isStacked }.reduce(0) { $0 + $1.values.count { $0 != nil } }
            let marks = stacked + single
            counts.append("\(id.rawValue)=\(marks) (\(data.bins.count) bins)")
            #expect(marks <= 400, "\(id.rawValue) draws \(marks) marks")
        }
        print("stats.markCounts: " + counts.joined(separator: ", "))
    }
}

/// What the page builds in its first frame (R2076, R2078).
@MainActor struct StatsFirstSectionsTests {
    @Test func thePageOpensOnItsFirstSectionsOrDownToTheSavedOne() {
        #expect(StatsPageScroll.firstBuilt(saved: nil) == 2)
        #expect(StatsPageScroll.firstBuilt(saved: "strip") == 2)
        #expect(StatsPageScroll.firstBuilt(saved: "knowledge") == 2)
        for (index, section) in StatsSectionID.allCases.enumerated() {
            let built = StatsPageScroll.firstBuilt(saved: section.rawValue)
            #expect(built > index && built <= StatsSectionID.allCases.count, "\(section)")
        }
        #expect(StatsPageScroll.firstBuilt(saved: "decks") == StatsSectionID.allCases.count)
    }

    /// A page that reads where it was left is not evaluated again as it scrolls (R2078).
    @Test func readingTheSavedPlaceObservesNothing() {
        let navigation = AppNavigation()
        let changed = StatsWriteFlag()
        withObservationTracking { _ = navigation.savedScrollPosition(for: .section(.stats)) } onChange: { changed.set = true }
        navigation.setScrollPosition(ScrollPosition(id: "answering", anchor: .top), for: .section(.stats))
        #expect(!changed.set)
        #expect(navigation.savedScrollPosition(for: .section(.stats)).viewID as? String == "answering")
    }
}

private nonisolated final class StatsWriteFlag: @unchecked Sendable { var set = false }
