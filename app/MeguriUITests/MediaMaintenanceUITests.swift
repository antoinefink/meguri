import XCTest
#if os(macOS)
import AppKit
#endif
#if os(iOS)
import UIKit
#endif

/// Synthetic service + production Settings form/model; no user collection is opened.
@MainActor final class MediaMaintenanceUITests: XCTestCase {
    func testReportTrashAndRestoreLight() throws { try journey(appearance: "light", largeText: false) }
    func testReportTrashAndRestoreDarkLargeText() throws { try journey(appearance: "dark", largeText: true) }

    func testCollectionOffersCheckMediaAndLatestReport() throws {
        let build = try BuildUnderTest.current()
        guard build.hasHooks else { throw XCTSkip("Requires synthetic media routes") }
        let app = XCUIApplication(bundleIdentifier: try build.bundleIdentifier)
        #if os(iOS)
        if UIDevice.current.userInterfaceIdiom == .phone { XCUIDevice.shared.orientation = .portrait }
        #endif
        app.launchArguments = MeguriLaunch(locale: "en_US", animations: false,
            route: "settings/media/collection").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        XCTAssertTrue(app.buttons["settings.media.check"].firstMatch.waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["settings.media.report"].firstMatch.waitForExistence(timeout: 10))
        capture(app, "media-settings-collection")
    }

    private func journey(appearance: String, largeText: Bool) throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        guard build.hasHooks else { throw XCTSkip("Requires synthetic media routes") }
        let app = XCUIApplication(bundleIdentifier: try build.bundleIdentifier)
        #if os(iOS)
        if UIDevice.current.userInterfaceIdiom == .phone { XCUIDevice.shared.orientation = .portrait }
        let macAppearance: String? = nil
        let extra = ["-UIPreferredContentSizeCategoryName", largeText ? "UICTContentSizeCategoryAccessibilityXXXL" : "UICTContentSizeCategoryL",
                 "-UIUserInterfaceStyle", appearance == "dark" ? "Dark" : "Light"]
        #else
        let macAppearance: String? = appearance
        let extra: [String] = []
        #endif
        app.launchArguments = MeguriLaunch(locale: "en_US", animations: false, appearance: macAppearance,
            route: "settings/media/report", extra: extra).arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        let report = app.staticTexts["settings.media.report"].firstMatch
        XCTAssertTrue(report.waitForExistence(timeout: 10))
        XCTAssertTrue(text(report).contains("Unused: 1"))
        XCTAssertTrue(text(report).contains("Missing: 1"))
        capture(app, "media-report-\(appearance)")

