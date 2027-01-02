import AppModel
import CoreBridge
import DesignSystem
import SwiftUI

/// Synthetic Sync section examples for routes and previews: the production
/// views over an inert coordinator. No collection, account or server exists.
public enum SyncSettingsPreview {
    public enum Page: Equatable, Sendable {
        case settings, troubleshooting, statusPopover
        /// N15.3's sheet at one of its moments.
        case keepCollection(ChoiceExample)
        /// N23's panel as a person sees it. Mac: drawn at the popover's size under
        /// the toolbar button, since a window capture does not include the
        /// popover's own window. Touch: the real popover (the sheet at compact width).
        case statusPanel
        /// Settings as the tab layout shows it; held wide, the sections are a list beside the section (N15.1).
        case settingsInTabLayout
    }

    @MainActor public static func screen(_ state: SyncCoordinator.RenderState, page: Page = .settings,
                                         serviceSwitch: SyncCoordinator.RenderServiceSwitch? = nil,
                                         configuration: LaunchConfiguration = .init()) -> some View {
        SyncSettingsPreviewScreen(collection: ReviewCollection(configuration: configuration, navigation: AppNavigation(),
            sync: .renderFixture(state, clock: configuration.clock, serviceSwitch: serviceSwitch)), page: page)
    }

    /// Invented moments of N15.3's sheet; no core decided or compared them.
    public enum ChoiceExample: String, CaseIterable, Sendable {
        case both, versions, deviceAhead, same, reading, counts, uploadOnly, sending, done, stopped
    }

    /// The service change confirmation's examples (T21.1): the old service's
    /// state, the new value, and invented facts about unsent work.
    public enum ServiceSwitchExample: String, CaseIterable, Sendable {
        case meguriOffUnknown, meguriOffKnown
        public var state: SyncCoordinator.RenderState {
            .meguriConnected
        }
        public var request: SyncCoordinator.RenderServiceSwitch {
            switch self {
            case .meguriOffUnknown: .init(destination: "localOnly", facts: .init(changes: .unknown))
            // Pending work without a count (Meguri Sync's round gives none) and a known media count.
            case .meguriOffKnown: .init(destination: "localOnly", facts: .init(changes: .some, heldBack: 0, media: 3))
            }
        }
    }
}

