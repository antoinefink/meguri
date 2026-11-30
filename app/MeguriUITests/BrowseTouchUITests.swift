import Foundation
import XCTest

/// Browse on the iPhone (`browser/workspace` V14.3; contract N21.10), over the sample
/// collection's routes: the Browse tab after Statistics, the two-line rows under the filter
/// bar with its Filter button, the More menu, a tap that pushes the note page and Back to
/// the list, Select mode starting with no row selected, and the Filter menu and picker of
/// option D (2026-11-29).
@MainActor
final class BrowseTouchUITests: XCTestCase {
    override func setUp() async throws {
        try await super.setUp()
        #if os(macOS)
        throw XCTSkip("The touch Browse tab is the iPhone's and the Duo's")
        #else
        guard UIDevice.current.userInterfaceIdiom == .phone else { throw XCTSkip("Run on an iPhone (N21.10)") }
        guard try BuildUnderTest.current().hasHooks else { throw XCTSkip("The browse/… routes need a build with test hooks") }
        continueAfterFailure = false
        #endif
    }

    #if os(iOS)
    /// Settled production cards: the WebKit preview and native More menu follow Next.
    /// The package regressions cover the two in-flight selection windows.
    func testRealNotePreviewAndMoreFollowNext() throws {
        let build = try BuildUnderTest.current()
        guard build.hasHooks, try build.bundleIdentifier.hasSuffix(".dev") else {
            throw XCTSkip("The generated recipe requires an isolated development test container")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(fixture: build.repositoryRoot.appending(path: "build/fixtures/recipes/local-review-1"),
            now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris", locale: "en_US", animations: false,
            extra: ["-MeguriSizeClass", "compact"]).arguments
        app.launch()
        defer { app.terminate() }

        let browse = element(app, "shell.root.tab.browse")
        XCTAssertTrue(browse.waitForExistence(timeout: 20), "The production shell")
        browse.tap()
        let list = element(app, "browse.touch.list")
        XCTAssertTrue(list.waitForExistence(timeout: 20), "The real collection's Cards list")
        let rows = list.descendants(matching: .any).matching(NSPredicate(
            format: "identifier BEGINSWITH %@ AND label CONTAINS %@", "browse.touch.row.", "Question "))
        // SwiftUI can propagate one row ID to more than one native element.
        let loaded = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            Set(rows.allElementsBoundByIndex.map(\.identifier)).count >= 2
        }, object: nil)
        XCTAssertEqual(XCTWaiter().wait(for: [loaded], timeout: 20), .completed, "Two loaded card rows")
        var identifiers = Set<String>()
        let distinctRows = rows.allElementsBoundByIndex.filter { identifiers.insert($0.identifier).inserted }
        let first = try XCTUnwrap(distinctRows.first), second = try XCTUnwrap(distinctRows.dropFirst().first)
        // Four distinct Basic one-card notes have Question 1 through Question 4.
        // Read the loaded rows rather than assume the collection's source order.
        func question(_ row: XCUIElement) throws -> String {
            let matches = (1...4).map { "Question \($0)" }.filter { row.label.contains($0) }
            XCTAssertEqual(matches.count, 1, "One distinct question in \(row.label)")
            return try XCTUnwrap(matches.first)
        }
        let firstQuestion = try question(first), secondQuestion = try question(second)
        let prefix = "browse.touch.row."
        let firstID = String(first.identifier.dropFirst(prefix.count))
        let secondID = String(second.identifier.dropFirst(prefix.count))
        XCTAssertNotNil(Int64(firstID), "Cards-mode row suffix is the actual card ID")
        XCTAssertNotNil(Int64(secondID))
        XCTAssertNotEqual(firstID, secondID)
        XCTAssertNotEqual(firstQuestion, secondQuestion)

