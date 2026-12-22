import AppModel
import CoreBridge
import Foundation
import Testing

@testable import Stats

/// The page model against a fake `StatsService` (S20's model tests): the kept state (S3.3),
/// tier filling and per-box phases through progress, failure, cancel and `ContextChanged`
/// (S10, S12.8), kept results shown at once, refreshed in place and never crossing scopes
/// (S10.2), no request for a period change within the year (S3.2), All's two refreshes
/// (S10.3), the subtitle (S10.4), live refresh after half a second (S11) and the selection
/// carried across a refresh.
@MainActor
@Suite struct StatsPageModelTests {
    let service = FakeStatsService()
    let timers = ManualTimers()
    let defaults: UserDefaults
    let kept = StatsKeptResults(directory: nil)

    init() {
        let suite = "stats-model-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
    }

    var tier1: [StatsPart] { StatsPart.allCases.filter { $0.tier == .present } }
    var tier2: [StatsPart] { StatsPart.allCases.filter { $0.tier == .reviewLog } }

    func model(_ selection: StatsPageSelection? = StatsPageSelection(deck: nil, period: .oneMonth),
               kept: StatsKeptResults? = nil) -> StatsPageModel {
        let model = StatsPageModel(service: service, kept: kept ?? self.kept, store: StatsSelectionStore(defaults: defaults),
                                   selection: selection, timers: timers, calendar: Fixture.calendar(), locale: Fixture.locale)
        model.decksChanged(Fixture.nodes())
        model.collectionOpened(identity: "collection-a")
        return model
    }

    /// Waits for request `n` (1-based) and returns it.
    func request(_ n: Int) async throws -> StatsPageRequest {
        await settle({ service.requests.count >= n }, "request \(n) was made")
        return try #require(service.requests.count >= n ? service.requests[n - 1] : nil)
    }

    func complete(_ request: StatsPageRequest, _ model: StatsPageModel, parts: [StatsPart] = StatsPart.allCases,
                  context: StatsContext = Fixture.context(), browseScope: StatsBrowseScope = .none) async {
        service.answer(request, parts, context: context, browseScope: browseScope)
        service.send(request.refresh, .end(.complete))
        await settle { model.boxes.values.allSatisfy { $0.phase != .loading(fraction: nil) } && model.subtitle?.contains("Updated") == true }
    }

    @Test func activityBrowseUsesTheDisplayedContextAndAnsweredRows() async throws {
        let model = model(StatsPageSelection(deck: 2, period: .oneMonth))
        var entry: (ids: [Int64], date: Date, deck: FilterValue?)?
        let deck = FilterValue.deck(id: 2, native: "Languages", tree: [2, 3])
        model.activityDeckValue = { id in id == 2 ? deck : nil }
        model.activityBrowse = { ids, date, value in entry = (ids, date, value) }
        model.appear()
        let request = try await request(1)
        await complete(request, model)
        service.dayResult = .cards([12, 38])
        let action = try #require(model.activityShowInBrowse)
        action(-1)
        await settle { entry != nil }
        let read = try #require(service.dayReads.first)
        #expect(read.scope == .deck(2) && read.context == Fixture.context())
        #expect(read.day == -1 && read.kind == .answered)
        #expect(entry?.ids == [12, 38] && entry?.deck == deck)
        let days = StatsDays(context: Fixture.context(), calendar: Fixture.calendar())
        #expect(entry?.date == days.civilDate(-1))
    }

    @Test func activityOffersNoBrowseWithoutAHostAndEmptyReadsDoNotNavigate() async throws {
        let model = model()
        model.appear()
        let request = try await request(1)
        await complete(request, model)
        #expect(model.activityShowInBrowse == nil)
        var navigated = false
        model.activityBrowse = { _, _, _ in navigated = true }
        let action = try #require(model.activityShowInBrowse)
        action(-1)
        await settle { !service.dayReads.isEmpty }
        #expect(!navigated)
    }

    @Test(arguments: [false, true])
    func onlyTheLatestActivityBrowseReadNavigates(newestFinishesFirst: Bool) async throws {
        let model = model()
        var entries: [([Int64], Date)] = []
        model.activityBrowse = { ids, date, _ in entries.append((ids, date)) }
        model.appear()
        await complete(try await request(1), model)
        service.holdDayReads = true
        defer {
            service.holdDayReads = false
            service.finishDayRead(0, result: .noCards)
            service.finishDayRead(1, result: .noCards)
            model.disappear()
        }
        let action = try #require(model.activityShowInBrowse)
        action(-1)
        await settle({ service.heldDayReads == 1 }, "the first day read is held")
        let first = try #require(model.activityBrowseTask)
        action(-2)
        await settle({ service.heldDayReads == 2 }, "both day reads are held")
        let second = try #require(model.activityBrowseTask)
        try #require(service.heldDayReads == 2)
        if newestFinishesFirst {
            service.finishDayRead(1, result: .cards([38]))
            await second.value
            service.finishDayRead(0, result: .cards([12]))
            await first.value
        } else {
            service.finishDayRead(0, result: .cards([12]))
            await first.value
            #expect(entries.isEmpty)
            service.finishDayRead(1, result: .cards([38]))
            await second.value
        }
        #expect(entries.count == 1 && entries.first?.0 == [38])
        #expect(entries.first?.1 == StatsDays(context: Fixture.context(), calendar: Fixture.calendar()).civilDate(-2))
    }

