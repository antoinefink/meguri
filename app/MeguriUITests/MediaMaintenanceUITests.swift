import XCTest
#if os(macOS)
import AppKit
#endif
#if os(iOS)
import UIKit
#endif

/// Synthetic service + production Settings form/model; no user collection is opened.
@MainActor final class MediaMaintenanceUITests: XCTestCase {
    /// The app under test, brought to the front before every Mac input (app/AGENTS.md).
    private var target: (app: XCUIApplication, bundleIdentifier: String)?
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
        target = (app, try build.bundleIdentifier)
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
        target = (app, try build.bundleIdentifier)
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
        XCTAssertTrue(locate(app, report), "Cancel preserves the report and moves nothing")
        revealAndTap(app, app.buttons["settings.media.unused"].firstMatch)
        XCTAssertTrue(move.waitForExistence(timeout: 5)); press(move)
        let trashed = app.staticTexts["settings.media.trashed"].firstMatch
        XCTAssertTrue(trashed.waitForExistence(timeout: 5) || locate(app, trashed))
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
        // Check the trash row while it is on screen; at the largest text the status row is out of view above it.
        let emptied = NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", "None", "None")
        XCTAssertEqual(XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: emptied, object: trash)], timeout: 5),
                       .completed, "Trash value after restore: \(text(trash))")
        XCTAssertFalse(restore.isEnabled)
        let restored = app.staticTexts["settings.media.restored"].firstMatch
        XCTAssertTrue(locate(app, restored))
        capture(app, "media-restored-\(appearance)")
        revealAndTap(app, app.buttons["settings.media.check"].firstMatch)
        XCTAssertTrue(locate(app, report))
        XCTAssertTrue(text(report).contains("1 unused file"), "Restored bytes return to detection")
    }
    private func text(_ element: XCUIElement) -> String {
        (element.value as? String).flatMap { $0.isEmpty ? nil : $0 } ?? element.label
    }
    private func press(_ element: XCUIElement) {
        #if os(macOS)
        if let target { XCTAssertNoThrow(try target.app.bringToFront(bundleIdentifier: target.bundleIdentifier)) }
        element.click()
        #else
        element.tap()
        #endif
    }
    private func revealAndTap(_ app: XCUIApplication, _ element: XCUIElement, captureName: String? = nil) {
        reveal(app, element)
        XCTAssertTrue(element.waitForExistence(timeout: 5))
        XCTAssertTrue(element.isEnabled && element.isHittable)
        if let captureName { capture(app, captureName) }
        press(element)
    }
    /// Scrolls until the element is hittable. A lazy list leaves rows out of view out of the
    /// accessibility tree, so an absent row is searched for above first, then below.
    private func reveal(_ app: XCUIApplication, _ element: XCUIElement) {
        for attempt in 0..<14 where !(element.exists && element.isHittable) {
            let frame = element.exists ? element.frame : .null
            let upward: Bool
            if !frame.isNull, !frame.isEmpty, frame.midY.isFinite {
                #if os(macOS)
                upward = frame.midY < app.scrollViews.firstMatch.frame.midY
                #else
                upward = frame.midY < app.windows.firstMatch.frame.midY
                #endif
            } else {
                upward = attempt < 6
            }
            #if os(macOS)
            let scroll = app.scrollViews.firstMatch
            scroll.scroll(byDeltaX: 0, deltaY: (upward ? 1 : -1) * scroll.frame.height / 2)
            #else
            if upward { app.swipeDown() } else { app.swipeUp() }
            #endif
        }
    }
    private func locate(_ app: XCUIApplication, _ element: XCUIElement) -> Bool {
        if element.waitForExistence(timeout: 3), element.isHittable { return true }
        reveal(app, element)
        return element.exists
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
