import Foundation
import XCTest
#if os(macOS)

/// N20.8: the Mac's visible native review menu, using only the synthetic
/// local-review recipe in the isolated development container in the test VM.
@MainActor
final class ReviewActionsMacUITests: XCTestCase {
    func testToolbarMenuShowsReviewActions() throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundleIdentifier = try build.bundleIdentifier
        guard build.hasHooks, bundleIdentifier.hasSuffix(".dev") else {
            throw XCTSkip("The generated recipe requires an isolated development test container")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(
            fixture: build.repositoryRoot.appending(path: "build/fixtures/recipes/local-review-1"),
            now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris", locale: "en_US",
            animations: false, appearance: "light").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        try app.bringToFront(bundleIdentifier: bundleIdentifier)

        let rows = HomeControls.deckRows(app, labelContaining: "Local Review")
        XCTAssertTrue(rows.firstMatch.waitForExistence(timeout: 20), "Stage the synthetic local-review-1 recipe")
        (HomeControls.hittable(rows) ?? rows.firstMatch).click()
        let study = element(app, "home.deck.study")
        XCTAssertTrue(study.waitForExistence(timeout: 10))
        study.click()
        let reveal = element(app, "review.session.reveal")
        XCTAssertTrue(reveal.waitForExistence(timeout: 20))
        let menu = app.menuButtons["review.session.actions"]
        XCTAssertTrue(menu.waitForExistence(timeout: 10))
        XCTAssertTrue(menu.isEnabled && menu.isHittable)
        let window = app.windows.firstMatch
        let close = element(app, "review.session.close")
        XCTAssertGreaterThan(menu.frame.midX, window.frame.midX, "In the toolbar's trailing corner")
        XCTAssertLessThan(abs(menu.frame.midY - close.frame.midY), 4, "In the same toolbar as Back to Decks")
        menu.click()

        // Menus are separate native windows. Capture the VM's screen before
        // assertions so a command, caption or keyboard-ownership failure keeps
        // the open menu visible in the evidence.
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = "review-actions-mac-menu-open"
        attachment.lifetime = .keepAlways
        add(attachment)
        XCTAssertEqual(menu.title, "Review actions")

        // Scope to this control's menu; the menu bar repeats these commands.
        let items = menu.menuItems
        let edit = items["review.menu.editNote"]
        XCTAssertTrue(edit.waitForExistence(timeout: 10))
        let commands = items.allElementsBoundByIndex
        XCTAssertEqual(commands.map(\.identifier),
                       ["review.menu.editNote", "review.menu.editTemplate", "", "review.menu.buryCard", "review.menu.suspendCard", "", "review.menu.deleteNote"])
        let titles = ["Edit Note", "Edit Template", "", "Bury Card", "Suspend Card", "", "Delete Note"]
        XCTAssertEqual(commands.map(\.title), titles,
                       "The complete native menu, in order (including the separator)")
        XCTAssertEqual(commands.map(\.isEnabled), [true, true, false, true, true, false, true],
                       "The separators are disabled and all five commands are enabled")

        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(edit.waitForNonExistence(timeout: 10))
        XCTAssertTrue(reveal.exists, "Dismissing the menu leaves the question unanswered")
        XCTAssertFalse(element(app, "review.session.rate.good").exists)

        menu.click()
        XCTAssertTrue(edit.waitForExistence(timeout: 10))
        XCTAssertTrue(edit.isEnabled && edit.isHittable)
        edit.click()
        let form = element(app, "review.editCurrent")
        XCTAssertTrue(form.waitForExistence(timeout: 15), "The toolbar menu opens Edit Note")
        let cancel = element(app, "review.editCurrent.cancel")
        XCTAssertTrue(cancel.waitForExistence(timeout: 10))
        XCTAssertTrue(cancel.isEnabled && cancel.isHittable)
        cancel.click()
        XCTAssertTrue(form.waitForNonExistence(timeout: 10), "Cancel closes the unchanged draft")
        XCTAssertTrue(reveal.exists, "Closing Edit Note returns to the unanswered card")
        XCTAssertFalse(element(app, "review.session.rate.good").exists)
    }

