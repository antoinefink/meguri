import Foundation
import XCTest

/// The Statistics page's shell (plan U296; `stats/statistics-page` S13, S14; contract N25.1,
/// N25.11): on by default on the Mac (U307's part for the Mac and the iPad), where the sidebar's
/// Statistics row is second under Today and View › Statistics (⇧⌘S) opens the page, and
/// `-MeguriStatsRollout off` still hides it; Tab walks the
/// toolbar's two controls, then each box's header and switches; a loading phase never unpins a
/// pinned selection (deferred from the chart system, U295); real clicks and keys pin, move and
/// clear a plot's selection (U297).
@MainActor
final class StatisticsShellUITests: XCTestCase {
    // MARK: Flag

    #if os(macOS)
    func testTheOffOptionHidesStatistics() throws {
        let (app, _) = try launchFixture(rollout: "off")
        XCTAssertTrue(element(app, "shell.root.sidebar.browse").waitForExistence(timeout: 20))
        XCTAssertFalse(element(app, "shell.root.sidebar.stats").exists, "No Statistics row with the flag off")
        let view = app.menuBars.menuBarItems["View"]
        XCTAssertTrue(view.waitForExistence(timeout: 10))
        XCTAssertFalse(app.menuBars.menuItems["Statistics"].exists, "No View › Statistics with the flag off")
    }

    /// With no option at all: Statistics is in the product on the Mac.
    func testStatisticsRowIsSecondAndShiftCommandSOpensIt() throws {
        let (app, bundle) = try launchFixture(rollout: nil)
        let today = element(app, "shell.root.sidebar.home")
        let stats = element(app, "shell.root.sidebar.stats")
        let browse = element(app, "shell.root.sidebar.browse")
        XCTAssertTrue(stats.waitForExistence(timeout: 20), "The Statistics row, on by default")
        XCTAssertLessThan(today.frame.minY, stats.frame.minY, "Statistics under Today (N25.1)")
        XCTAssertLessThan(stats.frame.minY, browse.frame.minY, "Statistics above Browse (N25.1)")
        XCTAssertFalse(element(app, "stats.page.content").exists)
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey("s", modifierFlags: [.command, .shift])
        XCTAssertTrue(element(app, "stats.page.content").waitForExistence(timeout: 30), "⇧⌘S shows the page")
        // The first time on a device: All Decks and All (S3.3).
        XCTAssertEqual(element(app, "stats.toolbar.deck").value as? String, "All Decks")
        let all = element(app, "stats.toolbar.period.all")
        XCTAssertTrue(all.waitForExistence(timeout: 10))
        // A segment reads as selected, or (the Mac's radio button) with the value 1.
        XCTAssertTrue(all.isSelected || (all.value as? Int) == 1 || (all.value as? String) == "1", "All is the first period")
        // Sections are added after the first frame. Exercise the native jump
        // command as well as the initial section, including below the fold.
        for (section, title) in [("knowledge", "Knowledge"), ("reviews", "Reviews"), ("cards", "Cards"),
                                 ("comingUp", "Coming Up"), ("answering", "Answering"),
                                 ("memory", "Memory"), ("decks", "Decks")] {
            app.menuBars.menuBarItems["View"].click()
            app.menuBars.menuItems["Go to Section"].hover()
            let item = app.menuBars.menuItems[title].firstMatch
            XCTAssertTrue(item.waitForExistence(timeout: 5))
            item.click()
            XCTAssertTrue(element(app, "stats.section.\(section).heading").waitForExistence(timeout: 5), "Section \(section)")
        }
        // The page comes back to the section it was left at (R5), though it opens on its first
        // sections and adds the others.
        let heading = element(app, "stats.section.answering.heading")
        app.menuBars.menuBarItems["View"].click()
        app.menuBars.menuItems["Go to Section"].hover()
        app.menuBars.menuItems["Answering"].firstMatch.click()
        let content = element(app, "stats.page.content")
        func atTheTop() -> Bool {
            // Frames are rounded: one point of tolerance.
            heading.exists && content.exists && (-1..<120).contains(heading.frame.minY - content.frame.minY)
        }
        func waitAtTheTop() -> Bool {
            let limit = Date().addingTimeInterval(10)
            while Date() < limit, !atTheTop() { RunLoop.current.run(until: Date().addingTimeInterval(0.2)) }
            return atTheTop()
        }
        XCTAssertTrue(waitAtTheTop(), "Answering at the top: \(heading.frame) in \(content.frame)")
        RunLoop.current.run(until: Date().addingTimeInterval(1))
        today.click()
        XCTAssertTrue(content.waitForNonExistence(timeout: 10))
        app.typeKey("s", modifierFlags: [.command, .shift])
        XCTAssertTrue(waitAtTheTop(), "Back at Answering: \(heading.frame) in \(content.frame)")
        RunLoop.current.run(until: Date().addingTimeInterval(1))
        XCTAssertTrue(atTheTop(), "Still there once every section is added: \(heading.frame)")
    }