        // The user can inspect names and pending ownership without offering a move.
        toggleDisclosure(app, "settings.media.missing", expanded: true)
        XCTAssertTrue(app.staticTexts["missing-audio.m4a"].firstMatch.waitForExistence(timeout: 5))
        capture(app, "media-missing-\(appearance)")
        toggleDisclosure(app, "settings.media.missing", expanded: false)
        XCTAssertFalse(app.staticTexts["missing-audio.m4a"].firstMatch.exists)
        toggleDisclosure(app, "settings.media.held", expanded: true)
        XCTAssertTrue(app.staticTexts["synthetic-pending-001.m4a"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Pending sync or download"].firstMatch.exists)
        capture(app, "media-held-\(appearance)")
        toggleDisclosure(app, "settings.media.held", expanded: false)
        XCTAssertFalse(app.staticTexts["synthetic-pending-001.m4a"].firstMatch.exists)
        revealAndTap(app, app.buttons["settings.media.moveToTrash"].firstMatch)
        let move = app.buttons["settings.media.confirmMove"].firstMatch
        XCTAssertTrue(move.waitForExistence(timeout: 5))
        capture(app, "media-confirm-move-\(appearance)")
        let cancel = app.buttons["Cancel"].firstMatch
        #if os(iOS)
        if cancel.exists {
            press(cancel)
        } else {
            // Native popover confirmations can omit a Cancel button.
            let dismiss = app.otherElements["PopoverDismissRegion"].firstMatch
            XCTAssertTrue(dismiss.waitForExistence(timeout: 5) && dismiss.isHittable)
            press(dismiss)
        }
        #else
        XCTAssertTrue(cancel.waitForExistence(timeout: 5)); press(cancel)
        #endif
        XCTAssertTrue(move.waitForNonExistence(timeout: 5), "Cancel dismisses the confirmation")
        XCTAssertTrue(report.exists, "Cancel preserves the report and moves nothing")
        revealAndTap(app, app.buttons["settings.media.moveToTrash"].firstMatch)
        XCTAssertTrue(move.waitForExistence(timeout: 5)); press(move)
        XCTAssertTrue(app.staticTexts["settings.media.trashed"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertTrue(text(app.staticTexts["settings.media.trashed"].firstMatch).contains("1"))
        XCTAssertFalse(report.exists)
        capture(app, "media-trash-\(appearance)")

        toggleDisclosure(app, "settings.media.trash", expanded: true)
        let restore = app.buttons["settings.media.restore"].firstMatch
        #if os(iOS)
        // Opening the group must expose Restore; do not swipe the app looking for an absent control.
        let restoreExists = restore.waitForExistence(timeout: 5)
        if restoreExists { reveal(app, restore) }
        let restoreReady = restoreExists && restore.isEnabled && restore.isHittable
            && restore.frame.intersects(app.windows.firstMatch.frame)
        if !restoreReady {
            capture(app, "media-restore-unresolved-\(appearance)")
            let targets = app.descendants(matching: .any).matching(NSPredicate(
                format: "identifier IN %@", ["settings.media.trash", "settings.media.restore"]))
            let attachment = XCTAttachment(string: "Window: \(app.windows.firstMatch.frame)\n"
                + targets.allElementsBoundByIndex.map { $0.debugDescription }.joined(separator: "\n"))
            attachment.name = "media-restore-unresolved-ax-\(appearance)"
            attachment.lifetime = .keepAlways; add(attachment)
        }
        XCTAssertTrue(restoreExists)
        XCTAssertTrue(restoreReady, "Restore must be visible, enabled and hittable after opening Recoverable Trash")
        #else
        XCTAssertTrue(restore.waitForExistence(timeout: 5))
        #endif
        let checkTrash = app.buttons["settings.media.trashStatus"].firstMatch
        XCTAssertTrue(checkTrash.waitForExistence(timeout: 5))
        let trashActions = app.buttons.matching(NSPredicate(format: "identifier IN %@",
            ["settings.media.trashStatus", "settings.media.restore"]))
        XCTAssertEqual(trashActions.count, 2, "Check Trash and Restore must be distinct native button nodes")
        XCTAssertTrue(checkTrash.isEnabled && restore.isEnabled,
                      "Check Trash and Restore must be separate enabled buttons when Recoverable Trash is open")
        #if os(iOS)
        capture(app, "media-restore-available-\(appearance)")
        press(restore)
        #else
        revealAndTap(app, restore, captureName: "media-restore-available-\(appearance)")
        #endif
        let confirmation = app.buttons["settings.media.confirmRestore"].firstMatch
        XCTAssertTrue(confirmation.waitForExistence(timeout: 5))
        capture(app, "media-confirm-restore-\(appearance)")
        press(confirmation)
        XCTAssertTrue(app.staticTexts["settings.media.restored"].firstMatch.waitForExistence(timeout: 5))
        capture(app, "media-restored-\(appearance)")
        XCTAssertFalse(restore.isEnabled)
        revealAndTap(app, app.buttons["settings.media.check"].firstMatch)
        XCTAssertTrue(report.waitForExistence(timeout: 5))
        XCTAssertTrue(text(report).contains("Unused: 1"), "Restored bytes return to detection")
    }
    private func text(_ element: XCUIElement) -> String {
        (element.value as? String).flatMap { $0.isEmpty ? nil : $0 } ?? element.label
    }
    private func disclosure(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        // The Trash identifier belongs to its label; select the native control by the fixture's exact English label.
        if id == "settings.media.trash" {
            let header = NSPredicate(format: "label == %@", "Recoverable Trash")
            #if os(macOS)
            return app.disclosureTriangles.matching(header).firstMatch
            #else
            return app.buttons.matching(header).firstMatch
            #endif
        }
        #if os(macOS)
        return app.disclosureTriangles[id].firstMatch
        #else
        return app.buttons[id].firstMatch
        #endif
    }
    private func press(_ element: XCUIElement) {
        #if os(macOS)
        if element.elementType == .disclosureTriangle {
            // AX includes child height when expanded; the chevron stays 26 pt right and 8 pt below the unchanged top-left.
            element.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0))
                .withOffset(CGVector(dx: 26, dy: 8)).click()
        } else {
            element.click()
        }
        #else
        element.tap()
        #endif
    }
    private func toggleDisclosure(_ app: XCUIApplication, _ id: String, expanded: Bool) {
        let element = disclosure(app, id)
        revealAndTap(app, element)
        #if os(macOS)
        let state = NSPredicate(format: "value == %@ OR value == %@",
                                NSNumber(value: expanded), expanded ? "1" : "0")
        XCTAssertEqual(XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: state, object: element)], timeout: 5),
                       .completed, "\(id) must be \(expanded ? "expanded" : "collapsed")")
        #endif
    }
    private func revealAndTap(_ app: XCUIApplication, _ element: XCUIElement, captureName: String? = nil) {
        reveal(app, element)
        XCTAssertTrue(element.waitForExistence(timeout: 5))
        XCTAssertTrue(element.isEnabled && element.isHittable)
        if let captureName { capture(app, captureName) }
        press(element)
    }
    private func reveal(_ app: XCUIApplication, _ element: XCUIElement) {
        for _ in 0..<12 where !element.isHittable {
            #if os(macOS)
            let scroll = app.scrollViews.firstMatch
            let upward = element.exists && !element.frame.isEmpty && element.frame.midY < scroll.frame.midY
            scroll.scroll(byDeltaX: 0, deltaY: (upward ? 1 : -1) * scroll.frame.height / 2)
            #else
            if element.exists, !element.frame.isEmpty, element.frame.midY < app.windows.firstMatch.frame.midY { app.swipeDown() }
            else { app.swipeUp() }
            #endif
        }
    }
    private func capture(_ app: XCUIApplication, _ name: String) {
        #if os(macOS)
        // Initialize the runner's AppKit application before native window capture.
        _ = NSApplication.shared
        #endif
        let attachment = XCTAttachment(screenshot: app.windows.firstMatch.screenshot())
        attachment.name = name; attachment.lifetime = .keepAlways; add(attachment)
    }
}
