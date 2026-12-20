#if os(macOS)
import AppKit
import AppModel
import NoteTypes
import SwiftUI

/// Edit Template's window on the Mac (`notetypes/workspace` W17; N34): one
/// standard resizable window beside the main one, opened from a card (Card
/// Preview, Browse, review) and brought forward on the next card asked for.
enum TemplateEditorWindow {
    static let id = "templateEditor"
    static let title = "Edit Template"
    static let defaultSize = CGSize(width: 1040, height: 680)
    static let minimumSize = CGSize(width: 720, height: 460)
}

/// The window's content: the editor over the collection's Note Types
/// workspace. Its close button and ⌘W ask first when the draft has changes.
struct TemplateEditorWindowScene: View {
    let collection: ReviewCollection?
    let configuration: LaunchConfiguration
    @Environment(\.dismissWindow) private var dismissWindow
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        if let collection {
            let flow = collection.templateEditor
            TemplateEditorView(flow: flow, openNoteTypes: { openNoteTypes(collection) },
                               close: { dismissWindow(id: TemplateEditorWindow.id) })
                .frame(minWidth: TemplateEditorWindow.minimumSize.width, minHeight: TemplateEditorWindow.minimumSize.height)
                .background(TemplateEditorWindowGuard(flow: flow))
                .onDisappear { flow.closed() }
                .modifier(LaunchEnvironment(configuration: configuration))
        }
    }

    /// Open in Note Types: the main window comes forward on this note type's
    /// Cards tab; false while a review holds the main window.
    private func openNoteTypes(_ collection: ReviewCollection) -> Bool {
        guard collection.review == nil, collection.navigation.review == nil else { return false }
        openWindow(id: WindowMetrics.mainWindowID)
        collection.noteTypes.tab = .cards
        collection.navigation.select(.section(.noteTypes))
        return true
    }
}

/// Closing the window (its button, ⌘W) asks first while the draft has
/// changes: Save, Don't Save or Cancel (the flow's question).
private struct TemplateEditorWindowGuard: NSViewRepresentable {
    let flow: TemplateEditorFlow

    func makeCoordinator() -> Coordinator { Coordinator(flow: flow) }
    func makeNSView(context: Context) -> ObserverView {
        let view = ObserverView()
        view.changedWindow = { [weak coordinator = context.coordinator] in coordinator?.install(on: $0) }
        return view
    }
    func updateNSView(_ view: ObserverView, context: Context) {
        context.coordinator.flow = flow
        context.coordinator.install(on: view.window)
    }
    static func dismantleNSView(_ view: ObserverView, coordinator: Coordinator) { coordinator.restore() }

    final class ObserverView: NSView {
        var changedWindow: ((NSWindow?) -> Void)?
        override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); changedWindow?(window) }
    }

    final class Coordinator: NSObject, NSWindowDelegate {
        var flow: TemplateEditorFlow
        private weak var window: NSWindow?
        // NSObject's nonisolated selector introspection only reads this weak
        // reference. Installation and all window callbacks stay on MainActor.
        nonisolated(unsafe) private weak var previous: (any NSWindowDelegate)?

        init(flow: TemplateEditorFlow) { self.flow = flow }

        func install(on window: NSWindow?) {
            guard let window, window.delegate !== self else { return }
            restore()
            window.identifier = NSUserInterfaceItemIdentifier("noteTypes.templateEditor.window")
            self.window = window; previous = window.delegate; window.delegate = self
        }

        func restore() {
            if window?.delegate === self { window?.delegate = previous }
            window = nil; previous = nil
        }

        func windowShouldClose(_ sender: NSWindow) -> Bool {
            guard flow.requestClose() else { return false }
            return previous?.windowShouldClose?(sender) ?? true
        }

        nonisolated override func responds(to selector: Selector!) -> Bool {
            super.responds(to: selector) || previous?.responds(to: selector) == true
        }
        nonisolated override func forwardingTarget(for selector: Selector!) -> Any? {
            if previous?.responds(to: selector) == true { return previous }
            return super.forwardingTarget(for: selector)
        }
    }
}
#endif
