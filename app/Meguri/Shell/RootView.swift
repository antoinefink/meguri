import AppModel
import CoreBridge
import Editor
import Home
import Review
import SwiftUI

/// The root of the window (KTD10): the tab layout at compact width, the
/// sidebar layout at regular width and always on the Mac (R2–R4), both over
/// one `AppNavigation`, so a switch between them keeps everything (R5). It
/// presents sheets over whichever is shown (R25), opens `meguri://` links
/// (R319–R321), keeps the device's UI state for the next launch (R12, R13,
/// R20), and injects the launch clock, time zone and locale. A test-hook
/// route's sheet or alert shows over it at launch, a route's screen in its
/// place (KTD18).
struct RootView: View {
    let configuration: LaunchConfiguration
    let navigation: AppNavigation
    let features: ShellFeatures
    let uiStateStore: UIStateStore
    let collection: ReviewCollection?
    @Environment(\.scenePhase) private var scenePhase
    @State private var launchSheet: Bool
    @State private var launchAlert: Bool
    @State private var linkRefusal: DeepLinkRefusal?
    @State private var deckNameBesideList = false
    @State private var browseBesideNote = false
    @State private var collectionSceneID = UUID()
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.layoutFollowsForcedSizeClass) private var layoutFollowsForcedSizeClass
    #else
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings
    #endif

    init(configuration: LaunchConfiguration, navigation: AppNavigation, features: ShellFeatures, uiStateStore: UIStateStore, collection: ReviewCollection? = nil) {
        self.collection = collection
        self.configuration = configuration
        self.navigation = navigation
        self.features = features
        self.uiStateStore = uiStateStore
        let style = configuration.initialPresentation?.style
        _launchSheet = State(initialValue: style == .sheet)
        #if os(macOS)
        // Presented by `.task` once the app is visible (`untilUnhidden`).
        _launchAlert = State(initialValue: false)
        #else
        _launchAlert = State(initialValue: style == .alert)
        #endif
    }

    private var layout: ShellLayout {
        #if os(iOS)
        // An iPhone keeps the tab layout at any width, unfolded included (R3, N13).
        (UIDevice.current.userInterfaceIdiom == .phone && !layoutFollowsForcedSizeClass) || sizeClass == .compact
            ? .compact : .sidebar
        #else
        .sidebar
        #endif
    }

    #if os(iOS)
    /// The tab layout's list beside the deck: not for the welcome (N18.3), and not
    /// decided while the collection is still opening, unless the launch found the
    /// collection's file or kept its last read: then it is laid out for one from the first
    /// frame, so the opened Duo does not switch from one column to two (N27.6).
    private var besideDetail: Bool? {
        guard let collection else { return true }
        switch collection.state {
        case .unopened, .loading:
            return collection.keptHome != nil || collection.collectionFileAtLaunch ? true : nil
        case .noFile: return false
        case .ready, .unavailable, .creationRecovery, .failed: return true
        }
    }
    #endif

    var body: some View {
        Group {
            if let launchScreen {
                // A test-hook route's screen, on its own: it is not one of
                // the shell's.
                NavigationStack { launchScreen }
            } else {
                switch layout {
                case .compact:
                    #if os(iOS)
                    CompactRootView(navigation: navigation, features: features, configuration: configuration,
                        // Today beside the list shows its own waiting state (N27.3).
                        hasDecks: collection.map { $0.homePhase.showsDecks || $0.homePhase == .pending } ?? false,
                        besideDetail: besideDetail)
                    #endif
                case .sidebar:
                    SidebarRootView(navigation: navigation, features: features, configuration: configuration)
                }
            }
        }
        .focusedSceneValue(\.nativeCommandContext, collection.map {
            NativeCommandContext(collection: $0, host: .main, layout: layout, statsPage: features.statsPage)
                .observingReviewAvailability()
        })
        .background {
            if let collection { FindSecondKey(context: NativeCommandContext(collection: collection, host: .main, layout: layout)) }
        }
        // The next session's card pages, beneath everything and never seen (R1813, N16.8).
        .background {
            if let collection { ReviewBackgroundCardHost(collection: collection) }
        }
        #if os(macOS)
        // Hide only the presenting shell; sheets and alerts own their AX tree.
        .accessibilityHidden(launchSheet || launchAlert || linkRefusal != nil || hasModalSheet)
        .modifier(AddNoteWindowPresentation(collection: collection, enabled: features.nativeMacWorkspace))
        .background(AddNoteWindowGuard(editNote: collection?.editNoteFlow))
        // Here, not in the status button: review mounts that button only while sync needs the person (N16.2).
        .onChange(of: collection?.syncPresentation.settingsRequest) { _, request in
            if request != nil, collection?.sync.providerState?.selection == .meguri { openSettings() }
        }
        #endif
        #if os(iOS)
        .modifier(IOSUITransitionDiagnostics(section: navigation.section))
        .onPreferenceChange(DeckNameBesideListKey.self) { deckNameBesideList = $0 }
        .onPreferenceChange(BrowseBesideNoteKey.self) { browseBesideNote = $0 }
        #endif
        .modifier(FileIntakeDrop(collection: collection))
        #if os(iOS)
        .modifier(DeckPreviewCover(collection: collection, features: features, configuration: configuration))
        #endif
        .modifier(PresentationHost(
            navigation: navigation, features: features, configuration: configuration,
            isActive: !(layout == .compact && navigation.review != nil),
            deckNameBesideList: layout == .compact && deckNameBesideList,
            browseBesideNote: layout == .compact && browseBesideNote
        ))
        .environment(\.shellLayout, layout)
        .sheet(isPresented: $launchSheet) {
            launchContent
                #if os(macOS)
                .accessibilityHidden(false)
                #endif
        }
        .alert(configuration.initialPresentation?.alertTitle ?? "", isPresented: $launchAlert) {
            configuration.initialPresentation?.alertActions
        } message: {
            Text(configuration.initialPresentation?.alertMessage ?? "")
        }
        .alert(Text("Can’t Open Link"), isPresented: Binding(get: { linkRefusal != nil }, set: { if !$0 { linkRefusal = nil } })) {
            Button("OK") {}
        } message: {
            linkRefusal.map(Self.message)
        }
        #if os(iOS)
        .onOpenURL(perform: receive)
        #elseif os(macOS)
        .onChange(of: AppDelegate.openURLs.revision) { _, _ in
            receivePendingURLs()
        }
        #endif
        .onAppear {
            navigation.adoptLaunchLayout(layout)
            collection?.syncPresentation.showStatusForCommands = layout == .sidebar
            collection?.setSceneActive(scenePhase == .active)
            updateReviewObscuration()
            #if os(macOS)
            collection?.setApplicationActive(NSApp.isActive && !NSApp.isHidden)
            #endif
            #if os(macOS)
            AppDelegate.openMainWindow = { [openWindow] in openWindow(id: WindowMetrics.mainWindowID) }
            collection?.browse.cardWindow.openWorkspace = { [openWindow] in openWindow(id: WindowMetrics.mainWindowID) }
            // W17: Edit Template's own window, opened or brought forward on each request.
            collection?.templateEditor.present = { [openWindow] in openWindow(id: TemplateEditorWindow.id) }
            // A Deck Preview's import sheet or file picker moving to the main window (D6, D7).
            collection?.deckPreviews.openMainWindow = { [openWindow] in openWindow(id: WindowMetrics.mainWindowID) }
            collection?.deckPreviews.openPreviewWindow = { [openWindow] id in
                openWindow(id: DeckPreviewWindow.id, value: id)
            }
            receivePendingURLs()
            #endif
        }
        .onChange(of: navigation.uiState) { _, state in
            uiStateStore.save(state)
        }
        #if os(macOS)
        .task {
            guard configuration.initialPresentation?.style == .alert else { return }
            await NSApplication.shared.untilUnhidden()
            launchAlert = true
        }
        .frame(minWidth: WindowMetrics.minimum.width, minHeight: WindowMetrics.minimum.height)
        #endif
        .task { await collection?.start() }
        // A section that reads the collection leaves with it (first run, N18.3): Today shows the welcome.
        .onChange(of: features.sectionShown(navigation.section), initial: true) { _, shown in
            // After this update: a selection changed during it can be lost.
            if !shown { Task { @MainActor in if !features.sectionShown(navigation.section) { navigation.select(.section(.home)) } } }
        }
        .onChange(of: scenePhase, initial: true) { _, phase in
            if collection?.updateSceneActivity(collectionSceneID, active: phase == .active, background: phase == .background) == true {
                backgroundCollection()
            }
        }
        .onDisappear {
            if collection?.removeSceneActivity(collectionSceneID) == true { backgroundCollection() }
        }
        .onChange(of: navigation.sheet) { _, sheet in
            updateReviewObscuration()
            collection?.entry.presentationChanged()
            collection?.deckImport.presentationChanged()
        }
        .onChange(of: launchSheet) { _, _ in updateReviewObscuration() }
        .onChange(of: launchAlert) { _, _ in updateReviewObscuration() }
        .onChange(of: linkRefusal != nil) { _, _ in updateReviewObscuration() }
        .onChange(of: navigation.review?.id) { _, _ in collection?.navigationChanged() }
        .onChange(of: layout) { _, layout in collection?.syncPresentation.showStatusForCommands = layout == .sidebar }
        #if os(iOS)
        .onChange(of: sizeClass) { _, _ in
            // The toolbar host itself can be replaced by the layout switch.
            collection?.syncPresentation.cancelStatusHandoff()
            collection?.syncPresentation.statusPresented = false
        }
        #endif
        .onChange(of: collection?.syncPresentation.statusOwnsInput) { _, _ in updateReviewObscuration() }
        .onKeyPress("y", phases: .down) { _ in
            guard let collection, SyncKeyboardOwnership.admits(collection),
                  collection.requestSyncNow(source: .key, showStatus: layout == .sidebar) else { return .ignored }
            return .handled
        }
        .modifier(ReviewLifecycle(collection: collection))
        .modifier(AddNoteRequestFeedback(collection: collection))
        .modifier(StudyRefusalFeedback(collection: collection))
        .modifier(DeckDeletionFeedback(collection: collection))
        .modifier(LaunchEnvironment(configuration: configuration))
    }

    private func backgroundCollection() {
        #if os(iOS)
        ReviewBackgroundLease.begin(collection)
        #else
        collection?.setForeground(false)
        #endif
    }

    private var hasModalSheet: Bool {
        #if os(macOS)
        if features.nativeMacWorkspace, case .add = navigation.sheet { return false }
        #endif
        return navigation.sheet != nil
    }

    private func updateReviewObscuration() {
        collection?.setReviewObscured(navigation.sheet != nil || launchSheet || launchAlert || linkRefusal != nil
            || collection?.syncPresentation.statusOwnsInput == true)
    }

    /// A launch route's screen, shown in place of the shell.
    private var launchScreen: AnyView? {
        configuration.initialPresentation?.style == .screen ? configuration.initialPresentation?.content : nil
    }

    @ViewBuilder private var launchContent: some View {
        if let content = configuration.initialPresentation?.content {
            // A Mac sheet takes its locale from its own window, not from the
            // presenter, so presented content gets the launch values again.
            content
                .modifier(LaunchEnvironment(configuration: configuration))
        }
    }

    #if os(macOS)
    private func receivePendingURLs() {
        for url in AppDelegate.openURLs.drain() { receive(url) }
    }
    #endif

    private func receive(_ url: URL) {
        // K1: a file opened with Meguri (Finder, the Dock, Open in Meguri) goes to the intake.
        if url.isFileURL {
            collection?.intake.receive([url], host: .main, opened: true, release: FileIntakeInbox.release(url))
            return
        }
        Task { await open(url) }
    }

    /// Opens a `meguri://` link; a refused one is explained in a short alert
    /// (U153 turns it into a status message).
    private func open(_ url: URL) async {
        guard case let .refused(refusal) = await DeepLinkRouter.open(url, in: navigation,
            browseAvailable: features.availableSections.contains(.browse), deckExists: features.deckExists) else { return }
        #if os(macOS)
        // An alert while the app is hidden closes its window (app/AGENTS.md).
        await NSApplication.shared.untilUnhidden()
        #endif
        linkRefusal = refusal
    }

    private static func message(_ refusal: DeepLinkRefusal) -> Text {
        switch refusal {
        case .unknownLink: Text("Meguri doesn’t know this link.")
        case let .missingDeck(deck): Text("No deck has the ID \(String(deck.rawValue)).")
        case .browseUnavailable: Text("Browse isn’t available on this device yet.")
        }
    }
}

/// The launch clock, time zone and locale in the environment.
struct LaunchEnvironment: ViewModifier {
    let configuration: LaunchConfiguration

    func body(content: Content) -> some View {
        content
            .environment(\.appClock, configuration.clock)
            .environment(\.timeZone, configuration.timeZone ?? .autoupdatingCurrent)
            .environment(\.locale, configuration.locale ?? .autoupdatingCurrent)
    }
}
