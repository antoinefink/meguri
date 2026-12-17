import Foundation
import XCTest
#if os(macOS)
import AppKit
#endif

/// The Deck Preview window on the Mac (`package/deck-preview`, N33): a deck
/// package delivered by an open-documents Apple event (`-MeguriOpenFile`)
/// keeps the main workspace open beside a preview window on the real core:
/// the overview first, then the cards
/// in a table with the selected card rendered; a search narrows the rows;
/// Import opens the deck package sheet on that window, and once imported the
/// window closes. Each step attaches the window as a capture. Run in the VM
/// through `tools/mg ui-test --platform mac --suite MacDeckPreviewTests`.
@MainActor
final class MacDeckPreviewTests: XCTestCase {
    #if os(macOS)
    func testDeckPreviewLight() throws { try preview(appearance: "light") }
    func testDeckPreviewDark() throws { try preview(appearance: "dark") }

    private func launch(appearance: String, openFile: URL?) throws -> (XCUIApplication, String, BuildUnderTest) {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundle = try build.bundleIdentifier
        guard build.hasHooks, bundle.hasSuffix(".dev") else { throw XCTSkip("Requires development source setup") }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(
            fixture: build.repositoryRoot.appending(path: "app/Fixtures/CollectionEntry/EmptyCollection"),
            openFile: openFile, now: "2030-01-15T10:00:00Z", timeZone: "UTC", locale: "en_US", animations: false,
            windowSize: "1440x900", appearance: appearance).arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        // A deck package needs a collection (K6): start an empty one.
        let startEmpty = app.buttons.matching(identifier: "home.collection.startEmpty").firstMatch
        XCTAssertTrue(waitUntil(timeout: 30) { startEmpty.exists && startEmpty.isHittable }, app.debugDescription)
        try app.bringToFront(bundleIdentifier: bundle)
        startEmpty.click()
        XCTAssertTrue(waitUntil(timeout: 30) { !startEmpty.exists })
        return (app, bundle, build)
    }