    /// A6: ⌘⌫ on a note with two cards asks in an alert, Esc and Cancel keep
    /// the card, Return never deletes, Delete deletes, and ⌘Z brings it back.
    func testDeleteNoteAsksForANoteWithSeveralCards() throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundleIdentifier = try build.bundleIdentifier
        guard build.hasHooks, bundleIdentifier.hasSuffix(".dev") else {
            throw XCTSkip("The generated recipe requires an isolated development test container")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(
            fixture: build.repositoryRoot.appending(path: "build/fixtures/recipes/typical-1"),
            now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris", locale: "en_US",
            animations: false, appearance: "light").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        try app.bringToFront(bundleIdentifier: bundleIdentifier)

        let rows = HomeControls.deckRows(app, labelContaining: "語彙")
        XCTAssertTrue(rows.firstMatch.waitForExistence(timeout: 20), "Stage the synthetic typical-1 recipe")
        (HomeControls.hittable(rows) ?? rows.firstMatch).click()
        let study = element(app, "home.deck.study")
        XCTAssertTrue(study.waitForExistence(timeout: 10))
        study.click()
        let reveal = element(app, "review.session.reveal")
        XCTAssertTrue(reveal.waitForExistence(timeout: 20))

        let message = app.staticTexts["Its 2 cards will also be deleted."]
        app.typeKey(.delete, modifierFlags: .command)
        XCTAssertTrue(message.waitForExistence(timeout: 10), "⌘⌫ asks about the note")
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = "review-delete-question-mac"
        attachment.lifetime = .keepAlways
        add(attachment)
        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(message.waitForNonExistence(timeout: 10))
        XCTAssertTrue(reveal.exists, "Esc keeps the card")
        let undo = app.menuBars.menuItems["Undo Delete Note"]
        XCTAssertFalse(undo.exists, "Nothing was deleted")

        let menu = app.menuButtons["review.session.actions"]
        menu.click()
        let delete = menu.menuItems["review.menu.deleteNote"]
        XCTAssertTrue(delete.waitForExistence(timeout: 10))
        delete.click()
        XCTAssertTrue(message.waitForExistence(timeout: 10))
        app.typeKey(.return, modifierFlags: [])
        XCTAssertFalse(undo.waitForExistence(timeout: 2), "Return never deletes")
        if !message.exists {
            app.typeKey(.delete, modifierFlags: .command)
            XCTAssertTrue(message.waitForExistence(timeout: 10))
        }
        app.sheets.buttons["Delete"].firstMatch.click()
        XCTAssertTrue(message.waitForNonExistence(timeout: 10))
        XCTAssertTrue(undo.waitForExistence(timeout: 10), "One undo step, named for the deletion")
        XCTAssertTrue(reveal.waitForExistence(timeout: 10), "The next card, on its question side")
        app.typeKey("z", modifierFlags: .command)
        XCTAssertTrue(undo.waitForNonExistence(timeout: 10), "The note is back")
        XCTAssertTrue(reveal.waitForExistence(timeout: 10))
    }

