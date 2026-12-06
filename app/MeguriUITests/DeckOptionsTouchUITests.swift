#if os(iOS)
import Foundation
import UIKit
import XCTest

/// Deck Options on iPhone and iPad (N20.9, owner's picks 1B, 2C, 3B and 4A)
/// over the same MG recipe as the other touch journeys: the main page, a
/// section page, a choice list at compact width and its menu at regular width,
/// the scope menu, the save-unavailable row, Save and Cancel.
@MainActor final class DeckOptionsTouchUITests: XCTestCase {
    /// Begin on a clean draft: keyboard presentation alone used to change the
    /// nearly square Duo's measured posture, before even the first dirty edit.
    func testFirstNumericFocusKeepsTheCleanFormThenValidatesAndSaves() throws {
        let app = try launch(sizeClass: nil)
        defer { app.terminate() }
        let deck = try openDeckOptions(app)
        let save = element(app, "deckOptions.options.save")
        let field = try visible("deckOptions.options.option.newPerDay", app: app)
        let original = try XCTUnwrap(field.value as? String)
        XCTAssertFalse(save.isEnabled)
        field.coordinate(withNormalizedOffset: CGVector(dx: 0.97, dy: 0.5)).tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
        XCTAssertEqual(field.value as? String, original, "First focus must keep the clean draft")
        XCTAssertFalse(save.isEnabled, "Opening the keyboard must not dirty the draft")
        XCTAssertFalse(element(app, "deckOptions.options.cancel").exists)
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: original.count) + "3")
        XCTAssertTrue(waitForValue(field, "3"))
        // No second tap: entering the dirty state must keep the same field focused.
        field.typeText("7")
        XCTAssertTrue(waitForValue(field, "37"))
        XCTAssertTrue(save.isEnabled)
        capture(app, "deck-options-first-numeric-edit")
        try replace("deckOptions.options.option.newPerDay", with: "10000", app: app)
        try tap("deckOptions.options.option.reviewsPerDay", app: app)
        XCTAssertTrue(element(app, "deckOptions.options.saveBlocked").waitForExistence(timeout: 10))
        XCTAssertFalse(save.isEnabled)
        try replace("deckOptions.options.option.newPerDay", with: "37", app: app)
        XCTAssertTrue(wait { save.isEnabled })
        save.tap()
        XCTAssertTrue(save.waitForNonExistence(timeout: 20))
        XCTAssertTrue(element(app, "home.deck.page." + deck).waitForExistence(timeout: 15))
        _ = try openDeckOptions(app, deck: deck)
        XCTAssertTrue(waitForValue(element(app, "deckOptions.options.option.newPerDay"), "37"))
        XCTAssertFalse(element(app, "deckOptions.options.save").isEnabled)
    }

    func testNumericDraftKeepEditingAndDiscardRemainExplicit() throws {
        let app = try launch(sizeClass: nil)
        defer { app.terminate() }
        let deck = try openDeckOptions(app)
        let fieldID = "deckOptions.options.option.newPerDay"
        let original = try XCTUnwrap(element(app, fieldID).value as? String)
        let edited = original == "38" ? "39" : "38"
        try replace(fieldID, with: edited, app: app)
        try tap("deckOptions.options.cancel", app: app)
        let confirmation = app.staticTexts["Discard changes?"].firstMatch
        let discard = app.buttons["Discard"].firstMatch
        XCTAssertTrue(confirmation.waitForExistence(timeout: 10))
        XCTAssertTrue(discard.waitForExistence(timeout: 10))
        XCTAssertTrue(discard.isHittable)
        let keep = app.buttons["Keep Editing"].firstMatch
        if keep.exists {
            XCTAssertTrue(keep.isHittable)
            keep.tap()
        } else {
            // iOS 27.2's native popover omits the .cancel role button and
            // provides its own dismissal region instead.
            let dismiss = app.descendants(matching: .any).matching(NSPredicate(
                format: "identifier == %@ AND label == %@", "PopoverDismissRegion", "dismiss popup")).firstMatch
            XCTAssertTrue(dismiss.waitForExistence(timeout: 10))
            XCTAssertTrue(dismiss.isHittable)
            dismiss.tap()
        }
        XCTAssertTrue(discard.waitForNonExistence(timeout: 10))
        XCTAssertTrue(waitForValue(element(app, fieldID), edited), "Dismissing the confirmation must keep the draft")
        XCTAssertTrue(element(app, "deckOptions.options.save").isEnabled)
        try tap("deckOptions.options.cancel", app: app)
        XCTAssertTrue(confirmation.waitForExistence(timeout: 10))
        XCTAssertTrue(discard.waitForExistence(timeout: 10))
        XCTAssertTrue(discard.isHittable)
        discard.tap()
        XCTAssertTrue(element(app, "deckOptions.options.save").waitForNonExistence(timeout: 15))
        _ = try openDeckOptions(app, deck: deck)
        XCTAssertTrue(waitForValue(element(app, fieldID), original), "Discard must leave the saved value intact")
    }

    /// Compact on iPhone and iPad: a choice setting pushes its list.
    func testCompactChoiceListScopeMenuAndSave() throws {
        let app = try launch(sizeClass: "compact")
        defer { app.terminate() }
        let prefix = "deck-options-" + (UIDevice.current.userInterfaceIdiom == .pad ? "ipad-compact" : "iphone")
        let deck = try openDeckOptions(app)
        let save = element(app, "deckOptions.options.save")
        XCTAssertFalse(save.isEnabled, "A page that opens has nothing to save")
        XCTAssertFalse(element(app, "deckOptions.options.cancel").exists)
        XCTAssertTrue(element(app, "deckOptions.options.scope.newPerDay").exists, "The limit states its scope")
        capture(app, prefix + "-main")

        // 1B: Display Order's page, then Review sort order's list of choices.
        try tap("deckOptions.options.section.displayOrder", app: app)
        try tap("deckOptions.options.option.reviewOrder", app: app)
        let choice = try visible("deckOptions.options.choice.reviewOrder.4", app: app)
        XCTAssertFalse(element(app, "deckOptions.options.option.reviewOrder.help").exists, "No help button on the list")
        capture(app, prefix + "-choice-list")
        choice.tap()
        XCTAssertTrue(wait { choice.isSelected }, "The checkmark moves to the chosen order")
        try back(app)
        XCTAssertTrue(wait { (self.element(app, "deckOptions.options.option.reviewOrder").value as? String)?.contains("Descending intervals") == true
            || app.staticTexts["Descending intervals"].exists }, "The row shows the chosen order")
        try back(app)

        // The one Save covers the section page; Cancel replaces Back.
        XCTAssertTrue(wait { save.exists && save.isEnabled }, "A pick on a section page enables Save")
        XCTAssertTrue(element(app, "deckOptions.options.cancel").exists, "Cancel replaces Back while the draft differs")
        XCTAssertTrue(summary(app, .displayOrder).contains("Descending intervals"), "The section row's summary follows the pick")
        capture(app, prefix + "-changed")

        // 2C: This deck only, from the scope menu under the label.
        try tap("deckOptions.options.scope.newPerDay", app: app)
        let thisDeck = app.buttons.matching(NSPredicate(format: "label == %@", "This deck only")).firstMatch
        XCTAssertTrue(thisDeck.waitForExistence(timeout: 10))
        thisDeck.tap()
        XCTAssertTrue(wait { self.element(app, "deckOptions.options.scope.newPerDay").label.contains("This deck only") })
        capture(app, prefix + "-this-deck-only")

        // 4A: an error disables Save and the top row says why.
        try replace("deckOptions.options.option.newPerDay", with: "10000", app: app)
        try tap("deckOptions.options.option.reviewsPerDay", app: app)
        XCTAssertTrue(element(app, "deckOptions.options.saveBlocked").waitForExistence(timeout: 10), "The row says why")
        XCTAssertTrue(app.staticTexts["Correct the errors to save."].exists)
        XCTAssertFalse(save.isEnabled)
        dismissKeyboard(app)
        capture(app, prefix + "-save-blocked")
        try replace("deckOptions.options.option.newPerDay", with: "25", app: app)
        // Save is available at once; the errors row leaves when the correction commits (focus moves on).
        XCTAssertTrue(wait { save.isEnabled })
        try tap("deckOptions.options.option.reviewsPerDay", app: app)
        dismissKeyboard(app)
        XCTAssertTrue(wait { save.isEnabled && !self.element(app, "deckOptions.options.saveBlocked").exists })

        // Burying, for the record of a toggle page.
        try tap("deckOptions.options.section.burying", app: app)
        _ = try visible("deckOptions.options.option.buryNew", app: app)
        capture(app, prefix + "-burying")
        try back(app)

        try tap("deckOptions.options.save", app: app)
        XCTAssertTrue(save.waitForNonExistence(timeout: 20), "Save returns to the deck page")
        XCTAssertTrue(element(app, "home.deck.page." + deck).waitForExistence(timeout: 15))
        _ = try openDeckOptions(app, deck: deck)
        XCTAssertTrue(wait { self.summary(app, .displayOrder).contains("Descending intervals") }, "The saved order reads back")
        XCTAssertTrue(element(app, "deckOptions.options.scope.newPerDay").label.contains("This deck only"),
                      "The deck's own limit reads back")
        XCTAssertTrue(waitForValue(element(app, "deckOptions.options.option.newPerDay"), "25"))
    }

    /// Regular-width iPad: a choice setting is a trailing menu with its help button.
    func testIPadRegularChoiceMenuAndHelp() throws {
        guard UIDevice.current.userInterfaceIdiom == .pad else { throw XCTSkip("Wide iPad") }
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        let app = try launch(sizeClass: "regular")
        defer { app.terminate() }
        _ = try openDeckOptions(app)
        capture(app, "deck-options-ipad-regular-main")
        try tap("deckOptions.options.section.displayOrder", app: app)
        let picker = try visible("deckOptions.options.option.reviewOrder", app: app)
        let help = try visible("deckOptions.options.option.reviewOrder.help", app: app)
        XCTAssertFalse(help.frame.intersects(picker.frame), "The help button takes none of the menu's area")
        XCTAssertEqual(help.frame.midY, picker.frame.midY, accuracy: picker.frame.height / 2, "Label, help and menu share one line")
        capture(app, "deck-options-ipad-regular-display-order")
        picker.tap()
        let item = app.buttons.matching(NSPredicate(format: "label == %@", "Descending intervals")).firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 10))
        item.tap()
        try back(app)
        XCTAssertTrue(wait { self.element(app, "deckOptions.options.save").isEnabled }, "The menu pick enables Save")
        try tap("deckOptions.options.cancel", app: app)
        let discard = app.buttons["Discard"].firstMatch
        XCTAssertTrue(discard.waitForExistence(timeout: 10))
        discard.tap()
        XCTAssertTrue(element(app, "deckOptions.options.save").waitForNonExistence(timeout: 15), "Discard leaves the page")
    }

    /// The owner's follow-up of 2026-11-29 at compact width, at the default and
    /// the largest text size: the scope caption starts on its label's edge, the
    /// Advanced row has no summary, and the Advanced page explains each option,
    /// gives Maximum interval its unit and groups the global ones under All Decks.
    func testCompactAdvancedPageExplainsItsOptions() throws {
        let prefix = "deck-options-" + (UIDevice.current.userInterfaceIdiom == .pad ? "ipad-compact" : "iphone")
        for large in [false, true] {
            let app = try launch(sizeClass: "compact", extra: large
                ? ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"] : [])
            let name = prefix + (large ? "-largest-text" : "")
            _ = try openDeckOptions(app)
            capture(app, name + "-main-follow-up")
            if !large {
                // The drawn caption, not its frame, starts where the label is drawn.
                let scope = element(app, "deckOptions.options.scope.newPerDay")
                let title = app.staticTexts["New Cards per Day"].firstMatch
                XCTAssertTrue(scope.exists && title.exists)
                let caption = try XCTUnwrap(inkMinX(scope)), label = try XCTUnwrap(inkMinX(title))
                XCTAssertEqual(caption, label, accuracy: 1.5, "The caption is drawn where its label starts")
            }
            let advanced = try visible("deckOptions.options.section.advanced", app: app)
            let advancedText = [advanced.label, advanced.value as? String ?? ""].joined(separator: " ")
            XCTAssertFalse(advancedText.contains("day"), "The Advanced row has no summary: \(advancedText)")
            capture(app, name + "-advanced-row")
            advanced.tap()
            let unit = try visible("deckOptions.options.option.maximumInterval.unit", app: app)
            capture(app, name + "-advanced")
            let interval = element(app, "deckOptions.options.option.maximumInterval")
            XCTAssertEqual(unit.label, (interval.value as? String) == "1" ? "day" : "days", "Maximum interval shows its unit")
            XCTAssertTrue(shows(app, "The longest time Meguri sets between two reviews of a card."))
            _ = try visible("deckOptions.options.option.ignoreRevlogsBefore", app: app)
            XCTAssertTrue(shows(app, "Meguri ignores reviews from before this date when it works out how well you remember each card."))
            _ = try visible("deckOptions.options.allDecksHeader", app: app)
            for row in ["newCardsIgnoreReviewLimit", "applyAllParentLimits", "loadBalancer"] {
                let toggle = try visible("deckOptions.options.option." + row, app: app)
                XCTAssertFalse(toggle.label.contains("Global"), "\(row) no longer says Global: \(toggle.label)")
            }
            XCTAssertTrue(shows(app, "Spreads your reviews more evenly over the days."))
            _ = try visible("deckOptions.options.allDecksFooter", app: app)
            capture(app, name + "-advanced-all-decks")
            XCTAssertFalse(shows(app, "Global"), "No text on the page says Global")
            if !large {
                // The count line stays under the ignore date's description.
                // The switch trails its row; the middle of the row is its label.
                let ignore = try visible("deckOptions.options.option.ignoreRevlogsBefore", app: app)
                ignore.coordinate(withNormalizedOffset: CGVector(dx: 0.92, dy: 0.5)).tap()
                _ = try visible("deckOptions.options.ignoreCount", app: app)
                capture(app, name + "-advanced-ignore-on")
            }
            app.terminate()
        }
    }

    // MARK: Helpers

    /// Whether the page shows a text, in any element's label (a toggle's label holds its description).
    private func shows(_ app: XCUIApplication, _ text: String) -> Bool {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch.exists
    }

    /// Where an element's drawing starts, in screen points.
    private func inkMinX(_ element: XCUIElement) -> CGFloat? {
        guard let cgImage = element.screenshot().image.cgImage, let column = InkScan.firstColumn(cgImage) else { return nil }
        return element.frame.minX + CGFloat(column) * element.frame.width / CGFloat(cgImage.width)
    }

    @discardableResult
    private func openDeckOptions(_ app: XCUIApplication, deck known: String? = nil) throws -> String {
        let deck = try known ?? selectDeck("Preview Source", app: app)
        let pageMenu = element(app, "home.deck.actions")
        if pageMenu.waitForExistence(timeout: 10) {
            try tap("home.deck.actions", app: app)
        } else {
            let rows = HomeControls.deckRows(app, deckID: deck)
            XCTAssertTrue(wait { HomeControls.hittable(rows) != nil })
            try XCTUnwrap(HomeControls.hittable(rows)).press(forDuration: 1.2)
        }
        let options = app.descendants(matching: .any).matching(identifier: "home.deckMenu.options." + deck).firstMatch
        // At accessibility text sizes the menu scrolls: Deck Options is further down.
        for _ in 0..<6 where !options.waitForExistence(timeout: 3) {
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.55))
                .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2)))
        }
        if !options.exists { capture(app, "deck-menu-without-deck-options") }
        XCTAssertTrue(options.exists)
        options.tap()
        XCTAssertTrue(element(app, "deckOptions.options.save").waitForExistence(timeout: 20))
        XCTAssertTrue(wait { self.element(app, "deckOptions.options.option.newPerDay").exists })
        return deck
    }

    private func selectDeck(_ name: String, app: XCUIApplication) throws -> String {
        let home = app.descendants(matching: .any).matching(NSPredicate(format: "identifier IN %@",
            ["shell.root.tab.decks", "shell.root.sidebar.home"]))
        let decksTab = app.tabBars.buttons["Decks"].firstMatch
        if HomeControls.hittable(home) == nil && !decksTab.isHittable {
            let toggle = app.buttons["Toggle Sidebar"].firstMatch
            if toggle.exists && toggle.isHittable { toggle.tap() }
        }
        XCTAssertTrue(wait { HomeControls.hittable(home) != nil || decksTab.isHittable })
        try XCTUnwrap(HomeControls.hittable(home) ?? (decksTab.isHittable ? decksTab : nil)).tap()
        let rows = HomeControls.deckRows(app, labelContaining: name).matching(NSPredicate(
            format: "label == %@ OR label BEGINSWITH %@", name, name + ","))
        XCTAssertTrue(wait { HomeControls.hittable(rows) != nil })
        let row = try XCTUnwrap(HomeControls.hittable(rows))
        let id = try XCTUnwrap(HomeControls.deckID(row.identifier))
        row.tap()
        XCTAssertTrue(element(app, "home.deck.page." + id).waitForExistence(timeout: 15))
        return id
    }

    private enum Section: String { case displayOrder }
    /// A section row's label and value: its summary is part of the row's element.
    private func summary(_ app: XCUIApplication, _ section: Section) -> String {
        let row = element(app, "deckOptions.options.section." + section.rawValue)
        return [row.label, row.value as? String ?? ""].joined(separator: " ")
    }

    private func back(_ app: XCUIApplication) throws {
        // While the draft differs a section page shows its own Back (no history menu).
        let own = element(app, "deckOptions.options.back")
        if own.exists { own.tap(); return }
        let button = app.navigationBars.buttons.matching(NSPredicate(format: "label == %@", "Back")).firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 10))
        button.tap()
    }

    private func visible(_ id: String, app: XCUIApplication) throws -> XCUIElement {
        let target = element(app, id)
        if target.exists && target.isHittable { return target }
        let scroll = app.collectionViews.firstMatch
        for up in [false, true] {
            for _ in 0..<8 where !(target.exists && target.isHittable) {
                if up { scroll.swipeDown() } else { scroll.swipeUp() }
            }
        }
        XCTAssertTrue(wait { target.exists && target.isHittable }, id)
        return target
    }

    private func tap(_ id: String, app: XCUIApplication) throws {
        let target = try visible(id, app: app)
        XCTAssertTrue(wait { target.isEnabled }, id)
        target.tap()
    }

    private func replace(_ id: String, with text: String, app: XCUIApplication) throws {
        let target = try visible(id, app: app)
        // The value trails the field: a tap at its end puts the cursor after the text.
        target.coordinate(withNormalizedOffset: CGVector(dx: 0.97, dy: 0.5)).tap()
        let current = (target.value as? String) ?? ""
        target.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: current.count + 2) + text)
        XCTAssertTrue(waitForValue(target, text), id)
    }

    private func dismissKeyboard(_ app: XCUIApplication) {
        guard app.keyboards.firstMatch.exists else { return }
        // The Deck Options title is outside every field.
        app.navigationBars.firstMatch.staticTexts.firstMatch.tap()
        _ = app.keyboards.firstMatch.waitForNonExistence(timeout: 5)
    }

    private func launch(sizeClass: String?, extra: [String] = []) throws -> XCUIApplication {
        #if !targetEnvironment(simulator)
        throw XCTSkip("MG stages the generated recipe in the simulator VM")
        #endif
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        guard build.hasHooks, try build.bundleIdentifier.hasSuffix(".dev") else { throw XCTSkip("Synthetic development container required") }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(fixture: build.repositoryRoot.appending(path: "build/fixtures/recipes/filtered-study-1"),
            now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris", locale: "en_US", animations: false,
            extra: (sizeClass.map { ["-MeguriSizeClass", $0] } ?? []) + extra).arguments
        app.launch()
        XCTAssertTrue(element(app, "home.collection.add").waitForExistence(timeout: 25))
        return app
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        let matches = app.descendants(matching: .any).matching(identifier: id)
        return HomeControls.hittable(matches) ?? matches.firstMatch
    }

    private func capture(_ app: XCUIApplication, _ name: String) {
        let attachment = XCTAttachment(screenshot: app.windows.firstMatch.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func wait(_ condition: @MainActor () throws -> Bool) rethrows -> Bool {
        let deadline = Date().addingTimeInterval(15)
        while try !condition() {
            if Date() > deadline { return false }
            RunLoop.current.run(until: Date().addingTimeInterval(0.2))
        }
        return true
    }

    private func waitForValue(_ target: XCUIElement, _ value: String) -> Bool {
        wait { (target.value as? String) == value }
    }
}
#endif
