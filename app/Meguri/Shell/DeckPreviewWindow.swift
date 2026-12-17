import AppModel
import Browse
import SwiftUI

/// The Deck Preview's window (`package/deck-preview` D1, native-interface-contract
/// N33). On the Mac each opened deck file has a standard resizable window of its
/// own beside the main window; on iPhone and iPad the preview covers the app.
/// Its Import shows the deck package sheet on the preview itself.
enum DeckPreviewWindow {
    static let id = "deckPreview"
    static let title = "Deck Preview"
    #if os(macOS)
    static let defaultSize = CGSize(width: 1100, height: 700)
    static let minimumSize = CGSize(width: 720, height: 460)
    #endif
}

/// One preview's content, with the sheet host of its own window.
struct DeckPreviewWindowContent: View {
    let model: DeckPreviewModel
    let collection: ReviewCollection
    let features: ShellFeatures
    let configuration: LaunchConfiguration
    let close: () -> Void
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismissWindow) private var dismissWindow
    @Environment(\.scenePhase) private var scenePhase
    @State private var closer = DeckPreviewWindowCloser()
    #endif

    var body: some View {
        preview
            #if os(macOS)
            .frame(minWidth: DeckPreviewWindow.minimumSize.width, minHeight: DeckPreviewWindow.minimumSize.height)
            // The window keeps the collection open on its own, so a preview
            // whose main window closed can still import (scene activity).
            .onChange(of: scenePhase, initial: true) { _, phase in
                if collection.updateSceneActivity(model.id, active: phase == .active, background: phase == .background) {
                    collection.setForeground(false)
                }
            }
            .onDisappear {
                // First the import hand-off (D7): an import still running moves to
                // the main window, which registers its own activity as it opens.
                collection.deckPreviews.windowClosed(model.id)
                if collection.removeSceneActivity(model.id), !collection.deckImport.active {
                    collection.setForeground(false)
                }
            }
            #endif
            .modifier(PresentationHost(navigation: collection.navigation, features: features,
                                       configuration: configuration, isActive: true, host: .deckPreview(model.id)))
            .modifier(LaunchEnvironment(configuration: configuration))
            .onChange(of: collection.deckPreviews.closing[model.id], initial: true) { _, showMain in
                guard let showMain else { return }
                #if os(macOS)
                // The main window first, so closing the last window never quits the app.
                if showMain { openWindow(id: WindowMetrics.mainWindowID) }
                closeWindow()
                #else
                close()
                #endif
            }
    }

    #if os(macOS)
    private func closeWindow() {
        let id = model.id
        closer.close { dismissWindow(id: DeckPreviewWindow.id, value: id) }
    }
    #endif

    @ViewBuilder private var preview: some View {
        #if os(macOS)
        DeckPreviewView(model: model, closer: closer, close: closeWindow)
        #else
        DeckPreviewView(model: model, close: close)
        #endif
    }
}

#if os(macOS)
/// A preview window's scene content: its own `dismiss` closes it, and a
/// window whose preview has ended (the collection closed) closes itself.
struct DeckPreviewWindowScene: View {
    let id: UUID?
    let collection: ReviewCollection?
    let features: ShellFeatures
    let configuration: LaunchConfiguration
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        if let collection, let id, let model = collection.deckPreviews.preview(id) {
            DeckPreviewWindowContent(model: model, collection: collection, features: features,
                                     configuration: configuration) { dismiss() }
        } else {
            Color.clear.onAppear { dismiss() }
        }
    }
}

/// The main window opens each new preview's window, and brings an open one forward.
struct DeckPreviewWindowOpener: ViewModifier {
    let collection: ReviewCollection?
    @Environment(\.openWindow) private var openWindow

    func body(content: Content) -> some View {
        content
            .onAppear { collection?.deckPreviews.workspaceOpenerMounted = true }
            .onDisappear { collection?.deckPreviews.workspaceOpenerMounted = false }
            .onChange(of: collection?.deckPreviews.pendingOpens, initial: true) { _, ids in
                guard let registry = collection?.deckPreviews, ids?.isEmpty == false else { return }
                for id in registry.takePendingOpens() { openWindow(id: DeckPreviewWindow.id, value: id) }
            }
            .onChange(of: collection?.deckPreviews.focusRequest, initial: true) { _, id in
                guard let id, let registry = collection?.deckPreviews else { return }
                registry.focusRequest = nil
                openWindow(id: DeckPreviewWindow.id, value: id)
            }
    }
}
#else
/// On iPhone and iPad the newest preview covers the app until it closes.
struct DeckPreviewCover: ViewModifier {
    let collection: ReviewCollection?
    let features: ShellFeatures
    let configuration: LaunchConfiguration

    private var shown: Binding<DeckPreviewID?> {
        Binding(get: { collection?.deckPreviews.shown.map(DeckPreviewID.init) },
                set: { value in
                    guard value == nil, let registry = collection?.deckPreviews, let id = registry.shown else { return }
                    registry.windowClosed(id)
                })
    }

    func body(content: Content) -> some View {
        content.fullScreenCover(item: shown) { item in
            if let collection, let model = collection.deckPreviews.preview(item.id) {
                DeckPreviewWindowContent(model: model, collection: collection, features: features,
                                         configuration: configuration) {
                    collection.deckPreviews.windowClosed(item.id)
                }
            }
        }
    }
}

struct DeckPreviewID: Identifiable, Hashable { let id: UUID }
#endif
