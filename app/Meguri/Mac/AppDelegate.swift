#if os(macOS)
import AppKit
import Observation

/// Keeps deliveries made before the main workspace appears, for the app's whole run.
@Observable @MainActor
final class MacOpenURLInbox {
    private(set) var revision: UInt64 = 0
    @ObservationIgnored private var pending: [URL] = []

    func enqueue(_ urls: [URL]) {
        guard !urls.isEmpty else { return }
        pending.append(contentsOf: urls)
        revision += 1
    }

    func drain() -> [URL] {
        defer { pending.removeAll() }
        return pending
    }
}

/// The app delegate SwiftUI forwards to on the Mac (KTD10). It decides the
/// app's lifetime around its one window (R11, R1667): closing the window
/// quits Meguri, unless a Migaku or AnkiConnect integration is enabled,
/// whose servers live in this process; then the app keeps running and the
/// Dock icon (or Window > Meguri, which the `Window` scene provides) opens
/// the window again. ⌘Q always quits.
final class AppDelegate: NSObject, NSApplicationDelegate {
    /// Whether an integration is enabled. The integrations controller (U144)
    /// sets it; the test hooks set it from `-MeguriIntegrations`.
    static var closeCollection: (() async -> Bool)?

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard let close = Self.closeCollection else { return .terminateNow }
        Task { sender.reply(toApplicationShouldTerminate: await close()) }
        return .terminateLater
    }

    static var keepsRunningWithoutWindow = false
    /// App-scoped activation state so Settings-only sessions still track Mac focus.
    static var applicationActiveChanged: ((Bool) -> Void)?
    /// Opens the main window; the root view hands over SwiftUI's
    /// `openWindow` action, which outlives the window.
    static var openMainWindow: (() -> Void)?
    static let openURLs = MacOpenURLInbox()

    func application(_ application: NSApplication, open urls: [URL]) {
        Self.openURLs.enqueue(urls)
        Self.openMainWindow?()
    }

    func applicationWillResignActive(_ notification: Notification) { Self.applicationActiveChanged?(false) }
    func applicationDidBecomeActive(_ notification: Notification) { Self.applicationActiveChanged?(!NSApp.isHidden) }
    func applicationDidHide(_ notification: Notification) { Self.applicationActiveChanged?(false) }
    func applicationDidUnhide(_ notification: Notification) { Self.applicationActiveChanged?(NSApp.isActive && !NSApp.isHidden) }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        !Self.keepsRunningWithoutWindow
    }

    /// A click on the Dock icon (or opening the app again) with the workspace
    /// closed opens it, including when only the standalone Add or Card Preview window remains.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        let visibleWindows = sender.windows.filter(\.isVisible)
        // Match only Add: a visible workspace, Settings or system sheet keeps
        // AppKit's existing reopen behavior.
        // The Card Preview window (N21.12) and a Deck Preview window (N33) need the workspace too.
        let onlyAddIsVisible = !visibleWindows.isEmpty && visibleWindows.allSatisfy {
            ["editor.add.window", "browse.cardWindow.window", "deckPreview.window"].contains($0.identifier?.rawValue)
        }
        guard !hasVisibleWindows || onlyAddIsVisible,
              let openMainWindow = Self.openMainWindow else { return true }
        openMainWindow()
        return false
    }
}
#endif