private struct SyncSettingsPreviewScreen: View {
    @State var collection: ReviewCollection
    let page: SyncSettingsPreview.Page
    var body: some View {
        switch page {
        case .settings:
            NavigationStack { SettingsView(collection: collection) }
        case .settingsInTabLayout:
            #if os(macOS)
            NavigationStack { SettingsView(collection: collection) }
                .environment(\.shellLayout, .compact)
            #else
            // As the shell shows the Settings tab on the opened Duo held wide.
            NavigationSplitView(columnVisibility: .constant(.doubleColumn)) {
                SettingsSectionList(collection: collection)
                    .toolbar(removing: .sidebarToggle)
            } detail: {
                NavigationStack { SettingsSectionDetail(collection: collection) }
            }
            .navigationSplitViewStyle(.balanced)
            .environment(\.shellLayout, .compact)
            #endif
        case .troubleshooting:
            NavigationStack { SyncTroubleshootingPage(collection: collection) }
        case .keepCollection(let example):
            // Presented as the sheet it is, over a page.
            NavigationStack { SettingsView(collection: collection) }
                .sheet(isPresented: .constant(true)) { Self.choice(example, collection) }
        case .statusPanel:
            #if os(macOS)
            // As a person sees it: the popover's size, under the toolbar button
            // that opens it, over the window. Only its own window is left out:
            // a Mac window capture does not include a popover's window.
            NavigationStack {
                Color.clear
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .overlay(alignment: .topTrailing) {
                        SyncStatusPanel(collection: collection, showSettings: { _ in }, compare: {})
                            .padding()
                            .frame(width: ContentWidth.primaryAction)
                            .fixedSize(horizontal: false, vertical: true)
                            .floatingChrome(in: Radius.rounded(Radius.large))
                            .accessibilityElement(children: .contain)
                            .accessibilityIdentifier("sync.status.popover")
                            .padding(.trailing, Spacing.small)
                    }
                    .toolbar { ToolbarItem(placement: .primaryAction) { SyncStatusButton(collection: collection) } }
            }
            #else
            // Touch captures include the popover (the sheet at compact width): the real one.
            statusPopover
            #endif
        case .statusPopover:
            statusPopover
        }
    }
    /// The status button in the toolbar, its popover (the sheet at compact width) open.
    private var statusPopover: some View {
        NavigationStack {
            Form {}
                .formStyle(.grouped)
                .toolbar { ToolbarItem(placement: .primaryAction) { SyncStatusButton(collection: collection) } }
                .task { collection.syncPresentation.statusPresented = true }
        }
    }
    private static func choice(_ example: SyncSettingsPreview.ChoiceExample, _ collection: ReviewCollection) -> some View {
        let now = Int64(collection.configuration.clock.now().timeIntervalSince1970 * 1_000), day: Int64 = 86_400_000
        let studied = MeguriSetupDifference(reviews: 412, firstReviewMs: now - 19 * day,
            notesAdded: .init(notes: 26, decks: [.init(name: "Japanese", notes: 26)]))
        let edited = MeguriSetupDifference(notesEdited: .init(notes: 5, decks: [.init(name: "Spanish", notes: 4), .init(name: "German", notes: 1)]),
            noteTypes: .init(count: 1, first: "Country"))
        let state: MeguriSetupComparisonState = switch example {
        case .both: .ready(.init(device: studied, server: edited,
            deviceLatestActivityMs: now - 240_000, serverLatestActivityMs: now - day))
        case .versions: .ready(.init(device: .init(), server: .init(),
            versions: .init(notes: .init(notes: 27, decks: [.init(name: "Languages", notes: 27)]),
                            noteTypes: .init(count: 1, first: "Phrase")), laterVersion: .server,
            deviceLatestActivityMs: now - day, serverLatestActivityMs: now - 240_000))
        case .deviceAhead: .ready(.init(device: studied, server: .init(),
            deviceLatestActivityMs: now - 240_000, serverLatestActivityMs: now - day))
        case .reading: .reading
        case .counts: .unavailable
        case .same, .uploadOnly, .sending, .done, .stopped: .ready(.init(device: .init(), server: .init(),
            deviceLatestActivityMs: now - 240_000, serverLatestActivityMs: now - 240_000))
        }
        let phase: MeguriCollectionChoice.Phase = switch example {
        case .sending: .transferring
        case .done: .done
        case .stopped: .stopped
        default: .choosing
        }
        let facts: MeguriSetupFacts
        if example == .versions {
            // Same identities and totals, with differing versions only.
            let side = MeguriSetupSide(notes: 27, cards: 27, reviews: 80, mediaFiles: 0,
                lastChangeMs: nil, lastReviewMs: now - 2 * day)
            facts = .init(row: .ask, device: side, server: side, unsent: true)
        } else if example == .same {
            let side = MeguriSetupSide(notes: 1_204, cards: 2_318, reviews: 18_452, mediaFiles: 312,
                lastChangeMs: now - 240_000, lastReviewMs: now - 260_000)
            facts = .init(row: .ask, device: side, server: side, unsent: false)
        } else {
            facts = keepCollectionFacts(collection, row: example == .uploadOnly ? .askUploadOnly : .ask)
        }
        return MeguriChoiceSheet(collection: collection, choice: .init(host: .main, phase: phase, facts: facts,
            keeps: phase == .transferring || phase == .done ? .keepDevice : nil), fixture: state)
    }
    /// Invented counts for both sides (MP6.3 row 4); no core decided them.
    private static func keepCollectionFacts(_ collection: ReviewCollection, row: MeguriSetupRow) -> MeguriSetupFacts {
        let now = Int64(collection.configuration.clock.now().timeIntervalSince1970 * 1_000)
        return .init(row: row,
            device: .init(notes: 1_224, cards: 2_332, reviews: 18_532, mediaFiles: 312, lastChangeMs: now - 240_000, lastReviewMs: now - 260_000),
            server: row == .askUploadOnly ? nil : .init(notes: 1_198, cards: 2_306, reviews: 18_120, mediaFiles: nil, lastChangeMs: nil, lastReviewMs: now - 86_460_000),
            unsent: true)
    }
}

#Preview("Meguri Sync connected") { SyncSettingsPreview.screen(.meguriConnected) }
#Preview("Troubleshooting") { SyncSettingsPreview.screen(.meguriRoundFailed, page: .troubleshooting) }

#Preview("Different versions") { SyncSettingsPreview.screen(.meguriNeedsYou, page: .keepCollection(.versions)) }
