import Foundation
import XCTest
#if os(macOS)
import AppKit
#endif

/// Browse's Card Preview window on the Mac (N21.12; Antoine's 1A 2A 3A of
/// 2026-12-06), over generated recipes on the real core: a double
/// click on a row opens one window on that card; Space flips it; Next, Previous
/// and the arrow keys move Browse's selection and keep its chosen side;
/// a fresh window starts on Front, and the toolbar's controls stay where they were (Play
/// always present, before Front | Back); Space in the table closes and reopens
/// it; ⌘W closes it. Each step attaches the window as a capture.
@MainActor
final class MacBrowseCardWindowTests: XCTestCase {
    #if os(macOS)
    func testCardWindowLight() throws { try cardWindow(appearance: "light") }
    func testCardWindowDark() throws { try cardWindow(appearance: "dark") }

    func testInlineAudioMouseClickKeepsFront() throws {
        let (app, bundle) = try launch(appearance: "light", fixture: "build/fixtures/recipes/review-editor-1")
        try app.bringToFront(bundleIdentifier: bundle)
        element(app, "shell.root.sidebar.browse").click()
        let filter = app.descendants(matching: .any).matching(NSPredicate(
            format: "identifier BEGINSWITH %@ AND label CONTAINS %@", "browse.sidebar.deck.", "Synthetic Long Audio")).firstMatch
        XCTAssertTrue(filter.waitForExistence(timeout: 15)); filter.click()
        let table = app.tables["browse.results.table"]
        XCTAssertTrue(waitUntil { table.tableRows.count == 1 })
        table.tableRows.element(boundBy: 0).coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5)).doubleClick()
        let window = app.windows["browse.cardWindow.window"]
        XCTAssertTrue(window.waitForExistence(timeout: 10))
        let card = window.webViews.firstMatch
        XCTAssertTrue(card.waitForExistence(timeout: 10))
        let side = element(window, "browse.cardWindow.preview.side")
        let answer = "Synthetic answer with audio"
        XCTAssertTrue(waitUntil {
            let text = self.cardText(card)
            return self.selected(side, "Front") && text.contains("Synthetic long card") && !text.contains(answer)
        }, "the rendered page starts on Front")

        let play = card.links.matching(NSPredicate(format: "label == %@", "Play audio")).firstMatch
        XCTAssertTrue(waitUntil { play.exists && play.isHittable }, "WebKit exposes the inline audio link")
        let flipped = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            self.selected(side, "Back") || self.cardText(card).contains(answer)
        }, object: nil)
        flipped.isInverted = true
        // A coordinate click sends a real mouse gesture through the host observer.
        play.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).click()
        // Cover the observer's 350 ms click window and native presentation.
        wait(for: [flipped], timeout: 2)
        XCTAssertTrue(selected(side, "Front") && cardText(card).contains("Synthetic long card"))
    }

    private func cardWindow(appearance: String) throws {
        let (app, bundle) = try launch(appearance: appearance)
        try app.bringToFront(bundleIdentifier: bundle)
        element(app, "shell.root.sidebar.browse").click()
        let table = app.tables.matching(identifier: "browse.results.table").firstMatch
        XCTAssertTrue(table.waitForExistence(timeout: 20), "Browse's table")
        XCTAssertTrue(waitUntil { table.tableRows.count > 3 }, "rows: \(table.tableRows.count)")
        let rows = table.tableRows

        // A double click opens the window on that row's card, on Front.
        try app.bringToFront(bundleIdentifier: bundle)
        rows.element(boundBy: 0).coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5)).doubleClick()
        let window = app.windows.matching(identifier: "browse.cardWindow.window").firstMatch
        XCTAssertTrue(window.waitForExistence(timeout: 10), "the Card Preview window opens")
        XCTAssertEqual(app.windows.matching(identifier: "browse.cardWindow.window").count, 1)
        // The card page keeps its own identifiers: the rendered card is the window's web view.
        let card = window.webViews.firstMatch
        XCTAssertTrue(card.waitForExistence(timeout: 10), "the card shows")
        let side = element(window, "browse.cardWindow.preview.side")
        XCTAssertTrue(side.waitForExistence(timeout: 10))
        XCTAssertTrue(waitUntil { self.selected(side, "Front") }, "a fresh window starts on Front")
        XCTAssertFalse(element(window, "browse.cardWindow.previous").isEnabled, "nothing before the first result")
        XCTAssertTrue(element(window, "browse.cardWindow.next").isEnabled)
        XCTAssertFalse(window.title.isEmpty, "the window names the note")
        // Play is always in the toolbar, before Front | Back, dimmed on a card without sound.
        let play = element(window, "browse.cardWindow.play")
        XCTAssertTrue(play.waitForExistence(timeout: 10), "Play is always in the toolbar")
        XCTAssertLessThanOrEqual(play.frame.maxX, side.frame.minX, "Play sits before Front | Back")
        sleep(1)
        capture(window, "card-window-front-\(appearance)")

        // Ordinary page clicks still flip through the isolated host observer.
        let frontText = cardText(card)
        XCTAssertFalse(frontText.isEmpty, "Front content has rendered")
        try app.bringToFront(bundleIdentifier: bundle)
        card.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.8)).click()
        XCTAssertTrue(waitUntil {
            let text = self.cardText(card)
            return self.selected(side, "Back") && !text.isEmpty && text != frontText
        }, "a plain card click renders Back")
        let backText = cardText(card)
        try app.bringToFront(bundleIdentifier: bundle)
        card.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.8)).click()
        XCTAssertTrue(waitUntil { self.selected(side, "Front") && self.cardText(card) == frontText },
                      "a second plain card click renders Front")

        // Space flips to Back.
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(" ", modifierFlags: [])
        XCTAssertTrue(waitUntil { self.selected(side, "Back") && self.cardText(card) == backText }, "Space renders Back")
        sleep(1)
        capture(window, "card-window-back-\(appearance)")

        // Next moves Browse's selection and keeps Back. Check the actual
        // answer too: a selected Back segment alone does not prove it rendered.
        let firstText = cardText(card)
        XCTAssertFalse(firstText.isEmpty, "the card's text is readable")
        let sideFrame = side.frame
        try app.bringToFront(bundleIdentifier: bundle)
        element(window, "browse.cardWindow.next").click()
        XCTAssertTrue(waitUntil { rows.element(boundBy: 1).isSelected }, "Next selects the next row")
        XCTAssertTrue(waitUntil { let text = self.cardText(card); return !text.isEmpty && text != firstText },
                      "the window shows the next card")
        XCTAssertTrue(waitUntil { self.selected(side, "Back") }, "Next keeps Back")
        let nextBackText = cardText(card)
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(" ", modifierFlags: [])
        XCTAssertTrue(waitUntil {
            let text = self.cardText(card)
            return self.selected(side, "Front") && !text.isEmpty && text != nextBackText
        }, "the next card's Front differs from the Back shown after navigation")
        let nextFrontText = cardText(card)
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(" ", modifierFlags: [])
        XCTAssertTrue(waitUntil { self.selected(side, "Back") && self.cardText(card) == nextBackText },
                      "Back restores the next card's actual answer")
        try app.bringToFront(bundleIdentifier: bundle)
        element(window, "browse.cardWindow.previous").click()
        XCTAssertTrue(waitUntil { rows.element(boundBy: 0).isSelected && self.selected(side, "Back") && self.cardText(card) == backText },
                      "Previous keeps Back and restores the first card's answer")
        try app.bringToFront(bundleIdentifier: bundle)
        element(window, "browse.cardWindow.next").click()
        XCTAssertTrue(waitUntil { rows.element(boundBy: 1).isSelected && self.selected(side, "Back") && self.cardText(card) == nextBackText })
        XCTAssertTrue(element(window, "browse.cardWindow.previous").isEnabled)
        XCTAssertTrue(play.exists && side.frame == sideFrame, "the toolbar's controls stay where they were")
        sleep(1)
        capture(window, "card-window-next-\(appearance)")
        // Capture row 3's answer through toolbar navigation before testing Right.
        try app.bringToFront(bundleIdentifier: bundle)
        element(window, "browse.cardWindow.next").click()
        XCTAssertTrue(waitUntil {
            let text = self.cardText(card)
            return rows.element(boundBy: 2).isSelected && self.selected(side, "Back") && !text.isEmpty && text != nextBackText
        }, "Next renders row 3 on Back")
        let thirdBackText = cardText(card)
        try app.bringToFront(bundleIdentifier: bundle)
        element(window, "browse.cardWindow.previous").click()
        XCTAssertTrue(waitUntil { rows.element(boundBy: 1).isSelected && self.selected(side, "Back") && self.cardText(card) == nextBackText },
                      "return to row 2 before testing Right")
        // → and ← step too.
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(.rightArrow, modifierFlags: [])
        XCTAssertTrue(waitUntil { rows.element(boundBy: 2).isSelected }, "→ selects the next row")
        XCTAssertTrue(waitUntil {
            rows.element(boundBy: 2).isSelected && self.selected(side, "Back") && self.cardText(card) == thirdBackText
        }, "→ restores row 3's exact answer")
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(.leftArrow, modifierFlags: [])
        XCTAssertTrue(waitUntil { rows.element(boundBy: 1).isSelected && self.selected(side, "Back") && self.cardText(card) == nextBackText },
                      "← selects the previous row and restores its answer")

        // The More menu.
        try app.bringToFront(bundleIdentifier: bundle)
        element(window, "browse.cardWindow.more").click()
        sleep(1)
        let menu = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        menu.name = "card-window-more-\(appearance)"
        menu.lifetime = .keepAlways
        add(menu)
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(.escape, modifierFlags: [])

        // Space in the table closes the window, and opens it again.
        try app.bringToFront(bundleIdentifier: bundle)
        rows.element(boundBy: 1).coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5)).click()
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(" ", modifierFlags: [])
        XCTAssertTrue(waitUntil { !window.exists }, "Space in the table closes the window")
        // Return shows the inspector and never opens the window (N21.12, 3A).
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(.return, modifierFlags: [])
        sleep(1)
        XCTAssertFalse(window.exists, "Return does not open the Card Preview")
        try app.bringToFront(bundleIdentifier: bundle)
        rows.element(boundBy: 1).coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5)).click()
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(" ", modifierFlags: [])
        XCTAssertTrue(window.waitForExistence(timeout: 10), "Space in the table opens it again")
        XCTAssertTrue(window.webViews.firstMatch.waitForExistence(timeout: 10), "the card shows again")
        XCTAssertTrue(waitUntil { self.selected(side, "Front") && self.cardText(card) == nextFrontText },
                      "reopening starts on Front and renders its actual content")

        // ⌘W closes the window; the main window stays.
        try app.bringToFront(bundleIdentifier: bundle)
        window.click()
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey("w", modifierFlags: .command)
        XCTAssertTrue(waitUntil { !window.exists }, "⌘W closes the window")
        XCTAssertTrue(table.exists, "the main window stays")
    }

    private func launch(appearance: String, fixture: String = "build/fixtures/recipes/typical-1") throws -> (XCUIApplication, String) {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundle = try build.bundleIdentifier
        guard build.hasHooks, bundle.hasSuffix(".dev") else {
            throw XCTSkip("The generated recipe requires an isolated development test container")
        }
        let app = XCUIApplication()
        // The window opens at its default size (640 by 560 under a 52-point toolbar), whatever
        // frame an earlier run left: NSArgumentDomain overrides the autosaved frame for this launch.
        let screen = try XCTUnwrap(NSScreen.main).frame
        let frame = "\(screen.maxX - 664) \(screen.minY + 120) 640 612 \(screen.minX) \(screen.minY) \(screen.width) \(screen.height)"
        app.launchArguments = MeguriLaunch(
            fixture: build.repositoryRoot.appending(path: fixture, directoryHint: .isDirectory),
            now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris", locale: "en_US", animations: false,
            windowSize: "1440x900", appearance: appearance, extra: ["-NSWindow Frame MeguriCardPreview", frame]).arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        XCTAssertTrue(element(app, "shell.root.sidebar.browse").waitForExistence(timeout: 30),
                      "Stage the generated \(fixture) fixture through tools/mg")
        return (app, bundle)
    }

    /// The rendered card's text, as WebKit's accessibility reports it, read
    /// from one snapshot: a page swapped mid-read never fails the query.
    private func cardText(_ card: XCUIElement) -> String {
        guard let snapshot = try? card.snapshot() else { return "" }
        var texts: [String] = []
        func collect(_ node: any XCUIElementSnapshot) {
            if node.elementType == .staticText, let text = node.value as? String { texts.append(text) }
            node.children.forEach(collect)
        }
        collect(snapshot)
        return texts.joined(separator: " | ")
    }

    /// The segmented control's segment named `name` is the selected one.
    private func selected(_ picker: XCUIElement, _ name: String) -> Bool {
        let segment = picker.descendants(matching: .any).matching(NSPredicate(format: "label == %@ OR title == %@", name, name)).firstMatch
        return segment.exists && (segment.isSelected || (segment.value as? Int) == 1)
    }

    private func capture(_ window: XCUIElement, _ name: String) {
        let attachment = XCTAttachment(screenshot: window.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func element(_ context: XCUIElement, _ id: String) -> XCUIElement {
        context.descendants(matching: .any).matching(identifier: id).firstMatch
    }

    private func waitUntil(timeout: TimeInterval = 10, _ condition: @escaping () -> Bool) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if condition() { return true }
            RunLoop.current.run(until: Date().addingTimeInterval(0.1))
        }
        return condition()
    }
    #endif
}
