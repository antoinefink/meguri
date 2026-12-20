#if os(macOS)
import AppKit
import AppModel
import CardRendering
import CoreBridge
import DesignSystem
import SwiftUI

/// N21.12 (Antoine, 2026-12-06: 1A 2A 3A): opens Browse's Card Preview window
/// when the model asks, and brings it forward on each later request.
struct BrowseCardWindowPresentation: ViewModifier {
    let model: BrowseModel
    @Environment(\.locale) private var locale

    func body(content: Content) -> some View {
        content.onChange(of: model.cardWindow.raiseRequests) {
            guard model.cardWindow.isOpen else { return }
            BrowseCardPreviewWindow.show(BrowseCardWindowContent(model: model).environment(\.locale, locale), model: model)
        }
    }
}

/// The window itself: a standard, resizable Mac window that remembers its
/// frame. Its close button and ⌘W close it; it never asks anything.
@MainActor
final class BrowseCardPreviewWindow: NSObject, NSWindowDelegate {
    private(set) static var current: BrowseCardPreviewWindow?
    private static let frameName = "MeguriCardPreview"
    static let identifier = "browse.cardWindow.window"

    private let window: CardPreviewKeyWindow
    private let model: BrowseModel
    private var closing = false

    static func show(_ content: some View, model: BrowseModel) {
        if let current, current.model === model {
            current.window.makeKeyAndOrderFront(nil)
            return
        }
        current?.close()
        current = BrowseCardPreviewWindow(content: content, model: model)
    }

    private init(content: some View, model: BrowseModel) {
        self.model = model
        // The toolbar, title and subtitle come from the content (scene bridging).
        let controller = NSHostingController(rootView: AnyView(EmptyView()))
        window = CardPreviewKeyWindow(contentViewController: controller)
        super.init()
        controller.rootView = AnyView(content.modifier(CloseWhenModelCloses(window: model.cardWindow) { [weak self] in self?.close() }))
        window.styleMask = [.titled, .closable, .miniaturizable, .resizable]
        window.toolbarStyle = .unified
        window.identifier = NSUserInterfaceItemIdentifier(Self.identifier)
        window.isReleasedWhenClosed = false
        window.tabbingMode = .disallowed
        window.delegate = self
        let actions = BrowseCardWindowActions(model: model)
        window.plainKey = { actions.plainKey($0) }
        window.commandKey = { actions.commandKey($0) }
        if !window.setFrameUsingName(Self.frameName) {
            window.setContentSize(BrowseCardWindowMetrics.defaultSize)
            place(window, beside: BrowseCardWindowActions.mainWindow)
        }
        window.setFrameAutosaveName(Self.frameName)
        window.makeKeyAndOrderFront(nil)
    }

    /// The first time: beside the workspace, after its trailing edge where the
    /// screen has room, else before its leading edge, else over its trailing side.
    private func place(_ window: NSWindow, beside main: NSWindow?) {
        guard let main, let screen = (main.screen ?? NSScreen.main)?.visibleFrame else { return window.center() }
        let size = window.frame.size, gap = BrowseCardWindowMetrics.offset
        let top = min(main.frame.maxY, screen.maxY) - size.height
        var x: CGFloat
        if main.frame.maxX + gap + size.width <= screen.maxX {
            x = main.frame.maxX + gap
        } else if main.frame.minX - gap - size.width >= screen.minX {
            x = main.frame.minX - gap - size.width
        } else {
            x = min(main.frame.maxX, screen.maxX) - size.width - gap
        }
        x = max(screen.minX, x)
        window.setFrameOrigin(NSPoint(x: x, y: max(screen.minY, top)))
    }

    func close() {
        guard !closing else { return }
        closing = true
        window.close()
        if Self.current === self { Self.current = nil }
        model.cardWindow.close()
    }

    func windowWillClose(_ notification: Notification) {
        closing = true
        if Self.current === self { Self.current = nil }
        model.cardWindow.close()
    }
}

/// The keys the window takes before its card page does (N21.12): Space flips,
/// ← and → step, R replays; ⌘W closes; ⌘E, ⌥⌘I and the zoom keys, which the
/// menu bar does not offer while this window has the keys.
private final class CardPreviewKeyWindow: NSWindow {
    var plainKey: (NSEvent) -> Bool = { _ in false }
    var commandKey: (NSEvent) -> Bool = { _ in false }

    override func sendEvent(_ event: NSEvent) {
        if event.type == .keyDown, ownsPlainKeys,
           event.modifierFlags.intersection([.command, .control, .option, .shift]).isEmpty, plainKey(event) {
            return
        }
        super.sendEvent(event)
    }

