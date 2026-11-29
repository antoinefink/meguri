#if os(iOS)
import AppModel
import Browse
import DesignSystem
import Settings
import SwiftUI

/// The tab layout (R3, R18, R19, R23), at compact width: Decks, Statistics,
/// Browse and Settings (N25.1), each with its own `NavigationStack`. A review covers
/// the whole screen, tab bar included, for the whole session. Every piece of
/// state lives in `AppNavigation`, so the sidebar layout can take over at
/// any moment (R5).
struct CompactRootView: View {
    let navigation: AppNavigation
    let features: ShellFeatures
    let configuration: LaunchConfiguration
    let hasDecks: Bool
    /// Whether Decks shows the list beside the deck at regular width. N18.3: with no
    /// collection the welcome takes the whole width instead. Nil while the collection is
    /// still opening: the layout last shown stays, and a launch starts on the stack, so
    /// no split shows for a moment before a welcome.
    var besideDetail: Bool? = true
    @State private var lastBesideDetail = false
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @State private var isUpright = false
    /// The fold across the opened Duo's Browse, when there is one.
    @State private var browseFold: ClosedRange<CGFloat>?

    var body: some View {
        // The setter also runs when the selected tab is tapped again: that
        // pops its stack, then scrolls its root to the top (R19).
        TabView(selection: Binding(get: { navigation.compactTab }, set: { navigation.selectTab($0) })) {
            ForEach(tabs, id: \.self) { tab in
                Tab(value: tab) {
                    stack(tab)
                } label: {
                    Label { Text(tab.title) } icon: { Image(systemName: tab.systemImage) }
                }
                // The tab bar button's own (R1964): without it the button
                // takes its symbol's name, which its image has too. SwiftUI
                // sets it a moment after launch.
                .accessibilityIdentifier("shell.root.tab.\(tab.rawValue)")
            }
        }
        .onGeometryChange(for: Bool.self) { $0.size.height > $0.size.width } action: { heldTall in
            // The rotation animates the screen itself: the layouts it switches (Decks' split
            // view or stack, Browse's note page beside the list or pushed) follow without a push.
            withTransaction(\.disablesAnimations, true) { isUpright = heldTall }
        }
        .onChange(of: isUpright) { previous, current in
            IOSUITransitionDiagnostics.compactRootOrientationChanged(from: previous, to: current)
        }
        // N23.1: the status panel's sheet opens at its measured height; the panel is
        // measured here, out of sight, not in the toolbar item (N23.6).
        .background { features.syncPanelMeasure?() }
        .onChange(of: besideDetail, initial: true) { _, known in
            if let known { lastBesideDetail = known }
        }
        // N20.3: beside the list the naming form takes the detail half, not a sheet.
        .preference(key: DeckNameBesideListKey.self, value: listBesideDetail)
        // N21.7: a sheet over Browse sizes itself for the Duo as held now (the filter picker).
        .preference(key: BrowseBesideNoteKey.self, value: navigation.compactTab == .browse && browseBesideNote)
        .fullScreenCover(item: Binding(get: { navigation.review }, set: { if $0 == nil { navigation.endReview() } })) { review in
            features.review(review, navigation)
                .modifier(LaunchEnvironment(configuration: configuration))
                // Sheets over the review (Add, R90) present from the cover.
                .modifier(PresentationHost(navigation: navigation, features: features, configuration: configuration, isActive: true))
        }
    }

    /// The tab bar's tabs, in N25.1's order (Decks, Statistics, Browse, Settings): those of the
    /// sections this device offers, and of those only the ones shown now. With no collection
    /// (first run, N18.3) Statistics, like Browse, reads none, so its tab is not offered (S12.1);
    /// the shell then shows Decks.
    private var tabs: [CompactTab] {
        CompactTab.allCases.filter { features.availableSections.contains($0.section) && features.sectionShown($0.section) }
    }

    /// Unfolded and held wide, Decks shows the list beside the deck. Held tall the
    /// system would hide the list behind a toggle, so it keeps its stack (N13).
    /// The list beside the detail shows (N13.1, N14.10).
    private var listBesideDetail: Bool {
        navigation.compactTab == .decks && sizeClass == .regular && !isUpright && (besideDetail ?? lastBesideDetail)
    }

    /// Unfolded and held wide, Browse shows its list beside the note page (N21.7); held
    /// tall it keeps the iPhone's stack, as Decks does.
    private var browseBesideNote: Bool {
        sizeClass == .regular && !isUpright
    }