    private func preview(appearance: String) throws {
        let build = try BuildUnderTest.current()
        let package = build.repositoryRoot.appending(path: "app/Fixtures/DeckImport/shared-deck.apkg")
        XCTAssertTrue(FileManager.default.fileExists(atPath: package.path), "the public fixture is in the VM")
        let (app, _, _) = try launch(appearance: appearance, openFile: package)
        let window = app.windows.matching(identifier: "deckPreview.window").firstMatch
        XCTAssertTrue(window.waitForExistence(timeout: 30), app.debugDescription)
        XCTAssertFalse(element(app, "settings.deckImport.content").exists, "an opened file shows its preview first")

        // The overview comes first, with the file's facts.
        let overview = element(window, "deckPreview.overview")
        XCTAssertTrue(overview.waitForExistence(timeout: 30), window.debugDescription)
        XCTAssertEqual(app.windows.matching(identifier: "main").count, 1, "exactly one main workspace remains open")
        XCTAssertEqual(app.windows.matching(identifier: "deckPreview.window").count, 1, "exactly one preview opens")
        XCTAssertTrue(element(window, "deckPreview.fact.inCollection").exists)
        XCTAssertTrue(window.title.contains("shared-deck"), "title: \(window.title)")
        XCTAssertTrue(element(window, "deckPreview.import").exists, "Overview keeps Import")
        XCTAssertFalse(element(window, "deckPreview.togglePane").exists)
        capture(window, "deck-preview-overview-\(appearance)")

        // All Cards: the table and the selected card.
        element(window, "deckPreview.sidebar.all").click()
        let table = window.tables.matching(identifier: "deckPreview.table").firstMatch
        XCTAssertTrue(table.waitForExistence(timeout: 10), window.debugDescription)
        XCTAssertTrue(waitUntil { table.tableRows.count > 1 }, "rows: \(table.tableRows.count)")
        let rows = table.tableRows.count
        let card = window.webViews.firstMatch
        XCTAssertTrue(card.waitForExistence(timeout: 15), "the selected card renders")
        XCTAssertTrue(element(window, "deckPreview.fields").waitForExistence(timeout: 10))
        capture(window, "deck-preview-cards-\(appearance)")
        assertToolbarLayout(window)

        // Back shows the answer side; a second row shows its own card.
        let side = element(window, "deckPreview.side")
        side.radioButtons["Back"].click()
        XCTAssertTrue(waitUntil { self.selected(side, "Back") })
        table.tableRows.element(boundBy: 1).click()
        XCTAssertTrue(waitUntil { self.selected(side, "Front") }, "another card starts on Front")
        capture(window, "deck-preview-second-\(appearance)")

        // Hiding the pane suspends the card; showing it again draws the same card.
        let toggle = element(window, "deckPreview.togglePane")
        toggle.click()
        XCTAssertTrue(waitUntil { !self.element(window, "deckPreview.pane").exists }, "the pane hides")
        assertToolbarLayout(window)
        table.tableRows.element(boundBy: 2).click()
        toggle.click()
        XCTAssertTrue(waitUntil { self.element(window, "deckPreview.pane").exists }, "the pane shows again")
        // Row 3 is river's first card: its own text, not the earlier card's, shows.
        XCTAssertTrue(waitUntil(timeout: 15) {
            self.cardText(window.webViews.firstMatch).contains("river") && !window.staticTexts["Card Unavailable"].exists
        }, "the card selected while hidden renders: \(cardText(window.webViews.firstMatch))")
        XCTAssertTrue(element(window, "deckPreview.fields").waitForExistence(timeout: 10))
        capture(window, "deck-preview-pane-again-\(appearance)")

        // A search narrows the rows; clearing it brings them back.
        let search = window.searchFields.matching(identifier: "deckPreview.toolbar.search").firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 5))
        search.click()
        search.typeText("zzz-no-such-word")
        XCTAssertTrue(waitUntil { !table.exists || table.tableRows.count == 0 }, "the search matches nothing")
        capture(window, "deck-preview-no-results-\(appearance)")
        search.typeKey("a", modifierFlags: .command)
        search.typeKey(.delete, modifierFlags: [])
        XCTAssertTrue(waitUntil { table.exists && table.tableRows.count == rows }, "every row is back")

        // Import: the deck package sheet on this window, then Done closes the preview.
        let importButton = element(window, "deckPreview.import")
        XCTAssertTrue(importButton.isEnabled)
        importButton.click()
        let sheetImport = element(app, "settings.deckImport.import")
        XCTAssertTrue(sheetImport.waitForExistence(timeout: 20), app.debugDescription)
        capture(window, "deck-preview-import-sheet-\(appearance)")
        sheetImport.click()
        let done = element(app, "settings.deckImport.done")
        XCTAssertTrue(done.waitForExistence(timeout: 30), app.debugDescription)
        done.click()
        let closed = waitUntil(timeout: 15) { !window.exists }
        if !closed {
            let screen = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            screen.name = "deck-preview-not-closed-screen-\(appearance)"
            screen.lifetime = .keepAlways
            add(screen)
            let tree = XCTAttachment(string: app.debugDescription)
            tree.name = "deck-preview-not-closed-tree-\(appearance)"
            tree.lifetime = .keepAlways
            add(tree)
        }
        XCTAssertTrue(closed, "the preview closes once imported")
        let main = app.windows.matching(identifier: "main").firstMatch
        XCTAssertTrue(main.waitForExistence(timeout: 10))
        capture(main, "deck-preview-imported-\(appearance)")
    }

    /// N33: Import, inspector and native Search form one trailing group.
    /// Read each frame once, with the pane open and then hidden.
    private func assertToolbarLayout(_ window: XCUIElement, file: StaticString = #filePath, line: UInt = #line) {
        let controls = [element(window, "deckPreview.mode"), element(window, "deckPreview.import"),
                        element(window, "deckPreview.togglePane"),
                        window.toolbars.searchFields.matching(identifier: "deckPreview.toolbar.search").firstMatch]
        let frames = controls.map(\.frame)
        XCTAssertTrue(frames.allSatisfy { !$0.isEmpty }, "toolbar controls have frames: \(frames)", file: file, line: line)
        for (left, right) in zip(frames, frames.dropFirst()) {
            XCTAssertLessThanOrEqual(left.maxX, right.minX + 1,
                                     "mode, Import, inspector, Search: \(frames)", file: file, line: line)
        }
        let nativeGap = frames.dropFirst().map(\.height).max() ?? 0
        for (left, right) in zip(frames.dropFirst(), frames.dropFirst(2)) {
            XCTAssertLessThanOrEqual(right.minX - left.maxX, nativeGap,
                                     "actions stay beside Search: \(frames)", file: file, line: line)
        }
        XCTAssertLessThanOrEqual(window.frame.maxX - frames[3].maxX, nativeGap * 2,
                                 "Search stays at the trailing window edge: \(frames)", file: file, line: line)
    }

    /// The rendered card's text, read from one snapshot.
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
