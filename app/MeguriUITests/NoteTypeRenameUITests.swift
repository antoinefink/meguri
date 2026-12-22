import Foundation
import XCTest

/// W12's Rename in the production workspace, on the synthetic typical-1
/// collection: in place in the Mac's list, in the system's alert on touch.
/// Runs only in the test VM.
@MainActor
final class NoteTypeRenameUITests: XCTestCase {
    private let basic = "noteTypes.list.row.1884308400000"

    #if os(macOS)
    func testRenameInPlaceCommitsCancelsAndKeepsTheSelection() throws {
        let app = try launch()
        let row = element(app, basic)
        XCTAssertTrue(row.waitForExistence(timeout: 20))
        row.click()
        assertTitle(app, "Meguri Basic – 178 notes · 178 cards")

        // Rename in the row's menu puts the whole name in a field in its place.
        row.rightClick()
        let rename = app.menus.menuItems.matching(NSPredicate(format: "title == 'Rename'")).allElementsBoundByIndex
        let command = try XCTUnwrap(rename.first { $0.isHittable }, "Rename is in the row's menu: \(app.menus.debugDescription)")
        capture(app.windows["main"], "note-type-rename-menu")
        command.click()
        let field = app.textFields["noteTypes.list.renameField"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        XCTAssertEqual(field.value as? String, "Meguri Basic")
        capture(app.windows["main"], "note-type-rename-field")
        app.typeText("Words")
        XCTAssertEqual(field.value as? String, "Words", "Typing replaces the selected name")
        app.typeKey(.return, modifierFlags: [])
        XCTAssertTrue(field.waitForNonExistence(timeout: 10))
        assertTitle(app, "Words – 178 notes · 178 cards")
        XCTAssertTrue(waitUntil { app.outlineRows.containing(.any, identifier: self.basic).firstMatch.isSelected })
        capture(app.windows["main"], "note-type-renamed")

        // The list has the keys again: Return edits, Escape keeps the name.
        app.typeKey(.return, modifierFlags: [])
        XCTAssertTrue(field.waitForExistence(timeout: 10), "Return on the row renames it")
        app.typeText("Dropped")
        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(field.waitForNonExistence(timeout: 10))
        assertTitle(app, "Words – 178 notes · 178 cards")
        XCTAssertFalse(app.sheets.firstMatch.exists)
    }

    /// Fields | Cards stays under the pointer: the same click point switches back and forth.
    func testFieldsAndCardsKeepsItsPlace() throws {
        let app = try launch()
        element(app, basic).click()
        XCTAssertTrue(element(app, "noteTypes.fields.table").waitForExistence(timeout: 20))
        let tabs = element(app, "noteTypes.list.tabs")
        XCTAssertTrue(tabs.waitForExistence(timeout: 10))
        let fields = tabs.frame
        capture(app.windows["main"], "note-types-fields")
        tabs.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.5)).click()
        XCTAssertTrue(element(app, "noteTypes.cards.cardTypesHeader").waitForExistence(timeout: 10))
        XCTAssertFalse(element(app, "noteTypes.fields.table").exists, "The hidden tab is out of reach")
        XCTAssertEqual(tabs.frame.midX, fields.midX, accuracy: 1)
        capture(app.windows["main"], "note-types-cards")
        tabs.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5)).click()
        XCTAssertTrue(element(app, "noteTypes.fields.table").waitForExistence(timeout: 10))
        XCTAssertFalse(element(app, "noteTypes.cards.cardTypesHeader").exists)
        XCTAssertEqual(tabs.frame.midX, fields.midX, accuracy: 1)
    }

    private func launch() throws -> XCUIApplication {
        guard CardSwapTimingGate.hypervisorPresent() == true else { throw XCTSkip("VM-only native interaction") }
        let app = try launchFixture()
        try app.bringToFront(bundleIdentifier: BuildUnderTest.current().bundleIdentifier)
        let section = element(app, "shell.root.sidebar.noteTypes")
        XCTAssertTrue(section.waitForExistence(timeout: 30))
        section.click()
        return app
    }

    private func assertTitle(_ app: XCUIApplication, _ expected: String) {
        XCTAssertTrue(waitUntil { app.windows["main"].title == expected }, "Expected \(expected), got \(app.windows["main"].title)")
    }
    #else
    func testRenameInTheSystemAlert() throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("The typical-1 collection is staged in the test VM's simulators")
        #else
        let app = try launchFixture()
        let sidebar = element(app, "shell.root.sidebar.noteTypes")
        let settings = app.tabBars.buttons["Settings"]
        XCTAssertTrue(waitUntil { sidebar.isHittable || settings.isHittable })
        if sidebar.isHittable {
            sidebar.tap()
        } else {
            settings.tap()
            let link = element(app, "settings.root.noteTypes")
            XCTAssertTrue(link.waitForExistence(timeout: 10))
            for _ in 0..<6 where !link.isHittable { app.swipeUp() }
            link.tap()
        }
        let row = element(app, basic)
        XCTAssertTrue(row.waitForExistence(timeout: 30))
        openRename(app, row)
        let alert = app.alerts["Rename Note Type"]
        XCTAssertTrue(alert.waitForExistence(timeout: 10))
        let field = alert.textFields.firstMatch
        XCTAssertEqual(field.value as? String, "Meguri Basic")
        capture(app, "touch-note-type-rename-alert")
        clear(field)
        XCTAssertFalse(alert.buttons["Rename"].isEnabled, "A blank name cannot be saved")
        field.typeText("Words")
        alert.buttons["Rename"].tap()
        XCTAssertTrue(alert.waitForNonExistence(timeout: 10))
        XCTAssertTrue(waitUntil { row.label.hasPrefix("Words") }, row.label)
        capture(app, "touch-note-type-renamed")

        openRename(app, row)
        XCTAssertTrue(alert.waitForExistence(timeout: 10))
        clear(field)
        field.typeText("Dropped")
        alert.buttons["Cancel"].tap()
        XCTAssertTrue(alert.waitForNonExistence(timeout: 10))
        XCTAssertTrue(row.label.hasPrefix("Words"), row.label)
        #endif
    }

    /// The sample collection refuses every rename: the reason shows once the name's alert has closed.
    func testARefusedRenameSaysSo() throws {
        continueAfterFailure = false
        guard try BuildUnderTest.current().hasHooks else { throw XCTSkip("Requires public view fixtures") }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(locale: "en_US", route: "notetypes/list/typical").arguments
        addTeardownBlock { @MainActor in app.terminate() }
        app.launch()
        let row = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'noteTypes.list.row.'")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 30))
        let label = row.label
        openRename(app, row)
        let alert = app.alerts["Rename Note Type"]
        XCTAssertTrue(alert.waitForExistence(timeout: 10))
        clear(alert.textFields.firstMatch)
        alert.textFields.firstMatch.typeText("Words")
        alert.buttons["Rename"].tap()
        let refused = app.alerts["Couldn’t Rename the Note Type"]
        XCTAssertTrue(refused.waitForExistence(timeout: 10))
        capture(app, "touch-note-type-rename-refused")
        refused.buttons.firstMatch.tap()
        XCTAssertTrue(refused.waitForNonExistence(timeout: 10))
        XCTAssertTrue(waitUntil { row.label == label }, row.label)
    }

    private func openRename(_ app: XCUIApplication, _ row: XCUIElement) {
        row.press(forDuration: 1)
        let action = element(app, "noteTypes.list.rename")
        XCTAssertTrue(action.waitForExistence(timeout: 10))
        capture(app, "touch-note-type-rename-menu")
        action.tap()
    }

    private func clear(_ field: XCUIElement) {
        field.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)).tap()
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: (field.value as? String)?.count ?? 0))
    }
    #endif

    private func launchFixture() throws -> XCUIApplication {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        guard build.hasHooks, try build.bundleIdentifier.hasSuffix(".dev") else { throw XCTSkip("Needs a development build with test hooks") }
        let app = XCUIApplication()
        // The literal recipe path lets MG find, generate and stage it in the VM.
        app.launchArguments = MeguriLaunch(
            fixture: build.repositoryRoot.appending(path: "build/fixtures/recipes/typical-1"),
            now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris", locale: "en_US", animations: false).arguments
        addTeardownBlock { @MainActor in app.terminate() }
        app.launch()
        return app
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }

    private func capture(_ element: XCUIElement, _ name: String) {
        let attachment = XCTAttachment(screenshot: element.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func waitUntil(timeout: TimeInterval = 20, _ condition: () -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if condition() { return true }
            RunLoop.current.run(until: Date().addingTimeInterval(0.1))
        }
        return condition()
    }
}
