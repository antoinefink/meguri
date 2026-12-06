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
        XCTAssertTrue(text(report).contains("1 unused file"))
        XCTAssertTrue(text(report).contains("1 missing file"))
        capture(app, "media-report-\(appearance)")

        // Missing files open in a sheet that only reads.
        revealAndTap(app, app.buttons["settings.media.missing"].firstMatch)
        XCTAssertTrue(app.staticTexts["missing-audio.m4a"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["settings.media.confirmMove"].firstMatch.exists, "Missing files offer no move")
        capture(app, "media-missing-\(appearance)")
        let done = app.buttons["settings.media.sheetDone"].firstMatch
        XCTAssertTrue(done.waitForExistence(timeout: 5)); press(done)
        XCTAssertTrue(app.staticTexts["missing-audio.m4a"].firstMatch.waitForNonExistence(timeout: 5))

        // The Unused Files sheet lists the files, the kept files with their reasons, and is the confirmation.
        revealAndTap(app, app.buttons["settings.media.unused"].firstMatch)
        XCTAssertTrue(app.staticTexts["unused-landscape.jpg"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["synthetic-pending-001.m4a"].firstMatch.exists)
        XCTAssertTrue(app.staticTexts["Waiting for sync or download"].firstMatch.exists)
        let move = app.buttons["settings.media.confirmMove"].firstMatch
        XCTAssertTrue(move.waitForExistence(timeout: 5) && move.isEnabled)
        capture(app, "media-confirm-move-\(appearance)")
        let cancel = app.buttons["settings.media.sheetCancel"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 5)); press(cancel)
        XCTAssertTrue(move.waitForNonExistence(timeout: 5), "Cancel closes the sheet")
        XCTAssertTrue(report.exists, "Cancel preserves the report and moves nothing")
        revealAndTap(app, app.buttons["settings.media.unused"].firstMatch)
        XCTAssertTrue(move.waitForExistence(timeout: 5)); press(move)
        let trashed = app.staticTexts["settings.media.trashed"].firstMatch
        XCTAssertTrue(trashed.waitForExistence(timeout: 5))
        XCTAssertTrue(text(trashed).contains("1 file moved to Media Trash"))
        XCTAssertFalse(report.exists)
        capture(app, "media-trash-\(appearance)")

        // Media Trash shows its count without a separate status action.
        let trash = app.staticTexts["settings.media.trash"].firstMatch
        reveal(app, trash)
        XCTAssertTrue(trash.waitForExistence(timeout: 5))
        XCTAssertTrue(text(trash).contains("1 file"), "Trash value: \(text(trash))")
        XCTAssertFalse(app.buttons["settings.media.trashStatus"].firstMatch.exists, "No Check Trash button")
        let restore = app.buttons["settings.media.restore"].firstMatch
        revealAndTap(app, restore, captureName: "media-restore-available-\(appearance)")
        let confirmation = app.buttons["settings.media.confirmRestore"].firstMatch
        XCTAssertTrue(confirmation.waitForExistence(timeout: 5))
        capture(app, "media-confirm-restore-\(appearance)")
        press(confirmation)
        XCTAssertTrue(app.staticTexts["settings.media.restored"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertTrue(text(trash).contains("None"), "Trash value after restore: \(text(trash))")
        capture(app, "media-restored-\(appearance)")
        XCTAssertFalse(restore.isEnabled)
        revealAndTap(app, app.buttons["settings.media.check"].firstMatch)
        // At the largest text the status row sits above the button, outside the lazy list's visible rows.
        XCTAssertTrue(revealAbove(app, report))
        XCTAssertTrue(text(report).contains("1 unused file"), "Restored bytes return to detection")
    }
    private func text(_ element: XCUIElement) -> String {
        (element.value as? String).flatMap { $0.isEmpty ? nil : $0 } ?? element.label
    }
    private func press(_ element: XCUIElement) {
        #if os(macOS)
        element.click()
        #else
        element.tap()
        #endif
    }
    /// Waits for an element that may be scrolled out above the visible rows.
    private func revealAbove(_ app: XCUIApplication, _ element: XCUIElement) -> Bool {
        for _ in 0..<6 {
            if element.waitForExistence(timeout: 2) { return true }
            #if os(macOS)
            let scroll = app.scrollViews.firstMatch
            scroll.scroll(byDeltaX: 0, deltaY: scroll.frame.height / 2)
            #else
            app.swipeDown()
            #endif
        }
        return element.exists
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