    /// The window's own keys go to it unless a control (Full Keyboard Access)
    /// or a text input has the focus; a text input inside the card is checked
    /// by the action itself (`BrowseCardPreview.editing`).
    private var ownsPlainKeys: Bool {
        guard let responder = firstResponder else { return true }
        if responder is NSText || responder is NSControl { return false }
        if let view = responder as? NSView, view.enclosingMenuItem != nil { return false }
        return true
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting([.capsLock, .numericPad, .function])
        if flags == .command, event.charactersIgnoringModifiers == "w" {
            performClose(nil)
            return true
        }
        if commandKey(event) { return true }
        return super.performKeyEquivalent(with: event)
    }
}

/// What the window's controls and keys do.
@MainActor
struct BrowseCardWindowActions {
    let model: BrowseModel
    private var window: BrowseCardWindow { model.cardWindow }

    static var mainWindow: NSWindow? {
        NSApp.windows.first { $0.identifier?.rawValue == "main" && $0.isVisible }
    }

    func plainKey(_ event: NSEvent) -> Bool {
        // A text input or an input method inside the card keeps its keys.
        guard !window.preview.editing else { return false }
        switch event.keyCode {
        case 49: if !event.isARepeat { window.preview.flip() }  // Space
        case 123: window.step(by: -1)   // ←
        case 124: window.step(by: 1)    // →
        default:
            guard event.charactersIgnoringModifiers?.lowercased() == "r" else { return false }
            if !event.isARepeat { window.preview.replay() }
        }
        return true
    }

    func commandKey(_ event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting([.capsLock, .numericPad, .function])
        let key = event.charactersIgnoringModifiers ?? ""
        switch (flags, key) {
        case (.command, "e"): editNote()
        case ([.command, .option], "e"): editTemplate()
        case ([.command, .option], "i"): cardInfo()
        case (.command, "="), (.command, "+"), ([.command, .shift], "+"), ([.command, .shift], "="): window.zoomIn()
        case (.command, "-"): window.zoomOut()
        default: return false
        }
        return true
    }

    /// Edit Note: the workspace comes forward with the note's first field
    /// focused in the inspector (N21.8's Edit Note in Browse).
    func editNote() {
        guard window.followsSelection, model.inspector.canEditNote else { return }
        bringBrowseForward()
        // The fields are on the Note tab; the field takes the focus, not the table.
        model.inspector.tab = .note
        model.inspector.editNote()
    }

    /// Edit Template (W17): the template editor on this card, on the side shown.
    func editTemplate() {
        guard window.followsSelection else { return }
        window.editTemplate()
    }

    /// Card Info: the inspector's Info tab, in the workspace.
    func cardInfo() {
        guard window.followsSelection else { return }
        bringBrowseForward()
        model.inspector.show()
        model.inspector.tab = .info
    }

    /// Show in Browse: the workspace comes forward on Browse, the table with
    /// the keys and the row in view.
    func showBrowse() {
        guard window.followsSelection else { return }
        bringBrowseForward()
        model.results.requestTableFocus()
        // A table shown again first restores its kept scroll position: the row is brought into view after it.
        let results = model.results
        Task { @MainActor in
            try? await Task.sleep(for: BrowseCardWindowMetrics.revealDelay)
            results.revealCurrentRow()
        }
    }

    private func bringBrowseForward() {
        // The workspace may have been closed while this window stayed open.
        if let main = Self.mainWindow { main.makeKeyAndOrderFront(nil) } else { window.openWorkspace() }
        window.showBrowse()
        model.results.revealCurrentRow()
    }

    func perform(_ command: BrowseCommand) { window.perform(command) }
}

/// Closes the window once the model no longer has it open (Space in the
/// table, the collection closing).
private struct CloseWhenModelCloses: ViewModifier {
    let window: BrowseCardWindow
    let close: () -> Void
    func body(content: Content) -> some View {
        content.onChange(of: window.isOpen) { _, open in
            if !open { close() }
        }
    }
}

enum BrowseCardWindowMetrics {
    // Room for Play, Front | Back and More beside a title, before the overflow menu takes them.
    static let defaultSize = NSSize(width: 640, height: 560)
    static let minimumWidth: CGFloat = 340
    static let minimumHeight: CGFloat = 260
    static let offset: CGFloat = 24
    static let revealDelay: Duration = .milliseconds(200)
}