    private nonisolated enum ActivityBrowseChange: CaseIterable, Sendable {
        case deck, period, disappear, returnToPage, close, reopen, replace, identity
    }

    @Test(arguments: ActivityBrowseChange.allCases)
    private func activityBrowseCannotOutliveItsPageOrCollection(change: ActivityBrowseChange) async throws {
        let model = model()
        var entries: [[Int64]] = []
        model.activityBrowse = { ids, _, _ in entries.append(ids) }
        model.appear()
        await complete(try await request(1), model)
        service.holdDayReads = true
        defer {
            service.holdDayReads = false
            service.finishDayRead(0, result: .noCards)
            model.disappear()
        }
        let action = try #require(model.activityShowInBrowse)
        action(-1)
        await settle({ service.heldDayReads == 1 }, "the day read is held before changing context")
        try #require(service.heldDayReads == 1)
        let pending = try #require(model.activityBrowseTask)
        switch change {
        case .deck:
            model.selectDeck(2)
            model.selectDeck(nil)
        case .period: model.selectPeriod(.threeMonths)
        case .disappear: model.disappear()
        case .returnToPage:
            model.disappear()
            model.appear()
        case .close: model.collectionClosed()
        case .reopen:
            model.collectionClosed()
            model.collectionOpened(identity: "collection-a")
        case .replace: model.receive(.collectionReplaced)
        case .identity: model.collectionOpened(identity: "collection-b")
        }
        service.finishDayRead(0, result: .cards([12]))
        // Join the actual navigation task, so a late callback cannot escape the assertion.
        await pending.value
        #expect(entries.isEmpty)
    }

    @Test func activityDoesNotOfferBrowseForAnUnavailableScope() async throws {
        let model = model(StatsPageSelection(deck: 2, period: .oneMonth))
        model.activityBrowse = { _, _, _ in Issue.record("an unavailable scope navigated") }
        model.appear()
        defer { model.disappear() }
        await complete(try await request(1), model, browseScope: .unavailable)
        #expect(model.box(.activity).source?.browseScope == .unavailable)
        #expect(model.activityShowInBrowse == nil)
        #expect(service.dayReads.isEmpty)
    }

    // MARK: Kept state (S3.3)

    @Test func navigationScopesTheFirstQueryAndBrowseKeepsTheSelection() async throws {
        let model = model(StatsPageSelection(deck: nil, period: .threeMonths))
        let page = StatsPage(model: model)
        let navigation = AppNavigation()
        navigation.statisticsDeckSelection = { page.selectDeck($0?.rawValue) }
        navigation.openDeckPage(DeckID(2))
        navigation.selectTab(.stats)
        #expect(service.requests.isEmpty, "Scope is applied before appearance")
        page.appear()
        let first = try await request(1)
        #expect(first.scope == .deck(2) && model.selection.period == .threeMonths)
        await complete(first, model)
        let pin = StatsChartSelection(bin: 0, pinned: true)
        model.select(pin, in: .reviewsOverTime)
        page.disappear()
        navigation.show(.browse)
        navigation.selectTab(.stats)
        #expect(model.selection.deck == 2 && model.selection.period == .threeMonths)
        #expect(model.selection(for: .reviewsOverTime) == pin)
        page.appear()
        let back = try await request(2)
        #expect(back.scope == .deck(2))
        page.disappear()
        navigation.openHome()
        navigation.select(.section(.stats))
        page.appear()
        let root = try await request(3)
        #expect(root.scope == .allDecks && model.selection.period == .threeMonths)
        page.disappear()
    }

    @Test func theFirstTimeIsAllDecksAndAll() {
        let model = StatsPageModel(service: service, kept: kept, store: StatsSelectionStore(defaults: defaults), timers: timers)
        #expect(model.selection.scope == .allDecks)
        #expect(model.selection.period == .all)
        #expect(model.selection.reviewsMode == .byType && model.selection.retentionKind == .all)
    }