    /// F1 (2026-11-25): Edit Note is its own window over the review. Back to
    /// Decks cannot end the review while it is open, Cancel sits beside Save
    /// at its bottom trailing corner, and ⌘W, Esc or Discard return to the
    /// same unanswered card.
    func testEditNoteWindowKeepsTheReview() throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundleIdentifier = try build.bundleIdentifier
        guard build.hasHooks, bundleIdentifier.hasSuffix(".dev") else {
            throw XCTSkip("The generated recipe requires an isolated development test container")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(
            fixture: build.repositoryRoot.appending(path: "build/fixtures/recipes/local-review-1"),
            now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris", locale: "en_US",
            animations: false, appearance: "light").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        try app.bringToFront(bundleIdentifier: bundleIdentifier)

        let rows = HomeControls.deckRows(app, labelContaining: "Local Review")
        XCTAssertTrue(rows.firstMatch.waitForExistence(timeout: 20), "Stage the synthetic local-review-1 recipe")
        (HomeControls.hittable(rows) ?? rows.firstMatch).click()
        let study = element(app, "home.deck.study")
        XCTAssertTrue(study.waitForExistence(timeout: 10))
        study.click()
        let reveal = element(app, "review.session.reveal")
        XCTAssertTrue(reveal.waitForExistence(timeout: 20))
        let close = element(app, "review.session.close")
        XCTAssertTrue(close.isEnabled, "Back to Decks acts while no note is edited")

        let menu = app.menuButtons["review.session.actions"]
        func openEditNote() -> XCUIElement {
            XCTAssertTrue(menu.waitForExistence(timeout: 10))
            menu.click()
            let edit = menu.menuItems["review.menu.editNote"]
            XCTAssertTrue(edit.waitForExistence(timeout: 10))
            edit.click()
            let window = app.windows["review.editCurrent.window"]
            XCTAssertTrue(window.waitForExistence(timeout: 15), "Review actions › Edit Note opens its own window")
            return window
        }
        var editWindow = openEditNote()
        let form = element(app, "review.editCurrent")
        XCTAssertTrue(form.waitForExistence(timeout: 15))
        XCTAssertTrue(editWindow.title.hasPrefix("Question"), "The window names the note: \(editWindow.title)")
        XCTAssertTrue(reveal.exists && close.exists, "The review stays visible beside the window")
        let facts = editWindow.descendants(matching: .any).matching(identifier: "review.editCurrent.subtitle").firstMatch
        XCTAssertTrue(facts.waitForExistence(timeout: 10), "The note type and deck head the form")
        let cancel = editWindow.descendants(matching: .any).matching(identifier: "review.editCurrent.cancel").firstMatch
        let save = editWindow.descendants(matching: .any).matching(identifier: "review.editCurrent.done").firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 10) && save.waitForExistence(timeout: 10))
        XCTAssertEqual(save.label, "Save")
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = "review-edit-note-window"
        attachment.lifetime = .keepAlways
        add(attachment)

        XCTAssertFalse(close.isEnabled, "Back to Decks cannot end the review while the note is edited")
        XCTAssertLessThan(abs(cancel.frame.midY - save.frame.midY), 4, "Cancel and Save share the bottom row")
        XCTAssertLessThan(cancel.frame.maxX, save.frame.minX, "Cancel comes before Save")
        XCTAssertGreaterThan(cancel.frame.minX, editWindow.frame.midX, "Both sit at the trailing end")
        XCTAssertGreaterThan(cancel.frame.midY, editWindow.frame.midY, "Both sit at the bottom")

        // ⌘W on the unchanged note closes only the edit window.
        app.typeKey("w", modifierFlags: .command)
        XCTAssertTrue(editWindow.waitForNonExistence(timeout: 10), "Command-W closes the unchanged note's window")
        XCTAssertTrue(reveal.waitForExistence(timeout: 10), "The review stays on the unanswered card")
        XCTAssertTrue(close.isEnabled, "Back to Decks acts again once the window has closed")

        // A changed draft asks before it is thrown away, on the edit window.
        editWindow = openEditNote()
        app.typeText(" edited")
        app.typeKey("w", modifierFlags: .command)
        let prompt = editWindow.sheets.containing(NSPredicate(format: "elementType == %d AND label == %@",
                                                              XCUIElement.ElementType.button.rawValue, "Discard")).firstMatch
        let keep = prompt.buttons["Keep Editing"]
        let discard = prompt.buttons["Discard"]
        XCTAssertTrue(prompt.waitForExistence(timeout: 10) && discard.exists && keep.exists,
                      "Command-W on a changed draft asks to discard")
        keep.click()
        XCTAssertTrue(prompt.waitForNonExistence(timeout: 10))
        XCTAssertTrue(editWindow.exists, "Keep Editing leaves the window open")
        XCTAssertFalse(close.isEnabled)
        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(discard.waitForExistence(timeout: 10), "Esc asks the same question")
        discard.click()
        XCTAssertTrue(editWindow.waitForNonExistence(timeout: 10), "Discard closes the window")
        XCTAssertTrue(reveal.waitForExistence(timeout: 10), "The review stays on the unanswered card")
        XCTAssertFalse(element(app, "review.session.rate.good").exists)
        XCTAssertTrue(close.isEnabled, "Back to Decks acts again once the window has closed")
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }
}
#endif
