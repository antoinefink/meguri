#if os(iOS) && targetEnvironment(simulator)
import XCTest

@MainActor
final class TouchMaskEditorTests: XCTestCase {
    func testExistingMaskFitsAndDragsInImageCoordinates() throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        guard build.hasHooks else { throw XCTSkip("The sample/mask-editor route requires test hooks") }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(locale: "en_US", animations: false, route: "sample/mask-editor").arguments
        app.launch()
        defer { app.terminate() }

        let elements = app.descendants(matching: .any)
        let viewport = elements.matching(identifier: "io.canvas").firstMatch
        let image = elements.matching(identifier: "io.editor.canvas").firstMatch
        let mask = elements.matching(identifier: "io.mask.1").firstMatch
        XCTAssertTrue(viewport.waitForExistence(timeout: 10), "The editor responds on open")
        XCTAssertTrue(image.waitForExistence(timeout: 5))
        XCTAssertTrue(mask.waitForExistence(timeout: 5))
        XCTAssertTrue(mask.isHittable)

        let available = viewport.frame.intersection(app.frame)
        let frame = image.frame
        XCTAssertGreaterThan(frame.width, 200)
        XCTAssertGreaterThan(frame.height, 200)
        XCTAssertTrue(available.insetBy(dx: -1, dy: -1).contains(frame), "The image fits the visible canvas")
        XCTAssertEqual(frame.width / frame.height, 1.5, accuracy: 0.01)
        XCTAssertEqual(frame.width, min(available.width, available.height * 1.5), accuracy: 2)
        XCTAssertEqual((mask.frame.midX - frame.minX) / frame.width, 0.30, accuracy: 0.03)
        XCTAssertEqual((mask.frame.midY - frame.minY) / frame.height, 0.50, accuracy: 0.03)

        let start = mask.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(
            CGVector(dx: frame.width * 0.30, dy: frame.height * 0.12)))
        let moved = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            let bounds = mask.frame
            return abs((bounds.midX - frame.minX) / frame.width - 0.60) <= 0.03
                && abs((bounds.midY - frame.minY) / frame.height - 0.62) <= 0.03
        }, object: nil)
        XCTAssertEqual(XCTWaiter().wait(for: [moved], timeout: 5), .completed,
                       "The dragged mask reaches normalized center (0.60, 0.62)")
    }
}
#endif