        func assertCardInfo(_ expectedID: String) {
            let more = element(app, "browse.note.more")
            XCTAssertTrue(more.waitForExistence(timeout: 10), "The note's native More menu")
            XCTAssertTrue(more.isEnabled && more.isHittable)
            more.tap()
            // iOS system menus can drop the action's accessibility identifier.
            let info = app.buttons.matching(NSPredicate(format: "label == %@", "Card Info")).firstMatch
            XCTAssertTrue(info.waitForExistence(timeout: 5))
            XCTAssertTrue(info.isEnabled && info.isHittable)
            info.tap()
            let row = element(app, "cardInfo.row.card_id")
            // As in FilteredStudyUITests, include native descendant text when
            // XCUI exports the LabeledContent value there instead of row.value.
            let expectedCard = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
                guard row.exists else { return false }
                let text = ([row] + row.descendants(matching: .staticText).allElementsBoundByIndex)
                    .flatMap { [$0.label, $0.value as? String ?? ""] }.joined(separator: "\n")
                return text.components(separatedBy: CharacterSet.decimalDigits.inverted).contains(expectedID)
            }, object: nil)
            XCTAssertEqual(XCTWaiter().wait(for: [expectedCard], timeout: 15), .completed,
                           "Card Info must show card \(expectedID)")
            let done = app.navigationBars.buttons["Done"].firstMatch
            XCTAssertTrue(done.waitForExistence(timeout: 5))
            done.tap()
            XCTAssertTrue(row.waitForNonExistence(timeout: 10), "Done closes Card Info")
        }

        first.tap()
        XCTAssertTrue(element(app, "browse.note.page").waitForExistence(timeout: 10))
        // Scope the actual question text to preview WebKit, excluding the field editor.
        let preview = element(app, "browse.note.preview")
        let oldText = preview.webViews.staticTexts.matching(NSPredicate(format: "label == %@", firstQuestion)).firstMatch
        XCTAssertTrue(oldText.waitForExistence(timeout: 20), "The first card actually renders in the preview")
        assertCardInfo(firstID)

        let next = element(app, "browse.note.next")
        XCTAssertTrue(next.waitForExistence(timeout: 10))
        XCTAssertTrue(next.isEnabled && next.isHittable)
        next.tap()
        let newText = preview.webViews.staticTexts.matching(NSPredicate(format: "label == %@", secondQuestion)).firstMatch
        XCTAssertTrue(newText.waitForExistence(timeout: 20), "Next renders the second row's distinct question")
        XCTAssertTrue(oldText.waitForNonExistence(timeout: 10), "The first question is absent from the preview")
        assertCardInfo(secondID)
    }

    func testTheListShowsTwoLineRowsUnderTheFilterBar() throws {
        let app = launch(route: "browse/table/typical")
        let list = element(app, "browse.touch.list")
        XCTAssertTrue(list.waitForExistence(timeout: 20), "The touch list")
        XCTAssertTrue(element(app, "browse.touch.filterBar").exists, "The filter bar")
        XCTAssertTrue(element(app, "browse.filterBar.add").exists, "Filter, always there")
        XCTAssertTrue(element(app, "browse.search.token.0").exists, "The query's Deck token as a button in the bar")
        let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'browse.touch.row.'")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 20), "Rows read")
        XCTAssertTrue(element(app, "browse.toolbar.more").exists, "More")
        // The search field holds the text only: no token inside it.
        let field = app.searchFields.firstMatch
        XCTAssertTrue(field.exists, "The search field under the bar")
        XCTAssertLessThan(field.frame.maxY, element(app, "browse.filterBar.add").frame.minY + 1, "The field sits over the filter bar's buttons")
    }

    func testATapPushesTheNotePageAndBackReturnsToTheList() throws {
        let app = launch(route: "browse/table/typical")
        let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'browse.touch.row.'")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 20), "Rows read")
        row.tap()
        XCTAssertTrue(element(app, "browse.note.page").waitForExistence(timeout: 10), "The note page")
        // The sample route reads no notes, so the page shows no note and no Previous / Next
        // (BrowseResultsTests covers those; the fixture captures show them).
        app.navigationBars.buttons.element(boundBy: 0).tap()
        XCTAssertTrue(element(app, "browse.touch.list").waitForExistence(timeout: 10), "Back at the list")
        XCTAssertFalse(element(app, "browse.note.page").exists)
    }

    func testSelectStartsWithNoRowSelected() throws {
        let app = launch(route: "browse/table/typical")
        XCTAssertTrue(element(app, "browse.touch.list").waitForExistence(timeout: 20))
        element(app, "browse.toolbar.more").tap()
        // A system menu's items carry no identifier on iOS: reach Select by its label.
        let select = app.buttons["Select"]
        XCTAssertTrue(select.waitForExistence(timeout: 5), "Select in More")
        select.tap()
        let title = element(app, "browse.toolbar.selected")
        XCTAssertTrue(title.waitForExistence(timeout: 5), "Select mode's title")
        XCTAssertEqual(title.label, "0 Selected", "Select starts with no row selected")
        element(app, "browse.toolbar.done").tap()
        XCTAssertTrue(element(app, "browse.toolbar.more").waitForExistence(timeout: 5), "Done leaves Select mode")
    }

    /// Option D (2026-11-29): Filter ▸ Flag is a submenu of the flags; choosing one adds a
    /// Flag token to the bar without the search field taking the focus.
    func testAFlagFromTheFilterMenuAddsATokenWithoutTheKeyboard() throws {
        let app = launch(route: "browse/table/typical")
        XCTAssertTrue(element(app, "browse.touch.list").waitForExistence(timeout: 20))
        XCTAssertFalse(element(app, "browse.search.token.1").exists, "Only the Deck token at first")
        element(app, "browse.filterBar.add").tap()
        // A system menu's items carry no identifier on iOS: reach them by their labels.
        let flag = app.buttons["Flag"]
        XCTAssertTrue(flag.waitForExistence(timeout: 5), "Flag in Filter")
        flag.tap()
        let red = app.buttons["Red"]
        XCTAssertTrue(red.waitForExistence(timeout: 5), "The flags in Flag's submenu")
        red.tap()
        XCTAssertTrue(element(app, "browse.search.token.1").waitForExistence(timeout: 5), "A Flag token in the bar")
        XCTAssertFalse(app.keyboards.firstMatch.exists, "No keyboard")
    }

    /// Option D: a long kind's picker sheet, Done writing its token.
    func testTheDeckPickerChoosesDecksAndDoneWritesTheToken() throws {
        let app = launch(route: "browse/filter-picker/deck")
        XCTAssertTrue(element(app, "browse.filterPicker.deck").waitForExistence(timeout: 20), "The Deck picker")
        XCTAssertTrue(element(app, "browse.filterPicker.negated").exists, "Is / Is Not")
        XCTAssertTrue(element(app, "browse.filterPicker.row.currentDeck").exists, "Current Deck first")
        let spanish = element(app, "browse.filterPicker.row.deck-2")
        XCTAssertTrue(spanish.waitForExistence(timeout: 10), "Español, under Languages, open because it is chosen")
        XCTAssertTrue(spanish.isSelected, "The token's deck checked")
        XCTAssertFalse(app.keyboards.firstMatch.exists, "The search field does not take the focus")
        let music = element(app, "browse.filterPicker.row.deck-5")
        XCTAssertTrue(music.exists, "Music Theory")
        music.tap()
        XCTAssertTrue(music.isSelected, "A tap checks a row")
        element(app, "browse.filterPicker.done").tap()
        XCTAssertTrue(element(app, "browse.touch.list").waitForExistence(timeout: 10))
        XCTAssertFalse(element(app, "browse.filterPicker.deck").exists, "Done closes the sheet")
        let deck = element(app, "browse.search.token.0")
        XCTAssertTrue(deck.waitForExistence(timeout: 5) && deck.label.contains("Music Theory"), "The Deck token holds both decks")
    }

    func testCancelLeavesTheQueryAsItWas() throws {
        let app = launch(route: "browse/filter-picker/deck")
        XCTAssertTrue(element(app, "browse.filterPicker.deck").waitForExistence(timeout: 20))
        let music = element(app, "browse.filterPicker.row.deck-5")
        XCTAssertTrue(music.waitForExistence(timeout: 10))
        music.tap()
        element(app, "browse.filterPicker.cancel").tap()
        let deck = element(app, "browse.search.token.0")
        XCTAssertTrue(deck.waitForExistence(timeout: 10))
        XCTAssertFalse(element(app, "browse.filterPicker.deck").exists, "Cancel closes the sheet")
        XCTAssertEqual(deck.label, "Deck Languages › Español", "Cancel leaves the Deck token as it was")
        XCTAssertFalse(element(app, "browse.search.token.1").exists, "and adds no token")
    }

    // MARK: Support

    private func launch(route: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(locale: "en_US", animations: false, route: route).arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        return app
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }
    #endif
}
