#if os(macOS)
import AppKit
import Foundation
import XCTest

/// N21.4 (2026-11-29), VM only: an image occlusion note in Browse's inspector
/// shows its image once. The Preview's pencil swaps the rendered card for the
/// mask canvas; the fields and tags stay editable below the split; the card
/// counter and the mask selection follow each other. Production UI and core:
/// the note is added through File › New Note in an empty collection.
@MainActor final class MacBrowseOcclusionTests: XCTestCase {
    private var app: XCUIApplication?
    private var bundle = ""

    func testPreviewEditingLight() throws { try journey(appearance: "light", full: true) }
    func testPreviewEditingDark() throws { try journey(appearance: "dark", full: false) }

    private func journey(appearance: String, full: Bool) throws {
        guard CardSwapTimingGate.hypervisorPresent() == true else {
            throw XCTSkip("Browse image occlusion journey runs only in the Mac test VM")
        }
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        bundle = try build.bundleIdentifier
        guard build.hasHooks, bundle.hasSuffix(".dev") else {
            throw XCTSkip("Requires disposable development collection hooks")
        }
        let app = XCUIApplication()
        self.app = app
        app.launchArguments = MeguriLaunch(
            fixture: build.repositoryRoot.appending(path: "app/Fixtures/CollectionEntry/EmptyCollection"),
            now: "2030-01-15T10:00:00Z", timeZone: "UTC", locale: "en_US",
            animations: false, windowSize: "1440x900", appearance: appearance).arguments
        app.launch()
        defer { app.terminate() }
        let pasteboard = NSPasteboard.general
        defer { pasteboard.clearContents() }
        try addOcclusionNote(app, pasteboard: pasteboard)

        // Browse: the note's first card.
        try prepareInput()
        element(app, "shell.root.sidebar.browse").click()
        let table = app.outlines.matching(identifier: "browse.results.table").firstMatch
        XCTAssertTrue(table.waitForExistence(timeout: 20), "Browse's table")
        XCTAssertTrue(wait { table.outlineRows.count == 2 }, "two masks make two cards")
        try select(table.outlineRows.element(boundBy: 0))
        let pencil = element(app, "browse.inspector.preview.editMasks")
        let fields = element(app, "editor.fields")
        XCTAssertTrue(pencil.waitForExistence(timeout: 20), "the Preview offers Edit Masks")
        XCTAssertTrue(fields.waitForExistence(timeout: 20))
        XCTAssertTrue(element(app, "browse.inspector.preview").waitForExistence(timeout: 20), "the rendered card shows")
        XCTAssertFalse(element(app, "io.maskEditor.toggle").exists, "no Mask Editor switch in Browse")
        XCTAssertFalse(element(app, "io.canvas").exists, "the canvas waits for the pencil")
        capture(app, "browse-occlusion-viewing-\(appearance)")
        XCTAssertTrue(element(app, "browse.inspector.tags").exists)
        XCTAssertTrue(shows(fields, headerText), "the Header field shows: \(values(fields))")

        // The pencil (⌥⇧⌘M): the canvas takes the card's place.
        try prepareInput()
        app.typeKey("m", modifierFlags: [.command, .option, .shift])
        let viewport = element(app, "io.canvas")
        XCTAssertTrue(viewport.waitForExistence(timeout: 20), "⌥⇧⌘M shows the mask canvas")
        XCTAssertTrue(wait { viewport.frame.height > 200 }, "the canvas is taller than the 160-point card: \(viewport.frame)")
        for id in ["io.tool.select", "io.tool.rectangle", "io.fill", "io.zoom", "io.commands"] {
            XCTAssertTrue(element(app, id).exists, "\(id) in the tool row")
        }
        XCTAssertFalse(element(app, "io.inspector.toggle").exists, "no inspector inside the inspector")
        XCTAssertFalse(element(app, "browse.inspector.preview.side").isEnabled, "Front | Back waits while masks are edited")
        XCTAssertTrue(fields.exists && element(app, "browse.inspector.tags").exists, "the fields stay below")
        XCTAssertTrue(element(app, "io.mask.1").waitForExistence(timeout: 20))
        XCTAssertTrue(element(app, "io.mask.2").exists)

        // The counter selects its card's mask.
        let next = element(app, "browse.inspector.preview.nextCard")
        try click(next)
        XCTAssertTrue(wait { self.element(app, "io.mask.2").isSelected }, "Card 2 selects mask 2")
        capture(app, "browse-occlusion-editing-\(appearance)")
        guard full else { return }

        // A mask selects its card.
        try click(element(app, "io.mask.1"))
        XCTAssertTrue(wait { (next.label + " " + (next.value as? String ?? "")).contains("1 of 2") },
                      "mask 1 shows card 1: \(next.label)")

        // Folding leaves mask editing; the pencil unfolds; ⌥⇧⌘M turns it off.
        let disclosure = element(app, "browse.inspector.preview.header")
        try click(disclosure)
        XCTAssertTrue(wait { !viewport.exists }, "folding leaves mask editing")
        XCTAssertTrue(element(app, "browse.inspector.preview.side").isEnabled)
        XCTAssertEqual(disclosure.value as? String, "collapsed")
        try prepareInput()
        app.typeKey("m", modifierFlags: [.command, .option, .shift])
        XCTAssertTrue(viewport.waitForExistence(timeout: 20), "the pencil unfolds the Preview")
        XCTAssertEqual(disclosure.value as? String, "expanded")
        try prepareInput()
        app.typeKey("m", modifierFlags: [.command, .option, .shift])
        XCTAssertTrue(wait { !viewport.exists }, "⌥⇧⌘M turns the pencil off")
        try prepareInput()
        app.typeKey("m", modifierFlags: [.command, .option, .shift])
        XCTAssertTrue(viewport.waitForExistence(timeout: 20))
        XCTAssertTrue(element(app, "io.mask.1").waitForExistence(timeout: 20))

        // Keys typed in a field act on the field, never on the masks.
        let before = maskFrames(app)
        let header = field(fields, "Header")
        try click(header)
        try prepareInput()
        app.typeKey(.rightArrow, modifierFlags: .command)
        try prepareInput()
        app.typeText("Z")
        XCTAssertTrue(shows(fields, headerText + "Z"), "typed into Header: \(values(fields))")
        try prepareInput()
        app.typeKey(.delete, modifierFlags: [])
        XCTAssertTrue(shows(fields, headerText), "Backspace edits Header: \(values(fields))")
        XCTAssertTrue(wait { self.maskFrames(app) == before }, "Backspace in Header leaves the selected mask")
        try prepareInput()
        app.typeText("Z")
        try prepareInput()
        app.typeKey("z", modifierFlags: .command)
        XCTAssertTrue(shows(fields, headerText), "⌘Z undoes the typing in Header: \(values(fields))")
        XCTAssertTrue(wait { self.maskFrames(app) == before }, "⌘Z in Header leaves the masks")
        XCTAssertTrue(element(app, "io.mask.1").exists && element(app, "io.mask.2").exists)
        try prepareInput()
        app.typeKey(.rightArrow, modifierFlags: .command)
        try prepareInput()
        app.typeText(" edited")
        try prepareInput()
        app.typeKey(.tab, modifierFlags: [])

        // A tag added while the masks show.
        let tags = element(app, "browse.inspector.tags")
        try click(tags)
        try prepareInput()
        app.typeText("browse-masks ")
        try prepareInput()
        app.typeKey(.tab, modifierFlags: [])

        // Esc in the canvas returns to the card.
        try click(element(app, "io.mask.2"))
        try prepareInput()
        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(wait { !viewport.exists }, "Esc leaves mask editing")
        XCTAssertTrue(element(app, "browse.inspector.preview.side").isEnabled)

        // Saved: deselect (the inspector leaves and saves the note), then open it again.
        try prepareInput()
        XCUIElement.perform(withKeyModifiers: .command) {
            table.outlineRows.element(boundBy: 0).coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5)).click()
        }
        XCTAssertTrue(wait { !fields.exists }, "no row selected: the note is left")
        try select(table.outlineRows.element(boundBy: 0))
        XCTAssertTrue(shows(fields, headerText + " edited"), "the Header edit was saved: \(values(fields))")
        XCTAssertTrue(wait { tags.descendants(matching: .any).matching(NSPredicate(
            format: "label == %@ OR value == %@", "browse-masks", "browse-masks")).firstMatch.exists }, "the tag was saved")
        XCTAssertFalse(element(app, "io.canvas").exists, "a row change leaves mask editing")
    }

    private let headerText = "Mask note heading"

    /// File › New Note with the stock Image Occlusion type, a pasted diagram,
    /// two drawn masks and a Header.
    private func addOcclusionNote(_ app: XCUIApplication, pasteboard: NSPasteboard) throws {
        try prepareInput()
        try click(element(app, "home.collection.startEmpty"))
        XCTAssertTrue(wait { HomeControls.hittable(HomeControls.deckRows(app, deckID: "1")) != nil })
        try click(try XCTUnwrap(HomeControls.hittable(HomeControls.deckRows(app, deckID: "1"))))
        XCTAssertTrue(element(app, "home.deck.page.1").waitForExistence(timeout: 20))
        try prepareInput()
        app.typeKey("n", modifierFlags: .command)
        let window = app.windows["editor.add.window"]
        XCTAssertTrue(window.waitForExistence(timeout: 15))
        try prepareInput()
        window.popUpButtons["editor.add.type"].click()
        app.menuItems["Image Occlusion"].click()
        let paste = window.buttons["Paste Image"]
        XCTAssertTrue(paste.waitForExistence(timeout: 15))
        pasteboard.clearContents()
        XCTAssertTrue(pasteboard.setData(try diagram(), forType: .png))
        try click(paste)
        let image = element(window, "io.editor.canvas")
        XCTAssertTrue(image.waitForExistence(timeout: 20), "the pasted image shows in the canvas")
        for (from, to) in [(CGVector(dx: 0.08, dy: 0.40), CGVector(dx: 0.36, dy: 0.60)),
                           (CGVector(dx: 0.62, dy: 0.40), CGVector(dx: 0.90, dy: 0.60))] {
            try prepareInput()
            image.coordinate(withNormalizedOffset: from).click(forDuration: 0.1,
                thenDragTo: image.coordinate(withNormalizedOffset: to))
            try prepareInput()
            image.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.94)).click()
        }
        XCTAssertTrue(element(window, "io.mask.2").waitForExistence(timeout: 10), "two masks drawn")
        let header = window.descendants(matching: .any).matching(NSPredicate(
            format: "(label == %@ OR label == %@) AND (elementType == %lu OR elementType == %lu)", "Header", "Header:",
            XCUIElement.ElementType.textField.rawValue, XCUIElement.ElementType.textView.rawValue)).firstMatch
        try click(header)
        try prepareInput()
        app.typeText(headerText)
        try click(window.buttons["editor.add.save"])
        XCTAssertTrue(element(window, "editor.add.result").waitForExistence(timeout: 20))
        try click(window.buttons["editor.add.close"])
        XCTAssertTrue(window.waitForNonExistence(timeout: 15))
    }

    private func maskFrames(_ app: XCUIApplication) -> [CGRect] {
        ["io.mask.1", "io.mask.2"].map { element(app, $0).frame }
    }

    /// A row is clicked at its point: XCTest reads a SwiftUI table's rows as not hittable.
    private func select(_ row: XCUIElement) throws {
        try prepareInput()
        row.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5)).click()
    }

    /// The field page's editable field labelled `name`.
    private func field(_ fields: XCUIElement, _ name: String) -> XCUIElement {
        fields.descendants(matching: .textView).matching(NSPredicate(format: "label == %@", name)).firstMatch
    }

    /// The Header field holds `text` (the page reports its value with a trailing newline).
    private func shows(_ fields: XCUIElement, _ text: String) -> Bool {
        wait {
            let value = self.field(fields, "Header").value as? String ?? ""
            return value.trimmingCharacters(in: .whitespacesAndNewlines) == text
        }
    }

    private func values(_ fields: XCUIElement) -> [String] {
        fields.descendants(matching: .textView).allElementsBoundByIndex.map { "\($0.label)=\($0.value as? String ?? "")" }
    }

    private func capture(_ app: XCUIApplication, _ name: String) {
        let window = app.windows.containing(.outline, identifier: "browse.results.table").firstMatch
        let attachment = XCTAttachment(screenshot: window.exists ? window.screenshot() : app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func click(_ target: XCUIElement) throws {
        XCTAssertTrue(wait { target.exists && target.isEnabled && target.isHittable }, "\(target)")
        try prepareInput()
        target.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).click()
    }

    private func prepareInput() throws {
        try XCTUnwrap(app).bringToFront(bundleIdentifier: bundle)
    }

    private func element(_ root: XCUIElement, _ identifier: String) -> XCUIElement {
        root.descendants(matching: .any).matching(identifier: identifier).firstMatch
    }

    private func wait(_ condition: () -> Bool) -> Bool {
        let end = Date().addingTimeInterval(20)
        while Date() < end {
            if condition() { return true }
            RunLoop.current.run(until: Date().addingTimeInterval(0.1))
        }
        return condition()
    }

    /// Generated in the test process: a square and a circle with their names.
    private func diagram() throws -> Data {
        let size = NSSize(width: 800, height: 500)
        let bitmap = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil,
            pixelsWide: Int(size.width), pixelsHigh: Int(size.height), bitsPerSample: 8, samplesPerPixel: 4,
            hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        let context = try XCTUnwrap(NSGraphicsContext(bitmapImageRep: bitmap))
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context.cgContext, flipped: true)
        context.cgContext.translateBy(x: 0, y: size.height)
        context.cgContext.scaleBy(x: 1, y: -1)
        NSColor.white.setFill()
        NSBezierPath(rect: NSRect(origin: .zero, size: size)).fill()
        NSColor(srgbRed: 0.85, green: 0.92, blue: 1, alpha: 1).setFill()
        NSBezierPath(rect: NSRect(x: 110, y: 60, width: 160, height: 160)).fill()
        NSBezierPath(ovalIn: NSRect(x: 530, y: 60, width: 160, height: 160)).fill()
        let attributes: [NSAttributedString.Key: Any] = [.font: NSFont.boldSystemFont(ofSize: 34), .foregroundColor: NSColor.black]
        ("Square" as NSString).draw(at: NSPoint(x: 130, y: 225), withAttributes: attributes)
        ("Circle" as NSString).draw(at: NSPoint(x: 560, y: 225), withAttributes: attributes)
        context.cgContext.flush()
        return try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
    }
}
#endif
