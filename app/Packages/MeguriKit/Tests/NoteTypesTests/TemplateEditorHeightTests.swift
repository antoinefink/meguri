#if os(macOS)
import AppKit
import AppModel
import ObjectiveC
import Testing
@testable import NoteTypes

@MainActor @Suite struct TemplateEditorHeightTests {
    @MainActor private struct Editor {
        let coordinator: TemplateCodeEditor.Coordinator
        let textView: CodeTextView
        let scroll: NSScrollView
        let key: TemplateEditorKey

        var clipHeight: CGFloat {
            scroll.contentSize.height - scroll.contentInsets.top - scroll.contentInsets.bottom
        }

        func textHeight() throws -> CGFloat {
            let manager = try #require(textView.layoutManager)
            let container = try #require(textView.textContainer)
            manager.ensureLayout(for: container)
            return manager.usedRect(for: container).height + 2 * textView.textContainerInset.height
        }

        func forceStaleHeight() throws {
            textView.minSize = .zero
            let selector = #selector(NSView.setFrameSize(_:))
            let implementation = try #require(class_getMethodImplementation(NSView.self, selector))
            typealias Resize = @convention(c) (NSView, Selector, NSSize) -> Void
            let resize = unsafeBitCast(implementation, to: Resize.self)
            resize(textView, selector, NSSize(width: textView.frame.width, height: 42))
            #expect(textView.frame.height == 42)
        }
    }

    private var longText: String {
        (1...40).map { "<div>Line \($0)</div>" }.joined(separator: "\n") + "\n"
    }

    private func editor(_ text: String = "one\ntwo") -> Editor {
        let key = TemplateEditorKey(notetype: 7, card: 0, part: .front)
        let parent = TemplateCodeEditor(
            key: key, text: text, editable: true, fields: ["Front", "Back"], request: nil, insertMenu: [],
            accessibilityLabel: "Front", onChange: { _ in }, onConsume: { _ in }, onFlip: nil,
            onReplaceFront: { _, _ in false }, syntax: { _, _ in [] })
        let coordinator = TemplateCodeEditor.Coordinator()
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 360, height: 140))
        scroll.borderType = .noBorder
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = NSEdgeInsets(top: 7, left: 0, bottom: 11, right: 0)
        let textView = CodeTextView(usingTextLayoutManager: false)
        textView.isRichText = false
        textView.font = TemplateCodeEditor.Coordinator.font
        textView.typingAttributes = TemplateCodeEditor.Coordinator.plain
        textView.textContainerInset = NSSize(width: 4, height: 8)
        textView.minSize = .zero
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.textContainer?.widthTracksTextView = true
        textView.delegate = coordinator
        textView.coordinator = coordinator
        scroll.documentView = textView
        textView.setFrameSize(NSSize(width: scroll.contentSize.width, height: 42))
        coordinator.textView = textView
        coordinator.parent = parent
        coordinator.show(key: key, text: text)
        return Editor(coordinator: coordinator, textView: textView, scroll: scroll, key: key)
    }

    @Test func replacingTwoLinesHoldsAllLinesIncludingTheFinalEmptyLine() throws {
        let editor = editor()
        #expect(editor.textView.frame.height == editor.clipHeight)
        editor.coordinator.show(key: editor.key, text: longText)
        let height = try editor.textHeight()
        #expect(height > editor.clipHeight)
        #expect(editor.textView.frame.height >= height)
    }

    @Test func showingTheSameTextRepairsTheStaleHeight() throws {
        let editor = editor(longText)
        let height = try editor.textHeight()
        try editor.forceStaleHeight()
        editor.coordinator.show(key: editor.key, text: longText)
        #expect(editor.textView.frame.height >= height)
    }

    @Test func settingTheFrameCannotClipLaidOutText() throws {
        let editor = editor(longText)
        let height = try editor.textHeight()
        try editor.forceStaleHeight()
        editor.textView.setFrameSize(NSSize(width: editor.textView.frame.width, height: 42))
        #expect(editor.textView.frame.height >= height)
    }

    @Test func shortTextFillsTheClipAndShrinksAfterLongText() throws {
        let editor = editor()
        #expect(editor.textView.frame.height == editor.clipHeight)
        editor.coordinator.show(key: editor.key, text: longText)
        #expect(editor.textView.frame.height > editor.clipHeight)
        editor.coordinator.show(key: editor.key, text: "short")
        #expect(try editor.textHeight() < editor.clipHeight)
        #expect(editor.textView.frame.height == editor.clipHeight)
    }

    @Test func growingTheClipGrowsTheView() {
        let editor = editor()
        let oldHeight = editor.textView.frame.height
        editor.scroll.setFrameSize(NSSize(width: 360, height: 300))
        editor.scroll.tile()
        editor.textView.setFrameSize(NSSize(width: editor.textView.frame.width, height: oldHeight))
        #expect(editor.clipHeight > oldHeight)
        #expect(editor.textView.frame.height == editor.clipHeight)
    }

    @Test func replacingTextInvalidatesTheWholeView() {
        let editor = editor()
        editor.textView.needsDisplay = false
        editor.coordinator.show(key: editor.key, text: "three\nfour")
        #expect(editor.textView.needsDisplay)
    }
}
#endif