    func testByDeckKeepsCardRowsWithoutReviews() throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundle = try build.bundleIdentifier
        guard build.configuration == .debug, build.hasHooks, bundle.hasSuffix(".dev") else {
            throw XCTSkip("The sample route requires a Debug development build with test hooks")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(locale: "en_US", animations: false, windowSize: "large",
                                           route: "stats/chart/by-deck/empty").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }

        let languages = element(app, "stats.byDeck.row.1700000000101-false")
        XCTAssertTrue(languages.waitForExistence(timeout: 30), "Card-bearing rows appear without reviews")
        for (id, label) in [
            ("1700000000101-false", "Languages, Cards 2,610, Reviews 0, Retention —, Time 0.0%"),
            ("1700000000104-false", "Science, Cards 1,178, Reviews 0, Retention —, Time 0.0%"),
            ("1700000000106-false", "Music, Cards 421, Reviews 0, Retention —, Time 0.0%"),
        ] {
            XCTAssertEqual(element(app, "stats.byDeck.row.\(id)").label, label)
        }
        XCTAssertEqual(element(app, "stats.box.byDeck.table").label, "By Deck")
    }

    /// U295's deferred case: a pinned selection stays pinned while its box shows a loading phase
    /// (the plot loses focus to it), and still shows once the box is ready again. The `slow`
    /// sample answers a tier every two seconds, so the loading phase is long enough to see.
    func testLoadingPhaseKeepsAPinnedSelection() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        let bundle = try BuildUnderTest.current().bundleIdentifier
        app.launchArguments = MeguriLaunch(locale: "en_US", animations: false, windowSize: "large",
                                           route: "stats/page/slow").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        // The plot's label is the box's title while it loads, its sentence once ready (S15).
        let plot = element(app, "stats.box.knowledgeOverTime.plot")
        let ready = NSPredicate(format: "exists == true AND label BEGINSWITH 'Estimated knowledge'")
        let loading = NSPredicate(format: "exists == true AND label == 'Knowledge Over Time'")
        XCTAssertTrue(wait(plot, ready, 40), "Knowledge Over Time filled")
        try app.bringToFront(bundleIdentifier: bundle)
        // A click in the plot pins the bar under it (S8.3).
        plot.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.5)).click()
        XCTAssertTrue(pinned(bundle), "The click pinned a selection")
        // The kept results go (as on CollectionReplaced): the box reads again, loading.
        post("\(bundle).testhooks.statsReload")
        XCTAssertTrue(wait(plot, loading, 10), "The box reads again: a loading phase")
        XCTAssertTrue(pinned(bundle), "Pinned while loading")
        XCTAssertTrue(wait(plot, ready, 40), "The box filled again")
        XCTAssertTrue(pinned(bundle), "The selection stayed pinned through the loading phase")
    }

    private func wait(_ target: XCUIElement, _ predicate: NSPredicate, _ timeout: TimeInterval) -> Bool {
        XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: predicate, object: target)], timeout: timeout) == .completed
    }

    /// S8.3 and S14 with real clicks (U297): the plot's click pins the bar under it, Right moves
    /// the pin, Esc clears it, a click on another chart moves the pin there and a click outside
    /// every chart unpins. Before U297 the plot's click-to-focus interaction took the click, so a
    /// click never pinned anything (`testLoadingPhaseKeepsAPinnedSelection` failed on it).
    func testAClickPinsAndKeysAndClicksElsewhereMoveOrClearIt() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        let bundle = try BuildUnderTest.current().bundleIdentifier
        app.launchArguments = MeguriLaunch(locale: "en_US", animations: false, windowSize: "large",
                                           route: "stats/page/typical").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        XCTAssertTrue(waitForValue(element(app, "stats.strip.mature")))
        let knowledge = element(app, "stats.box.knowledgeOverTime.plot")
        let retention = element(app, "stats.box.retention.plot")
        XCTAssertTrue(knowledge.waitForExistence(timeout: 10) && retention.exists)
        func after(_ action: () -> Void) throws -> String {
            try app.bringToFront(bundleIdentifier: bundle)
            action()
            Thread.sleep(forTimeInterval: 0.6)
            return selections(bundle)
        }
        let hovered = try after { knowledge.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.5)).hover() }
        XCTAssertTrue(hovered.hasPrefix("knowledgeOverTime:") && hovered.hasSuffix(":false"), "Hover shows, unpinned: \(hovered)")
        let clicked = try after { knowledge.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.5)).click() }
        let bin = try XCTUnwrap(Self.bin(clicked, "knowledgeOverTime", pinned: true), "A click pins: \(clicked)")
        let moved = try after { app.typeKey(.rightArrow, modifierFlags: []) }
        XCTAssertEqual(Self.bin(moved, "knowledgeOverTime", pinned: true), bin + 1, "Right moves the pin: \(moved)")
        XCTAssertEqual(try after { app.typeKey(.escape, modifierFlags: []) }, "none", "Esc clears")
        _ = try after { knowledge.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).click() }
        let other = try after { retention.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).click() }
        XCTAssertNotNil(Self.bin(other, "retention", pinned: true), "Another chart's click pins there: \(other)")
        XCTAssertFalse(other.contains("knowledgeOverTime:"), "and unpins the first: \(other)")
        // Tab moves the keyboard focus on and the pin stays (2026-11-24: focus moving off a pinned
        // plot no longer unpins it).
        let tabbed = try after { app.typeKey("\t", modifierFlags: []) }
        XCTAssertNotNil(Self.bin(tabbed, "retention", pinned: true), "Tab keeps the pin: \(tabbed)")
        let tabbedTwice = try after { app.typeKey("\t", modifierFlags: []) }
        XCTAssertNotNil(Self.bin(tabbedTwice, "retention", pinned: true), "A second Tab too: \(tabbedTwice)")
        // Esc from where focus went clears the pin it left (the page's own Esc).
        XCTAssertEqual(try after { app.typeKey(.escape, modifierFlags: []) }, "none", "Esc clears a pin focus has left")
        let repinned = try after { retention.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).click() }
        XCTAssertNotNil(Self.bin(repinned, "retention", pinned: true), "A click pins again: \(repinned)")
        // The Knowledge box's figure, outside every plot.
        let outside = try after {
            element(app, "stats.box.knowledgeOverTime").coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.15)).click()
        }
        XCTAssertEqual(outside, "none", "A click outside every chart unpins")
    }

    /// The bin of `box` in `statsSelected`'s answer, when its pin is `pinned`.
    private static func bin(_ answer: String, _ box: String, pinned: Bool) -> Int? {
        for item in answer.split(separator: ",") {
            let parts = item.split(separator: ":")
            if parts.count == 3, parts[0] == box, parts[2] == String(pinned) { return Int(parts[1]) }
        }
        return nil
    }

    /// Asks the app for every box's selection (`statsQuerySelection`, answered `statsSelected`
    /// with `<box>:<bin>:<pinned>` items, or "none" when no box holds one); a missing answer fails.
    private func selections(_ bundle: String) -> String {
        final class Box: @unchecked Sendable { var text = "no answer" }
        let box = Box()
        let expectation = XCTNSNotificationExpectation(name: Notification.Name("\(bundle).testhooks.statsSelected"), object: nil,
                                                       notificationCenter: DistributedNotificationCenter.default())
        expectation.handler = { notification in
            box.text = notification.object as? String ?? "?"
            return true
        }
        post("\(bundle).testhooks.statsQuerySelection")
        let answered = XCTWaiter().wait(for: [expectation], timeout: 3) == .completed
        XCTAssertTrue(answered, "The app answers every selection query")
        return box.text
    }

    /// Asks the app whether a box holds a pinned selection (`statsQueryPin`, answered `statsPinned`).
    private func pinned(_ bundle: String) -> Bool {
        let answer = XCTNSNotificationExpectation(name: Notification.Name("\(bundle).testhooks.statsPinned"), object: nil,
                                                  notificationCenter: DistributedNotificationCenter.default())
        post("\(bundle).testhooks.statsQueryPin")
        return XCTWaiter().wait(for: [answer], timeout: 3) == .completed
    }
    #endif

    // MARK: Keyboard

    /// S14: Tab moves through the deck pop-up and the period control, then box by box: the
    /// header, then its switches. XCUITest reports keyboard focus on iOS only (app/AGENTS.md).
    func testTabWalksTheToolbarThenTheBoxes() throws {
        #if os(macOS)
        throw XCTSkip("XCUITest reports keyboard focus on iOS only")
        #else
        guard UIDevice.current.userInterfaceIdiom == .pad else { throw XCTSkip("The sidebar page is the iPad's (U304 has the iPhone's)") }
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(locale: "en_US", animations: false, route: "stats/page/typical").arguments
            + ["-MeguriSizeClass", "regular"]
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        XCTAssertTrue(element(app, "stats.box.knowledgeOverTime.header").waitForExistence(timeout: 20))
        var order: [String] = []
        for _ in 0..<6 {
            app.typeKey("\t", modifierFlags: [])
            let focused = app.descendants(matching: .any).matching(NSPredicate(format: "hasFocus == true")).firstMatch
            order.append(focused.exists ? focused.identifier : "")
        }
        // The box titles are plain headings until a chart's page exists (U302): Tab goes from the
        // toolbar to each box's switches and plot (S14 without its header buttons).
        let expected = ["stats.toolbar.deck", "stats.toolbar.period", "stats.box.knowledgeOverTime.plot",
                        "stats.boxSwitch.retentionKind", "stats.box.retention.plot", "stats.box.forgotten.plot"]
        if order.allSatisfy(\.isEmpty) {
            // iPadOS moves Tab focus between buttons only with Full Keyboard Access, a device
            // setting the simulator pool leaves off: nothing here can be read.
            throw XCTSkip("Tab moved no focus: buttons take Tab focus only with Full Keyboard Access on")
        }
        let tail = Array(order.drop { $0 != "stats.toolbar.deck" })
        XCTAssertGreaterThanOrEqual(tail.count, 4, "Tab reached the deck pop-up and went on: \(order)")
        XCTAssertEqual(Array(tail.prefix(min(tail.count, expected.count))), Array(expected.prefix(tail.count)), "Tab order \(order)")
        #endif
    }

    // MARK: Support

    #if os(macOS)
    private func launchFixture(rollout: String?) throws -> (XCUIApplication, String) {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundle = try build.bundleIdentifier
        guard build.hasHooks, bundle.hasSuffix(".dev") else {
            throw XCTSkip("The generated recipe requires an isolated development test container")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(
            fixture: build.repositoryRoot.appending(path: "build/fixtures/recipes/local-review-1", directoryHint: .isDirectory),
            now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris", locale: "en_US", animations: false,
            extra: rollout.map { ["-MeguriStatsRollout", $0] } ?? []).arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        XCTAssertTrue(element(app, "shell.root.sidebar.home").waitForExistence(timeout: 30),
                      "Stage the generated local-review-1 fixture through tools/mg")
        return (app, bundle)
    }

    private func post(_ name: String) {
        DistributedNotificationCenter.default().postNotificationName(
            Notification.Name(name), object: nil, userInfo: nil, deliverImmediately: true)
    }
    #endif

    private func waitForValue(_ target: XCUIElement) -> Bool {
        XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == true AND value != ''"),
                                                         object: target)], timeout: 30) == .completed
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }
}