/// The window's content (N21.12): the card as review renders it, the whole
/// window below the toolbar; Previous and Next before the title, then
/// Play (always there, dimmed when the card has no sound, so stepping never
/// moves the controls), Front | Back, the note's other cards in Notes mode,
/// and More.
struct BrowseCardWindowContent: View {
    let model: BrowseModel
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.locale) private var locale

    private var window: BrowseCardWindow { model.cardWindow }
    private var actions: BrowseCardWindowActions { BrowseCardWindowActions(model: model) }

    var body: some View {
        card
            .frame(minWidth: BrowseCardWindowMetrics.minimumWidth, maxWidth: .infinity,
                   minHeight: BrowseCardWindowMetrics.minimumHeight, maxHeight: .infinity)
            .navigationTitle(Text(verbatim: BrowseCardWindowText.title(window.shown?.titleHTML, locale: locale)))
            .navigationSubtitle(Text(verbatim: subtitle))
            .toolbar {
                ToolbarItem(placement: .navigation) { steps }
                ToolbarItemGroup(placement: .primaryAction) {
                    play
                    BrowsePreviewSidePicker(preview: window.preview, place: "browse.cardWindow")
                        .disabled(window.unavailable)
                    if siblings { siblingButton }
                    more
                }
            }
            .onChange(of: colorScheme, initial: true) { _, scheme in
                window.preview.setAppearance(scheme == .dark ? .dark : .light)
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("browse.cardWindow")
    }

    /// The page stays in the window under "Card Unavailable", so the next
    /// row's card keeps rendering there and shows the moment it is ready.
    private var card: some View {
        let unavailable = window.showsUnavailable || window.preview.failed
        return ZStack {
            // A page with no card asked for (the selection cleared before any card was named) shows nothing.
            if let pair = window.preview.pair, window.preview.hasRequestedCard {
                BrowsePreviewCard(pair: pair)
                    .allowsHitTesting(!unavailable)
                    .accessibilityHidden(unavailable)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("browse.cardWindow.card")
            }
            if unavailable {
                ContentUnavailableView {
                    Label { Text("browse.cardWindow.unavailable", bundle: .module) } icon: { Image(systemName: "rectangle.slash") }
                } description: {
                    Text("browse.cardWindow.unavailable.detail", bundle: .module)
                } actions: {
                    if window.preview.failed && window.preview.hasRequestedCard {
                        Button { window.retryIfFailed() } label: { Text("browse.failed.tryAgain", bundle: .module) }
                            .accessibilityIdentifier("browse.cardWindow.tryAgain")
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(.background)
                .accessibilityIdentifier("browse.cardWindow.unavailable")
            }
        }
    }

    /// "Card 1 · Languages › Spanish · 3 of 248".
    private var subtitle: String {
        guard let shown = window.shown else { return "" }
        var parts = [BrowseCardWindowText.card(template: shown.template, ord: shown.ord, locale: locale)]
        if let deck = shown.deck { parts.append(deck.components(separatedBy: "::").joined(separator: " › ")) }
        // The selection's place shows even while its card renders, so it never blinks.
        if let position = window.position {
            parts.append(BrowseCardWindowText.position(position.index, of: position.count, locale: locale))
        }
        return parts.joined(separator: " · ")
    }

    /// Back and forward, as Finder and Safari draw them.
    private var steps: some View {
        ControlGroup {
            Button { window.step(by: -1) } label: {
                Label { Text("browse.cardWindow.previous", bundle: .module) } icon: { Image(systemName: "chevron.left") }
            }
            .disabled(!window.canStep(by: -1))
            .help(Text("browse.cardWindow.previous.help", bundle: .module))
            .accessibilityIdentifier("browse.cardWindow.previous")
            Button { window.step(by: 1) } label: {
                Label { Text("browse.cardWindow.next", bundle: .module) } icon: { Image(systemName: "chevron.right") }
            }
            .disabled(!window.canStep(by: 1))
            .help(Text("browse.cardWindow.next.help", bundle: .module))
            .accessibilityIdentifier("browse.cardWindow.next")
        }
        .controlGroupStyle(.navigation)
    }

    private var play: some View {
        Button { window.preview.replay() } label: {
            Label { Text("browse.inspector.preview.play", bundle: .module) } icon: { Image(systemName: "speaker.wave.2") }
        }
        .disabled(!window.preview.hasAudio || window.showsUnavailable || window.preview.failed)
        .help(Text("browse.cardWindow.play.help", bundle: .module))
        .accessibilityIdentifier("browse.cardWindow.play")
    }

    /// Notes mode: rows are notes, so the note's other cards are reached here.
    private var siblings: Bool {
        guard let shown = window.shown else { return false }
        return model.results.list?.mode == .notes && shown.cardCount > 1 && window.followsSelection
    }

    private var siblingButton: some View {
        Button {
            guard let shown = window.shown else { return }
            model.inspector.showCard((shown.cardIndex + 1) % shown.cardCount)
        } label: {
            Text(verbatim: BrowseInspectorText.card(window.shown?.cardIndex ?? 0, of: window.shown?.cardCount ?? 1, locale: locale))
        }
        .accessibilityIdentifier("browse.cardWindow.nextCard")
    }

    private var more: some View {
        Menu {
            Button { actions.editNote() } label: { Text("browse.cardWindow.editNote", bundle: .module) }
                .keyboardShortcut("e", modifiers: .command)
                .disabled(!window.followsSelection || !model.inspector.canEditNote)
                .accessibilityIdentifier("browse.cardWindow.editNote")
            Button { actions.editTemplate() } label: { Text("browse.cardWindow.editTemplate", bundle: .module) }
                .keyboardShortcut("e", modifiers: [.command, .option])
                .disabled(!window.followsSelection || !model.cardWindow.canEditTemplate)
                .accessibilityIdentifier("browse.cardWindow.editTemplate")
            Button { actions.showBrowse() } label: { Text("browse.cardWindow.showInBrowse", bundle: .module) }
                .disabled(!window.followsSelection)
            Button { actions.cardInfo() } label: { Text("browse.cardWindow.cardInfo", bundle: .module) }
                .keyboardShortcut("i", modifiers: [.command, .option])
                .disabled(!window.followsSelection)
            Divider()
            Menu {
                ForEach(Array(UInt8(0)...7), id: \.self) { flag in
                    Button { actions.perform(.flag(flag)) } label: {
                        BrowseFlagLabel(flag: flag, names: model.flagNames, locale: locale)
                    }
                    .disabled(!enabled(.flag(flag)))
                    if flag == 0 { Divider() }
                }
            } label: { Text(verbatim: BrowseCommandText.title(.flag(1), model.commands.state(.flag(1)), locale: locale)) }
                .disabled(!window.followsSelection)
            command(window.shows(.suspend) ? .suspend : .unsuspend)
            command(window.shows(.bury) ? .bury : .unbury)
            Divider()
            Button { window.zoomIn() } label: { Text("browse.cardWindow.zoomIn", bundle: .module) }
                .keyboardShortcut("+", modifiers: .command)
                .disabled(!window.canZoomIn)
            Button { window.zoomOut() } label: { Text("browse.cardWindow.zoomOut", bundle: .module) }
                .keyboardShortcut("-", modifiers: .command)
                .disabled(!window.canZoomOut)
            Button { window.actualSize() } label: { Text("browse.cardWindow.actualSize", bundle: .module) }
                .disabled(window.zoom == CardZoom())
        } label: {
            Label { Text("browse.cardWindow.more", bundle: .module) } icon: { Image(systemName: "ellipsis.circle") }
        }
        .accessibilityIdentifier("browse.cardWindow.more")
    }

    private func enabled(_ command: BrowseCommand) -> Bool { window.canPerform(command) }

    private func command(_ command: BrowseCommand) -> some View {
        Button { actions.perform(command) } label: {
            Text(verbatim: BrowseCommandText.title(command, model.commands.state(command), locale: locale))
        }
        .disabled(!enabled(command))
        .accessibilityIdentifier("browse.cardWindow.command.\(BrowseCommandIdentifier.of(command))")
    }
}

/// The window's strings (N21.12).
enum BrowseCardWindowText {
    /// The note's first field as plain text, else "Card Preview".
    static func title(_ html: String?, locale: Locale = .current) -> String {
        var text = html ?? ""
        text = text.replacingOccurrences(of: #"\[sound:[^\]]*\]"#, with: " ", options: .regularExpression)
        text = text.replacingOccurrences(of: "<[^>]*>", with: " ", options: .regularExpression)
        for (entity, character) in [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")] {
            text = text.replacingOccurrences(of: entity, with: character)
        }
        text = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        if text.isEmpty { return BrowseStrings.text("browse.cardWindow.title", locale: locale) }
        return text.count > 80 ? String(text.prefix(79)) + "…" : text
    }

    /// The card's template name, or "Cloze <n>" for a cloze card.
    static func card(template: String?, ord: UInt32, locale: Locale = .current) -> String {
        if let template { return template }
        let number = Int(ord) + 1
        return String(localized: "browse.cardWindow.cloze", defaultValue: "\(number.formatted(.number.locale(locale)))",
                      bundle: .module, locale: locale)
    }

    /// "3 of 248".
    static func position(_ index: Int, of count: Int, locale: Locale = .current) -> String {
        let shown = { (n: Int) in n.formatted(.number.locale(locale)) }
        return String(localized: "browse.cardWindow.position", defaultValue: "\(shown(index + 1)) \(shown(count))", bundle: .module,
                      locale: locale)
    }
}
#endif
