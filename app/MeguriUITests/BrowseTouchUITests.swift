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