    @Test func theDeviceKeepsTheLastSelectionAndAnInvalidValueReadsAsTheFirstOption() {
        let store = StatsSelectionStore(defaults: defaults)
        let first = model(nil)
        first.selectDeck(1)
        first.selectPeriod(.sixMonths)
        first.setReviewsMeasure(.time)
        #expect(store.load() == StatsPageSelection(deck: 1, period: .sixMonths, reviewsMeasure: .time))
        // A second window starts from the device's last selection.
        #expect(model(nil).selection == store.load())
        defaults.set(#"{"deck":1,"period":"2Y","reviewsMode":"sideways","reviewsMeasure":"time","retentionKind":7}"#,
                     forKey: StatsSelectionStore.key)
        #expect(store.load() == StatsPageSelection(deck: 1, period: .all, reviewsMode: .byType, reviewsMeasure: .time,
                                                   retentionKind: .all))
    }

    @Test func openingFromADeckKeepsThePeriod() {
        let model = model(StatsPageSelection(deck: nil, period: .threeMonths))
        model.selectDeck(3)
        #expect(model.selection.deck == 3 && model.selection.period == .threeMonths)
    }

    // MARK: Tiers and phases (S10.1, S10.3, S12.8)

    /// S10.3: before `activity_days` returns, Activity's grid is sized from the header's oldest
    /// review (H9), so the box is at its final height for its width.
    @Test func activityKeepsRoomForItsYearsFromTheHeader() async throws {
        let model = model()
        model.appear()
        let request = try await request(1)
        #expect(model.box(.activity).detail == nil, "no header yet")
        // Today is 2026-10-12; the oldest review is 400 days back, and 1M's window is the last
        // 30 days (Activity follows the period, 2026-11-23): one year, 30 days.
        service.answer(request, tier1)
        await settle { model.box(.activity).detail != nil }
        #expect(model.box(.activity).phase == .loading(fraction: nil))
        guard case let .activitySpan(span)? = model.box(.activity).detail else { Issue.record("no span"); return }
        #expect(span.firstDay == -29 && span.years == [2026] && span.dayCount == 30)
        service.answer(request, tier2)
        await settle { model.box(.activity).phase == .ready }
        guard case let .activity(activity)? = model.box(.activity).detail else { Issue.record("no activity"); return }
        #expect(activity.years.count == 1)
        #expect(activity.span == span, "the grid keeps the loading grid's size")
    }

    @Test func boxesFillByTierWithTheirOwnProgress() async throws {
        let model = model()
        model.appear()
        let request = try await request(1)
        #expect(request.period == .oneMonth && request.parts == StatsPart.allCases && request.scope == .allDecks)
        #expect(model.boxes.values.allSatisfy { $0.phase == .loading(fraction: nil) })
        #expect(model.strip(.studiedToday).loading)

        service.answer(request, tier1)
        await settle { model.box(.difficulty).phase == .ready && !model.strip(.studiedToday).loading }
        #expect(model.box(.cardCounts).phase == .ready)
        #expect(model.box(.reviewsDue).phase == .ready)
        #expect(model.box(.stability).phase == .ready)
        #expect(model.box(.retention).phase == .loading(fraction: nil))
        #expect(!model.strip(.studiedToday).loading && model.strip(.retentionToday).loading)
        #expect(model.subtitle == "100 cards in 4 decks · Updating…")
        // The narrow page's line drops the deck count, so it never truncates (N25.6).
        #expect(model.compactSubtitle == "100 cards · Updating…")

        service.send(request.refresh, .progress(.cardStatesOverTime, .fraction(0.4)))
        service.send(request.refresh, .progress(.knowledgeOverTime, .indeterminate))
        await settle { model.box(.cardsOverTime).phase == .loading(fraction: 0.4) }
        #expect(model.box(.knowledgeOverTime).phase == .loading(fraction: nil))

        service.answer(request, tier2)
        service.answer(request, [.knowledgeOverTime], failing: [.knowledgeOverTime: .notBuilt])
        service.send(request.refresh, .end(.complete))
        await settle { model.subtitle?.contains("Updated just now") == true }
        #expect(model.box(.cardsOverTime).phase == .ready)
        #expect(model.box(.knowledgeOverTime).phase == .failed)
        #expect(model.box(.knowledgeOverTime).data.legendNames == ["Known", "Studied", "Likely forgotten"])
        #expect(model.subtitle == "100 cards in 4 decks · Updated just now")
        #expect(model.compactSubtitle == "100 cards · Updated just now")
        timers.advance(61)
        #expect(model.subtitle == "100 cards in 4 decks")
        #expect(model.compactSubtitle == "100 cards")
        #expect(model.state == .content)
    }

    @Test func leavingThePageCancelsItsRequest() async throws {
        let model = model()
        model.appear()
        let request = try await request(1)
        service.answer(request, tier1)
        await settle { model.box(.cardCounts).phase == .ready }
        model.disappear()
        await settle({ service.cancelled.contains(request.refresh) }, "the request was cancelled")
        // What it showed stays; nothing after the cancel lands.
        service.answer(request, tier2)
        await settle()
        #expect(model.box(.cardCounts).phase == .ready)
        #expect(model.box(.retention).phase == .loading(fraction: nil))
    }

    @Test func aFailedRequestLeavesFailedBoxesAndKeepsWhatItShowed() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        await complete(first, model)
        // The next refresh fails: the shown numbers stay, the subtitle says when they were read.
        model.disappear()
        model.appear()
        let second = try await request(2)
        service.send(second.refresh, .end(.failed(.internal("gone"))))
        await settle { model.subtitle?.contains("Updated ") == true && model.subtitle?.contains("just now") == false }
        #expect(model.box(.retention).phase == .ready)
        #expect(model.subtitle?.hasPrefix("100 cards in 4 decks · Updated ") == true)
        // With nothing shown, a failed request gives S12.8's line.
        let other = self.model(StatsPageSelection(deck: 2, period: .oneMonth), kept: StatsKeptResults(directory: nil))
        other.appear()
        let third = try await request(3)
        service.send(third.refresh, .end(.failed(.internal("gone"))))
        await settle { other.box(.retention).phase == .failed }
        #expect(other.box(.cardCounts).phase == .failed)
    }

    @Test func contextChangedKeepsWhatIsShownAndReadsAgain() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        service.answer(first, tier1)
        service.send(first.refresh, .end(.contextChanged))
        let second = try await request(2)
        // The new request's boxes are written off the main actor (N25.14).
        await settle { model.box(.cardCounts).updating }
        #expect(model.box(.cardCounts).phase == .ready)
        #expect(model.box(.cardCounts).updating)
        #expect(model.box(.retention).phase == .loading(fraction: nil))
        let later = Fixture.context(now: (Fixture.nextDayAt - 60) * 1_000)
        service.answer(second, [.cardCounts], context: later)
        await settle { model.box(.cardCounts).source?.context == later }
        #expect(!model.box(.cardCounts).updating)
    }

    @Test func pageEndsGiveThePageStates() async throws {
        let model = model(StatsPageSelection(deck: 1, period: .oneMonth))
        model.appear()
        let first = try await request(1)
        service.send(first.refresh, .end(.scopeError(.unknownDeck)))
        await settle { model.state == .deckMissing }
        // Show All Decks.
        model.selectDeck(nil)
        #expect(model.state == .content)
        let second = try await request(2)
        service.send(second.refresh, .end(.unreadableRow(StatsUnreadable(table: "revlog", column: "ease", key: 1))))
        await settle { model.state == .unavailable }
        // A kept deck that the tree no longer has (S12.7), and no collection (S12.1).
        model.selectDeck(42)
        #expect(model.state == .deckMissing)
        model.collectionClosed()
        #expect(model.state == .noCollection && !model.controlsEnabled)
    }

    @Test func anEmptyCollectionIsNoCards() async throws {
        let model = model()
        model.appear()
        let request = try await request(1)
        service.answer(request, [.cardCounts], values: [.cardCounts: .cardCounts(Fixture.cardCounts(
            new: 0, learning: 0, relearning: 0, young: 0, mature: 0, suspended: 0, buried: 0, notes: 0))])
        await settle { model.state == .noCards }
        #expect(!model.controlsEnabled)
    }

    // MARK: Kept results (S10.2)

    @Test func keptResultsShowAtOnceAndRefreshInPlace() async throws {
        let first = model()
        first.appear()
        let request1 = try await request(1)
        await complete(request1, first)
        first.disappear()

        // Another window on the same scope: every box filled before any part arrives.
        let second = model()
        #expect(StatsBoxID.allCases.allSatisfy { second.box($0).phase != .loading(fraction: nil) })
        #expect(second.box(.retention).phase == .ready)
        second.appear()
        let request2 = try await request(2)
        #expect(second.box(.retention).updating)
        #expect(second.subtitle == "100 cards in 4 decks · Updating…")
        let later = Fixture.context(now: (Fixture.nextDayAt - 30) * 1_000)
        service.answer(request2, [.retentionByDay], context: later)
        await settle { second.box(.retention).source?.context == later }
        #expect(second.box(.retention).phase == .ready && !second.box(.retention).updating)
        #expect(second.box(.cardCounts).updating)
    }

    @Test func keptResultsNeverCrossScopes() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        await complete(first, model)
        model.selectDeck(1)
        // The deck was never viewed: S10.3's progress, not All Decks' numbers.
        #expect(model.boxes.values.allSatisfy { $0.phase == .loading(fraction: nil) && $0.source == nil })
        #expect(model.subtitle == nil)
        await settle { service.cancelled.contains(first.refresh) || service.requests.count == 2 }
        let second = try await request(2)
        #expect(second.scope == .deck(1))
        // A late part of the All Decks request never lands on the deck.
        service.answer(first, [.cardCounts])
        await settle()
        #expect(model.box(.cardCounts).phase == .loading(fraction: nil))
        service.answer(second, [.cardCounts])
        await settle { model.box(.cardCounts).phase == .ready }
        #expect(model.box(.cardCounts).source?.scope == .deck(1))
        #expect(model.subtitle == "100 cards in 2 decks · Updating…")
        // Back on All Decks: its kept result at once.
        model.selectDeck(nil)
        #expect(model.box(.retention).phase == .ready && model.box(.retention).source?.scope == .allDecks)
        await settle({ service.cancelled.contains(second.refresh) }, "the deck's request was cancelled")
    }

    @Test func keptResultsLiveOnTheDeviceForTheirCollectionOnly() async throws {
        let directory = URL.temporaryDirectory.appending(path: "stats-kept-\(UUID().uuidString)", directoryHint: .isDirectory)
        defer { try? FileManager.default.removeItem(at: directory) }
        let onDisk = StatsKeptResults(directory: directory)
        let first = model(kept: onDisk)
        first.appear()
        let request = try await request(1)
        await complete(request, first)
        first.disappear()
        await onDisk.waitForWrites()
        #expect((try? FileManager.default.contentsOfDirectory(atPath: directory.path).count) == 1)

        // A relaunch, the same collection: the kept sets come back with their values.
        let relaunched = StatsKeptResults(directory: directory)
        relaunched.open(collection: "collection-a")
        relaunched.prepare(.allDecks) {}
        await relaunched.waitForLoads()
        let sets = relaunched.sets(for: .allDecks)
        #expect(sets.count == 1 && sets.first?.complete == true)
        #expect(sets.first?.value(.retrievability) == Fixture.value(.retrievability))

        // Another collection: nothing is read, and the file goes.
        let other = StatsKeptResults(directory: directory)
        other.open(collection: "collection-b")
        other.prepare(.allDecks) {}
        await other.waitForLoads()
        #expect(other.sets(for: .allDecks).isEmpty)
        #expect((try? FileManager.default.contentsOfDirectory(atPath: directory.path).count) == 0)
    }

    @Test func aReplacedCollectionDropsTheKeptResults() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        await complete(first, model)
        model.receive(.collectionReplaced)
        #expect(model.box(.retention).phase == .loading(fraction: nil))
        #expect(kept.sets(for: .allDecks).isEmpty)
        timers.advance(0.5)
        let second = try await request(2)
        #expect(second.scope == .allDecks)
    }

    /// The model's side of a closed or replaced collection: it forgets the deck tree, so the
    /// pop-up and every deck name wait for the tree the host reads for the collection that opens.
    /// (The host re-offers a tree only after the collection has handled the replacement.)
    @Test func anotherCollectionNeverShowsTheOldDeckTree() {
        let model = model()
        #expect(!model.deckMenu.isEmpty)
        model.collectionClosed()
        #expect(model.deckMenu.isEmpty && !model.decks.isKnown)
        model.collectionOpened(identity: "collection-a")
        #expect(model.deckMenu.isEmpty, "The tree is read again for the collection that opens")
        model.decksChanged(Fixture.nodes())
        #expect(!model.deckMenu.isEmpty)
        // Replaced while open (CollectionReplaced, then the new identity).
        model.receive(.collectionReplaced)
        model.collectionOpened(identity: "collection-b")
        #expect(model.deckMenu.isEmpty && !model.decks.isKnown)
        // The same collection told again keeps its tree.
        model.decksChanged(Fixture.nodes())
        model.collectionOpened(identity: "collection-b")
        #expect(!model.deckMenu.isEmpty)
    }

    // MARK: Periods (S3.2, S10.3, S10.5)

    @Test func aPeriodChangeWithinTheYearMakesNoRequest() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        service.answer(first, [.retentionByDay])
        await settle { model.box(.retention).phase == .ready }
        #expect(model.box(.retention).data.bins.count == 30)
        model.selectPeriod(.threeMonths)
        model.selectPeriod(.oneYear)
        #expect(model.box(.retention).data.bins.count == 52)
        await settle()
        #expect(service.requests.count == 1)
        #expect(!service.cancelled.contains(first.refresh))
        // The running request's parts arrive in the new period's bins.
        service.answer(first, [.reviews])
        await settle { model.box(.reviewsOverTime).phase == .ready }
        #expect(model.box(.reviewsOverTime).data.bins.count == 52)
    }

    @Test func allWithNothingKeptReadsTheYearThenAllHistory() async throws {
        let model = model(StatsPageSelection(deck: nil, period: .all))
        model.appear()
        let first = try await request(1)
        #expect(first.period.history == .last12Months)
        service.answer(first, StatsPart.allCases)
        await settle { model.box(.knowledgeOverTime).source != nil }
        #expect(model.box(.cardCounts).phase == .ready)
        // The year on All's axis is partial: progress, with its values kept, never shown as all history.
        #expect(model.box(.retention).isLoading)
        #expect(model.box(.retention).data.bins.count == 14)
        #expect(model.box(.answers).isLoading)
        #expect(model.box(.activity).phase == .ready)
        service.send(first.refresh, .end(.complete))
        let second = try await request(2)
        #expect(second.period == .all && second.period.history == .allHistory)
        #expect(model.subtitle?.hasSuffix("Updating…") == true)
        service.answer(second, StatsPart.allCases)
        service.send(second.refresh, .end(.complete))
        await settle { model.subtitle?.hasSuffix("Updated just now") == true }
        #expect(model.box(.retention).phase == .ready && model.box(.answers).phase == .ready)
        // Kept now: the next All refresh is one request.
        model.disappear()
        model.appear()
        let third = try await request(3)
        #expect(third.period == .all)
    }

    @Test func aChangeToOrFromAllIsANewRequest() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        await complete(first, model)
        model.selectPeriod(.all)
        // The year is kept: All needs only the all-history read (S10.3's two reads are for nothing kept).
        let second = try await request(2)
        #expect(second.period.history == .allHistory)
        model.selectPeriod(.oneMonth)
        await settle({ service.cancelled.contains(second.refresh) }, "the All request was cancelled")
        let third = try await request(3)
        #expect(third.period == .oneMonth)
    }

    // MARK: Live refresh (S11) and selection

    @Test func aVisiblePageRefreshesHalfASecondAfterTheLastChange() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        await complete(first, model)
        model.receive(.graphsStale)
        timers.advance(0.3)
        model.receive(.dayChanged)
        timers.advance(0.3)
        await settle()
        #expect(service.requests.count == 1)
        timers.advance(0.2)
        let second = try await request(2)
        #expect(second.scope == .allDecks)
        await settle()
        #expect(service.requests.count == 2)
        // A hidden page waits until it appears.
        model.disappear()
        model.receive(.graphsStale)
        timers.advance(1)
        await settle()
        #expect(service.requests.count == 2)
        model.appear()
        _ = try await request(3)
    }

    /// The Mac UI test's case at the model and plot level (U295's deferred case): a pinned bar
    /// stays pinned while its box shows a loading phase (the kept results dropped, as on
    /// `CollectionReplaced`), and is still pinned on the same period once the box is ready again;
    /// the plot, which loses its focus while loading, does not unpin it either.
    @Test func aPinnedSelectionSurvivesALoadingPhase() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        await complete(first, model)
        let pin = StatsChartSelection(bin: 20, pinned: true)
        model.select(pin, in: .knowledgeOverTime)
        model.receive(.collectionReplaced)
        #expect(model.box(.knowledgeOverTime).isLoading)
        #expect(model.selection(for: .knowledgeOverTime) == pin)
        // An empty loading phase carries the selection unchanged.
        #expect(pin.carried(from: model.box(.knowledgeOverTime).data.bins, to: []) == pin)
        timers.advance(0.5)
        let second = try await request(2)
        await complete(second, model)
        #expect(model.box(.knowledgeOverTime).phase == .ready)
        #expect(model.selection(for: .knowledgeOverTime) == pin)
    }

    /// A click outside every chart unpins every box and leaves a hover alone (S8.3).
    @Test func aClickOutsideUnpinsEveryBox() {
        let model = model()
        model.select(StatsChartSelection(bin: 3, pinned: true), in: .retention)
        model.select(StatsChartSelection(bin: 5, pinned: true), in: .forgotten)
        model.select(StatsChartSelection(bin: 7), in: .knowledgeOverTime)
        model.unpinAll()
        #expect(model.selection(for: .retention) == .none && model.selection(for: .forgotten) == .none)
        #expect(model.selection(for: .knowledgeOverTime) == StatsChartSelection(bin: 7))
    }

    /// A period change clears every box's selection but Activity's pinned day, which its view lets
    /// go only when the new window no longer draws it (Activity follows the period, 2026-11-23).
    @Test func aPeriodChangeKeepsActivitysPinnedDay() {
        let model = model()
        model.select(StatsChartSelection(bin: 40, pinned: true), in: .activity)
        model.select(StatsChartSelection(bin: 3, pinned: true), in: .retention)
        model.selectPeriod(.threeMonths)
        #expect(model.selection(for: .activity) == StatsChartSelection(bin: 40, pinned: true))
        #expect(model.selection(for: .retention) == .none)
    }

    @Test func theSelectionIsCarriedAcrossARefreshAndClearedByAPeriodChange() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        await complete(first, model)
        model.select(StatsChartSelection(bin: 28, pinned: true), in: .reviewsOverTime)
        model.receive(.graphsStale)
        timers.advance(0.5)
        let second = try await request(2)
        await complete(second, model, context: Fixture.context(now: (Fixture.nextDayAt - 10) * 1_000))
        #expect(model.selection(for: .reviewsOverTime) == StatsChartSelection(bin: 28, pinned: true))
        // A new day moves the bins: the selected day keeps its place by its date.
        model.receive(.dayChanged)
        timers.advance(0.5)
        let third = try await request(3)
        await complete(third, model, context: Fixture.context(nextDayAt: Fixture.nextDayAt + 86_400,
                                                              now: (Fixture.nextDayAt + 3_600) * 1_000))
        #expect(model.selection(for: .reviewsOverTime) == StatsChartSelection(bin: 27, pinned: true))
        model.selectPeriod(.threeMonths)
        #expect(model.selection(for: .reviewsOverTime) == .none)
        model.select(StatsChartSelection(bin: 3), in: .retention)
        model.setRetentionKind(.mature)
        #expect(model.selection(for: .retention) == .none)
    }

    @Test func theSubtitleCountsTheDecksOfTheScope() async throws {
        let model = model(StatsPageSelection(deck: 2, period: .oneMonth))
        model.appear()
        let request = try await request(1)
        await complete(request, model)
        #expect(model.subtitle == "100 cards in 1 deck · Updated just now")
        #expect(model.filteredDeckNote == nil)
        model.selectDeck(9)
        #expect(model.filteredDeckNote == "A filtered deck shows the cards it holds now. Their reviews also count in their home decks.")
    }

    // MARK: Review findings

    @Test func aPageEndClearsWhenTheScopeReadsAgain() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        service.send(first.refresh, .end(.unreadableRow(StatsUnreadable(table: "revlog", column: "ease", key: 1))))
        await settle { model.state == .unavailable }
        // Check Database repaired the row: the next refresh's parts bring the page back.
        model.receive(.graphsStale)
        timers.advance(0.5)
        let second = try await request(2)
        service.answer(second, [.cardCounts])
        await settle { model.state == .content }
        // A deck deleted, then restored by an undo.
        model.selectDeck(2)
        let third = try await request(3)
        service.send(third.refresh, .end(.scopeError(.unknownDeck)))
        await settle { model.state == .deckMissing }
        model.decksChanged(Array(Fixture.nodes().dropLast()))
        #expect(model.state == .content)
        _ = try await request(4)
    }

    @Test func aMemoryWarningKeepsEveryOpenPagesScope() async throws {
        let first = model()
        first.appear()
        await complete(try await request(1), first)
        let second = model(StatsPageSelection(deck: 2, period: .oneMonth))
        second.appear()
        await complete(try await request(2), second)
        second.memoryWarning()
        #expect(kept.sets(for: .allDecks).count == 1 && kept.sets(for: .deck(2)).count == 1)
        #expect(first.box(.retention).phase == .ready)
        // A window that closes no longer holds its scope.
        first.selectDeck(1)
        first.memoryWarning()
        #expect(kept.sets(for: .allDecks).isEmpty)
    }

    @Test func aFailedStripPartShowsADashNotProgress() async throws {
        let model = model()
        model.appear()
        let request = try await request(1)
        service.answer(request, [.studiedToday, .retention], failing: [.studiedToday: .notBuilt, .retention: .failed("x")])
        await settle { !model.strip(.retentionToday).loading }
        #expect(model.strip(.studiedToday).value == "—" && model.strip(.retentionToday).value == "—")
    }

    @Test func byDeckWaitsForTheDeckTree() async throws {
        let model = StatsPageModel(service: service, kept: kept, store: StatsSelectionStore(defaults: defaults),
                                   selection: StatsPageSelection(deck: nil, period: .oneMonth), timers: timers,
                                   calendar: Fixture.calendar(), locale: Fixture.locale)
        model.collectionOpened(identity: "collection-a")
        model.appear()
        let request = try await request(1)
        service.answer(request, [.byDeck])
        await settle { model.box(.byDeck).source != nil || service.requests.count > 1 }
        await settle()
        #expect(model.box(.byDeck).phase == .loading(fraction: nil))
        model.decksChanged([Fixture.nodes()[0]])
        #expect(model.box(.byDeck).phase == .ready)
        // A row the tree does not have yet keeps its share.
        guard case let .byDeck(table)? = model.box(.byDeck).detail else { Issue.record("no table"); return }
        #expect(table.rows.map(\.timeShareText) == ["75.0%", "25.0%"])
        #expect(table.rows.last?.name == "—")
    }

    @Test func byAnswersTotalIsByTypesWithUnratedRows() throws {
        let answers = StatsAnswers(again: 1, hard: 1, good: 5, easy: 1)
        let set = Fixture.set(values: [.byAnswer: .byAnswer(StatsByAnswer(count: Fixture.map([-1: answers]),
                                                                          time: Fixture.map([-1: answers]), unrated: 2))])
        let presenter = Fixture.presenter(set, selection: StatsPageSelection(deck: nil, period: .oneMonth, reviewsMode: .byAnswer))
        let box = try #require(Fixture.content(.reviewsOverTime, presenter))
        #expect(box.data.series.reduce(0) { $0 + ($1.values[28] ?? 0) } == 8)
        #expect(box.data.calloutLines.first?.values[28] == 10)
        #expect(box.figure?.value == "15")
    }

    @Test func extraValuesComeFromTheNewestSetThatHasThem() throws {
        // Retrievability's tier-1 set lacks the desired retention; a newer set of the scope has it.
        let present = Fixture.set(StatsPart.allCases.filter { $0.tier == .present })
        let log = Fixture.set([.retentionByDay, .activityDays])
        let presenter = StatsPresenter(set: present, period: .oneMonth, selection: StatsPageSelection(deck: nil, period: .oneMonth),
                                       decks: StatsDeckDirectory(nodes: Fixture.nodes()), calendar: Fixture.calendar(),
                                       locale: Fixture.locale, extras: [log])!
        let box = try #require(Fixture.content(.retrievability, presenter))
        #expect(box.detail == .retrievability(desiredRetention: Double(Float(0.9))))
        #expect(box.figures.first?.value == "1")
    }

    @Test func theSubtitleSaysWhenKeptNumbersWereRead() async throws {
        let model = model()
        model.appear()
        let first = try await request(1)
        // Read yesterday at 03:00: the date, not the time.
        let yesterday = Fixture.context(nextDayAt: Fixture.nextDayAt - 86_400, now: (Fixture.nextDayAt - 86_400 - 3_600) * 1_000)
        await complete(first, model, context: yesterday)
        timers.advance(61)
        #expect(model.subtitle == "100 cards in 4 decks")
        model.disappear()
        model.appear()
        let second = try await request(2)
        #expect(model.subtitle == "100 cards in 4 decks · Updating…")
        model.disappear()
        let format = StatsChartFormat(locale: Fixture.locale, calendar: Fixture.calendar(), now: timers.now())
        let read = Date(timeIntervalSince1970: TimeInterval(Fixture.nextDayAt - 86_400 - 3_600))
        #expect(model.subtitle == "100 cards in 4 decks · Updated \(format.shortDate(read))")
        await settle({ service.cancelled.contains(second.refresh) }, "the request was cancelled")
        // A finished stream is not cancelled again.
        #expect(!service.cancelled.contains(first.refresh))
    }

    @Test func aPartialBoxFailsWhenTheAllHistoryRequestFails() async throws {
        let model = model(StatsPageSelection(deck: nil, period: .all))
        model.appear()
        let first = try await request(1)
        service.answer(first, StatsPart.allCases)
        service.send(first.refresh, .end(.complete))
        let second = try await request(2)
        #expect(model.box(.retention).isLoading)
        service.send(second.refresh, .end(.failed(.internal("gone"))))
        await settle { model.box(.retention).phase == .failed }
        #expect(model.box(.answers).phase == .failed)
        #expect(model.box(.cardCounts).phase == .ready)
    }

    @Test func everyWindowWaitingForTheSameDeviceReadRefreshes() async throws {
        let directory = URL.temporaryDirectory.appending(path: "stats-wait-\(UUID().uuidString)", directoryHint: .isDirectory)
        defer { try? FileManager.default.removeItem(at: directory) }
        let onDisk = StatsKeptResults(directory: directory)
        let first = model(kept: onDisk)
        let second = model(kept: onDisk)
        first.appear()
        second.appear()
        await onDisk.waitForLoads()
        // Both windows asked while one read ran: both refresh when it ends.
        await settle({ service.requests.count == 2 }, "both windows refreshed")
    }
}