    /// Unfolded and held wide, Settings shows its sections beside the selected one (N15.1).
    /// A phone in landscape has a compact height and keeps the flat page.
    private var settingsBesideSection: Bool {
        sizeClass == .regular && verticalSizeClass == .regular && !isUpright
    }

    @ViewBuilder private func stack(_ tab: CompactTab) -> some View {
        if tab == .browse {
            features.browseTab(AnyView(browseStack))
        } else {
            tabStack(tab)
        }
    }

    /// Browse keeps one stack, and with it one list, however the Duo is held: turning it
    /// or opening it only adds or removes the note page beside the list. Two separate
    /// layouts rebuilt the whole list over the collection at every turn, even while
    /// another tab showed (the tab bar keeps a visited tab's screens).
    /// Opened 1 (Antoine, 2026-11-29): held wide, the held-tall Browse screen fills the
    /// leading half up to the fold and the note page the trailing half; nothing sits on
    /// the fold (R9). A split view's sidebar column stops well short of the fold, so this
    /// is two stacks.
    private var browseStack: some View {
        let beside = browseBesideNote
        return BrowseTabColumns(fold: browseFold) {
            NavigationStack(path: browsePath(besideNote: beside)) {
                SectionDestinationView(screen: .root(.browse), navigation: navigation, features: features)
                    .navigationDestination(for: Destination.self) { destination in
                        SectionDestinationView(screen: .init(destination), navigation: navigation, features: features)
                    }
            }
            .environment(\.browseBesideNote, beside)
            if beside {
                NavigationStack {
                    features.browseNote(navigation)
                }
                .environment(\.browseBesideNote, true)
            }
        }
        .onGeometryChange(for: ClosedRange<CGFloat>?.self) { FoldGeometry($0).acrossWidth } action: { browseFold = $0 }
    }

    /// The Browse stack's path: beside the note page the list's own stack, without the
    /// note page; in one column the tab's, the note page pushed over the list.
    private func browsePath(besideNote: Bool) -> Binding<[Destination]> {
        guard !besideNote else {
            // The stack outlives the switch from one column: a write-back of the path it showed
            // there must not push the note page over the list it now shows beside.
            return Binding(get: { navigation.path(.browse) }, set: { path in
                navigation.setPath(path.first == .browseNote ? Array(path.dropFirst()) : path, for: .browse)
            })
        }
        return compactPathBinding(.browse)
    }

    /// The Settings detail column's path. A section page pushed on the flat page is the
    /// list's selection here, so this stack leaves it out and keeps it for the flat page.
    /// As `compactPathBinding`, a write-back of a path it no longer shows is ignored.
    private func settingsDetailPath() -> Binding<[Destination]> {
        let displayedPath = navigation.compactPath(.settings)
        return Binding(get: {
            let path = navigation.compactPath(.settings)
            return SettingsSectionList.pushedSection(in: path) == nil ? path : Array(path.dropFirst())
        }, set: { rest in
            let path = navigation.compactPath(.settings)
            guard path == displayedPath else { return }
            navigation.setCompactPath(SettingsSectionList.pushedSection(in: path) == nil ? rest : [path[0]] + rest,
                                      for: .settings)
        })
    }

    /// A tab's stack path, ignoring SwiftUI's write-back of a path it no longer shows.
    private func compactPathBinding(_ tab: CompactTab) -> Binding<[Destination]> {
        let displayedPath = navigation.compactPath(tab)
        let pendingSelection = navigation.pendingDeckSelectionID
        return Binding(get: { navigation.compactPath(tab) }, set: { path in
            guard navigation.pendingDeckSelectionID == pendingSelection, navigation.compactPath(tab) == displayedPath else { return }
            navigation.setCompactPath(path, for: tab)
        })
    }

    @ViewBuilder private func tabStack(_ tab: CompactTab) -> some View {
        if tab == .settings, settingsBesideSection, let sections = features.settingsSections,
           let sectionDetail = features.settingsSectionDetail {
            // N15.1 and decisions.md (settings.root, 2026-11-29): the sections in the split
            // view's sidebar column, the system's sidebar list with its own selection; the
            // selected section in the detail column, whose stack its value links push on.
            NavigationSplitView(columnVisibility: .constant(.doubleColumn)) {
                sections()
                    .navigationSplitViewColumnWidth(min: 280, ideal: 320, max: 320)
                    .toolbar(removing: .sidebarToggle)
            } detail: {
                NavigationStack(path: settingsDetailPath()) {
                    sectionDetail()
                        .navigationDestination(for: Destination.self) { destination in
                            SectionDestinationView(screen: .init(destination), navigation: navigation, features: features)
                        }
                }
            }
            .navigationSplitViewStyle(.balanced)
        } else if tab == .decks, listBesideDetail {
            NavigationSplitView(columnVisibility: .constant(.doubleColumn)) {
                decksList
                    .navigationSplitViewColumnWidth(min: 280, ideal: 475, max: 475)
                    .toolbar(removing: .sidebarToggle)
            } detail: {
                deckDetail
            }
            .navigationSplitViewStyle(.balanced)
        } else {
            singleStack(tab)
        }
    }

