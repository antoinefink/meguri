import Foundation
import XCTest
#if os(iOS)
import UIKit

/// N20.8 on touch: Undo and one More menu (Edit Note | Bury Card, Suspend
/// Card | Delete Note), Bury Card and Delete Note moving on to the next card,
/// and Undo named after them.
@MainActor
final class ReviewActionsTouchUITests: XCTestCase {
    /// N32: use the same centred controls across the opened display and at
    /// accessibility sizes. The pool's Duo may ignore requested rotation.
    func testWideAnswerControlsStayCenteredWithEqualRatingSpacing() throws {
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        for large in [false, true] {
            let app = try launch(extra: large
                ? ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"] : [])
            defer { app.terminate() }
            let row = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label == %@",
                "home.deck.row.", "Local Review")).firstMatch
            XCTAssertTrue(row.waitForExistence(timeout: 20))
            row.tap()
            let study = element(app, "home.deck.study")
            XCTAssertTrue(study.waitForExistence(timeout: 10))
            study.tap()
            let reveal = element(app, "review.session.reveal")
            XCTAssertTrue(reveal.waitForExistence(timeout: 20))
            let revealFrame = reveal.frame
            let window = app.windows.firstMatch
            XCTAssertTrue(reveal.isHittable)
            XCTAssertEqual(revealFrame.midX, window.frame.midX, accuracy: 2)
            let question = capture(app, large ? "review-wide-question-largest-text" : "review-wide-question")
            let questionWindowFrame = window.frame
            // At AX5 the AX frame covers the reserved stack. Sample the painted
            // control near its bottom, using the same row for the pixel check.
            let revealCenterY = large ? min(revealFrame.maxY, questionWindowFrame.maxY) - 44 : revealFrame.midY
            if large {
                let sample = CGPoint(x: revealFrame.midX, y: revealCenterY)
                XCTAssertTrue(questionWindowFrame.contains(sample) && revealFrame.contains(sample))
                window.coordinate(withNormalizedOffset: CGVector(
                    dx: (sample.x - questionWindowFrame.minX) / questionWindowFrame.width,
                    dy: (sample.y - questionWindowFrame.minY) / questionWindowFrame.height)).tap()
            } else {
                reveal.tap()
            }
            let ratings = ["again", "hard", "good", "easy"].map { element(app, "review.session.rate." + $0) }
            for rating in ratings {
                XCTAssertTrue(rating.waitForExistence(timeout: 10))
                XCTAssertTrue(rating.isHittable)
                XCTAssertGreaterThanOrEqual(rating.frame.height, 44)
            }
            capture(app, large ? "review-wide-answer-largest-text" : "review-wide-answer")
            // iOS can expose the whole reserved row as this button's AX width.
            // Measure the painted edges at the actual hit sample.
            let revealPaint = try paintedButtonMetrics(question, windowFrame: questionWindowFrame,
                                                       centerY: revealCenterY, measureBottom: large)
            let revealWidth = revealPaint.width
            let frames = ratings.map(\.frame)
            if large {
                for frame in frames {
                    XCTAssertEqual(frame.midX, revealFrame.midX, accuracy: 2)
                    XCTAssertEqual(frame.width, revealWidth, accuracy: 2)
                }
                let gaps = zip(frames, frames.dropFirst()).map { $1.minY - $0.maxY }
                for gap in gaps {
                    XCTAssertGreaterThanOrEqual(gap, 0)
                    XCTAssertEqual(gap, gaps[0], accuracy: 2)
                }
            } else {
                for frame in frames {
                    XCTAssertEqual(frame.width, frames[0].width, accuracy: 2)
                    XCTAssertEqual(frame.midY, frames[0].midY, accuracy: 2)
                }
                let gaps = zip(frames, frames.dropFirst()).map { $1.minX - $0.maxX }
                for gap in gaps {
                    XCTAssertGreaterThanOrEqual(gap, 0)
                    XCTAssertEqual(gap, gaps[0], accuracy: 2, "No extra gap between Hard and Good")
                }
                XCTAssertEqual((frames[0].minX + frames[3].maxX) / 2, revealFrame.midX, accuracy: 2)
                XCTAssertEqual(revealWidth, frames[0].width * 2 + gaps[0], accuracy: 2,
                               "Show Answer keeps the normal two-rating width")
            }
            var revealBottom = revealFrame.maxY
            if large {
                revealBottom = try XCTUnwrap(revealPaint.bottom)
            }
            XCTAssertEqual(revealBottom, frames.last!.maxY, accuracy: 2, "Reveal stays at the bottom of the reserved row")
        }
    }

    /// The recipe leaves a plain card background beside the button at the hit
    /// sample's row, where rounded corners do not shorten the painted width.
    /// Use the app window's pixels and point extent, never an AX element crop.
    private func paintedButtonMetrics(_ screenshot: XCUIScreenshot, windowFrame: CGRect, centerY: CGFloat,
                                      measureBottom: Bool) throws -> (width: CGFloat, bottom: CGFloat?) {
        // UIImage drawing applies the window capture's orientation; its raw
        // cgImage can still have portrait dimensions for a landscape window.
        let source = screenshot.image
        let format = UIGraphicsImageRendererFormat()
        format.scale = source.scale
        let oriented = UIGraphicsImageRenderer(size: source.size, format: format).image { _ in
            source.draw(in: CGRect(origin: .zero, size: source.size))
        }
        let image = try XCTUnwrap(oriented.cgImage)
        XCTAssertGreaterThan(windowFrame.width, 0)
        XCTAssertGreaterThan(windowFrame.height, 0)
        XCTAssertEqual(CGFloat(image.width) / CGFloat(image.height), windowFrame.width / windowFrame.height,
                       accuracy: 0.01, "Oriented capture pixels must match the logical window aspect ratio")
        let y = Int((centerY - windowFrame.minY) * CGFloat(image.height) / windowFrame.height)
        XCTAssertTrue((0..<image.height).contains(y))
        let row = try XCTUnwrap(image.cropping(to: CGRect(x: 0, y: y, width: image.width, height: 1)))
        var pixels = [UInt8](repeating: 0, count: row.width * 4)
        let drawn = pixels.withUnsafeMutableBytes { buffer -> Bool in
            guard let context = CGContext(data: buffer.baseAddress, width: row.width, height: 1,
                bitsPerComponent: 8, bytesPerRow: row.width * 4, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            context.draw(row, in: CGRect(x: 0, y: 0, width: row.width, height: 1))
            return true
        }
        XCTAssertTrue(drawn)
        // A small contrast threshold includes the native grey fill while leaving
        // out faint shadow/antialiasing pixels; no fixed light/dark colour needed.
        func differsFromBackground(_ x: Int) -> Bool {
            (0..<3).contains { abs(Int(pixels[x * 4 + $0]) - Int(pixels[$0])) > 8 }
        }
        let left = try XCTUnwrap((0..<row.width).first(where: differsFromBackground))
        let right = try XCTUnwrap((0..<row.width).reversed().first(where: differsFromBackground))
        XCTAssertGreaterThan(left, 0, "The button must have background on both sides")
        XCTAssertLessThan(right, row.width - 1, "The button must have background on both sides")
        XCTAssertLessThan(left, row.width / 2, "Painted edges must bracket the horizontal hit centre")
        XCTAssertGreaterThan(right, row.width / 2, "Painted edges must bracket the horizontal hit centre")
        let width = CGFloat(right - left + 1) * windowFrame.width / CGFloat(image.width)
        guard measureBottom else { return (width, nil) }
        // Stay inside the fill, away from the centred label and rounded corners.
        // The plain fixture has the same background at both x positions per row.
        let x = left + (right - left) / 4
        let height = image.height - y
        var stripPixels = [UInt8](repeating: 0, count: height * 8)
        let stripDrawn = try stripPixels.withUnsafeMutableBytes { buffer -> Bool in
            guard let context = CGContext(data: buffer.baseAddress, width: 2, height: height,
                bitsPerComponent: 8, bytesPerRow: 8, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            for (column, sourceX) in [0, x].enumerated() {
                let strip = try XCTUnwrap(image.cropping(to: CGRect(x: sourceX, y: y, width: 1, height: height)))
                context.draw(strip, in: CGRect(x: column, y: 0, width: 1, height: height))
            }
            return true
        }
        XCTAssertTrue(stripDrawn)
        func stripDiffersFromBackground(_ row: Int) -> Bool {
            (0..<3).contains { abs(Int(stripPixels[row * 8 + 4 + $0]) - Int(stripPixels[row * 8 + $0])) > 8 }
        }
        XCTAssertTrue(stripDiffersFromBackground(0), "The bottom scan must start inside the painted button")
        let firstBackground = try XCTUnwrap((0..<height).first { !stripDiffersFromBackground($0) })
        let bottom = windowFrame.minY + CGFloat(y + firstBackground) * windowFrame.height / CGFloat(image.height)
        return (width, bottom)
    }

    @discardableResult
    private func capture(_ app: XCUIApplication, _ name: String) -> XCUIScreenshot {
        let screenshot = app.windows.firstMatch.screenshot()
        let attachment = XCTAttachment(screenshot: screenshot)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
        return screenshot
    }

    func testMoreMenuBuriesTheCardAndUndoNamesTheStep() throws {
        let app = try launch()
        let row = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label == %@",
            "home.deck.row.", "Local Review")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 20))
        row.tap()
        let study = element(app, "home.deck.study")
        XCTAssertTrue(study.waitForExistence(timeout: 10))
        study.tap()
        let more = element(app, "review.session.more")
        XCTAssertTrue(more.waitForExistence(timeout: 20))
        XCTAssertEqual(more.label, "More")
        XCTAssertFalse(element(app, "review.session.editNote").exists, "No separate Edit Note button")
        let reveal = element(app, "review.session.reveal")
        XCTAssertTrue(reveal.waitForExistence(timeout: 20))
        more.tap()
        // The menu's items, in their groups (the system shows them as buttons).
        for title in ["Edit Note", "Bury Card", "Suspend Card", "Delete Note"] {
            XCTAssertTrue(app.buttons[title].waitForExistence(timeout: 10), title)
        }
        app.buttons["Bury Card"].tap()
        // The next card shows on its question side; Undo names the bury.
        let undo = element(app, "review.session.back")
        XCTAssertTrue(undo.waitForExistence(timeout: 10))
        XCTAssertTrue(waitForLabel(undo, "Undo Bury Card"), undo.label)
        XCTAssertTrue(reveal.waitForExistence(timeout: 10))
        undo.tap()
        XCTAssertTrue(reveal.waitForExistence(timeout: 10), "The buried card comes back on its question side")
        XCTAssertFalse(waitForLabel(undo, "Undo Bury Card", timeout: 2), "The bury is undone")
    }

    /// A6: a note with one card is deleted at once, and Undo brings it back.
    func testDeleteNoteWithOneCardAsksNothingAndUndoes() throws {
        let app = try launch()
        study(app, "Local Review")
        let more = element(app, "review.session.more"), reveal = element(app, "review.session.reveal")
        XCTAssertTrue(reveal.waitForExistence(timeout: 20))
        more.tap()
        let delete = app.buttons["Delete Note"]
        XCTAssertTrue(delete.waitForExistence(timeout: 10))
        captureScreen("review-delete-menu")
        delete.tap()
        let undo = element(app, "review.session.back")
        XCTAssertTrue(waitForLabel(undo, "Undo Delete Note"), undo.label)
        XCTAssertFalse(app.buttons["Cancel"].exists, "One card: no question")
        XCTAssertTrue(reveal.waitForExistence(timeout: 10), "The next card, on its question side")
        undo.tap()
        XCTAssertTrue(reveal.waitForExistence(timeout: 10))
        XCTAssertFalse(waitForLabel(undo, "Undo Delete Note", timeout: 2), "The deletion is undone")
    }

    /// A6: a note with two cards asks first; dismissing the question deletes
    /// nothing, Delete Note deletes.
    func testDeleteNoteWithSeveralCardsAsksFirst() throws {
        let app = try launch(fixture: "build/fixtures/recipes/typical-1")
        study(app, "語彙")
        let more = element(app, "review.session.more"), reveal = element(app, "review.session.reveal")
        XCTAssertTrue(reveal.waitForExistence(timeout: 20))
        let undo = element(app, "review.session.back")
        let message = app.staticTexts["Its 2 cards will also be deleted."]
        more.tap()
        app.buttons["Delete Note"].tap()
        XCTAssertTrue(message.waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Delete “")).firstMatch.exists)
        captureScreen("review-delete-question")
        app.windows.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.6)).tap()
        XCTAssertTrue(message.waitForNonExistence(timeout: 10))
        captureScreen("review-delete-dismissed")
        XCTAssertFalse(element(app, "review.session.rate.good").exists, "The dismissing tap is not a tap on the card")
        XCTAssertTrue(reveal.waitForExistence(timeout: 10), "Dismissing keeps the card on its question side")
        XCTAssertNotEqual(undo.label, "Undo Delete Note")
        more.tap()
        app.buttons["Delete Note"].tap()
        XCTAssertTrue(message.waitForExistence(timeout: 10))
        app.buttons["Delete Note"].tap()
        XCTAssertTrue(waitForLabel(undo, "Undo Delete Note"), undo.label)
        XCTAssertTrue(reveal.waitForExistence(timeout: 10))
    }

    private func study(_ app: XCUIApplication, _ deck: String) {
        let row = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label ENDSWITH %@", "home.deck.row.", deck)).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 20))
        row.tap()
        let study = element(app, "home.deck.study")
        XCTAssertTrue(study.waitForExistence(timeout: 10))
        study.tap()
    }

    /// Menus and dialogs draw outside the app's window.
    private func captureScreen(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func waitForLabel(_ element: XCUIElement, _ label: String, timeout: TimeInterval = 10) -> Bool {
        let expectation = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == %@", label), object: element)
        return XCTWaiter().wait(for: [expectation], timeout: timeout) == .completed
    }

    private func launch(fixture: String = "build/fixtures/recipes/local-review-1", extra: [String] = []) throws -> XCUIApplication {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        guard build.hasHooks, try build.bundleIdentifier.hasSuffix(".dev") else {
            throw XCTSkip("The generated recipe requires an isolated development test container")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(fixture: build.repositoryRoot.appending(path: fixture),
            now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris", locale: "en_US", animations: false,
            extra: ["-MeguriSizeClass", "compact"] + extra).arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        return app
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }
}
#endif