    private var decksList: some View {
        NavigationStack {
            SectionDestinationView(screen: .root(.home), navigation: navigation, features: features)
        }
        // N23.6: the list's own trailing group carries the sync button first (Home).
        .environment(\.syncStatusItem, features.syncStatus?())
        // Today shows beside this list: the list does not repeat it (N14.1).
        .environment(\.todayBesideDeckList, true)
    }

    @ViewBuilder private var deckDetail: some View {
        if navigation.pendingDeckPage != nil {
            PendingDeckDetail(navigation: navigation, features: features)
        } else {
            let displayed = navigation.homeDeckPage
            NavigationStack(path: Binding(get: { navigation.path(.home) }, set: { path in
                guard navigation.pendingDeckPage == nil, navigation.homeDeckPage == displayed else { return }
                navigation.setPath(path, for: .home)
            })) {
                Group {
                    if showsDeckNameForm {
                        features.deckNameBesideList()
                    } else if let deck = navigation.homeDeckPage {
                        SectionDestinationView(screen: .deckPage(deck), navigation: navigation, features: features)
                    } else if hasDecks {
                        features.today(navigation)
                    }
                }
                .navigationDestination(for: Destination.self) { destination in
                    SectionDestinationView(screen: .init(destination), navigation: navigation, features: features)
                }
            }
            // A new deck starts from its own top, as a new sidebar selection does.
            .id(navigation.homeDeckPage)
            // Choosing another row in the list closes the form as Cancel does.
            .onChange(of: navigation.homeDeckPage) { _, _ in
                if showsDeckNameForm { features.cancelDeckName() }
            }
        }
    }

    private var showsDeckNameForm: Bool {
        guard case .deckName = navigation.sheet, navigation.sheetHost == .main else { return false }
        return true
    }

    private func singleStack(_ tab: CompactTab) -> some View {
        NavigationStack(path: compactPathBinding(tab)) {
            SectionDestinationView(screen: .root(tab.section), navigation: navigation, features: features)
                .navigationDestination(for: Destination.self) { destination in
                    SectionDestinationView(screen: .init(destination), navigation: navigation, features: features)
                }
        }
        // N23.6: every screen of the Decks stack (the list, a deck page, a subdeck's)
        // puts the sync button first in its own trailing group with search and Add, so
        // the system keeps it in that group: never a separate item, which it moved
        // to the bottom when the large title scrolled away. Statistics puts it first in
        // its trailing group too, before the Jump menu (N25.2, as on the iPad and the Mac).
        .environment(\.syncStatusItem, tab == .decks || tab == .stats ? features.syncStatus?() : nil)
    }
}

/// Browse's stack alone across the whole width, or with the note page's stack
/// beside it: then each in its column of `FoldAvoidingRow`, clear of the fold.
nonisolated private struct BrowseTabColumns: Layout {
    var fold: ClosedRange<CGFloat>?

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard subviews.count > 1 else { return subviews.first?.sizeThatFits(proposal) ?? .zero }
        return FoldAvoidingRow(fold: fold, spacing: 0).sizeThatFits(proposal: proposal, subviews: subviews, cache: &cache)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count > 1 else {
            subviews.first?.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(bounds.size))
            return
        }
        FoldAvoidingRow(fold: fold, spacing: 0).placeSubviews(in: bounds, proposal: proposal, subviews: subviews, cache: &cache)
    }
}

/// Whether the tab layout shows the deck list beside the detail, where the
/// naming form takes the detail half instead of a sheet (N20.3).
nonisolated struct DeckNameBesideListKey: PreferenceKey {
    static let defaultValue = false
    static func reduce(value: inout Bool, nextValue: () -> Bool) { value = value || nextValue() }
}

/// Whether Browse shows its list beside the note page (the opened Duo held
/// wide, N21.7), for the sheets the shell presents over it.
nonisolated struct BrowseBesideNoteKey: PreferenceKey {
    static let defaultValue = false
    static func reduce(value: inout Bool, nextValue: () -> Bool) { value = value || nextValue() }
}
#endif
