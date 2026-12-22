import AppModel
import DesignSystem
import SwiftUI
#if os(macOS)
import AppKit
import Home
#endif

/// The sidebar (R17): Home, Browse, Stats, Note Types and Settings, then the
/// "Decks" group with the collection's deck tree. One selection covers both
/// groups: a section row shows that section, a deck row its page.
struct SidebarView: View {
    let navigation: AppNavigation
    let features: ShellFeatures

    var body: some View {
        content
            #if os(macOS)
            .background(MacSidebarSelectionHandoff(navigation: navigation))
            // H12: keep Return available across both sidebars while a row's display
            // handoff is pending. Committed Browse keeps its filter Return path.
            // A row's click leaves focus with its button, so the window monitors the key;
            // text input, sheets, review, shortcut modifiers and repeats keep their keys.
            .background(ReturnKeyStudyMonitor(
                allowed: { (navigation.review == nil, navigation.sheet == nil, !textInputHasFocus, navigation.homeActivityDayPinned) },
                act: studyOnReturn))
            #endif
            .sidebarColumnChrome()
            .navigationTitle(Text(verbatim: "Meguri"))
            #if !os(macOS)
            // N14.9: the column keeps its name for accessibility; the bar does not draw it.
            .toolbar(removing: .title)
            #endif
    }

    @ViewBuilder
    private var content: some View {
        if navigation.pendingDeckPage == nil, navigation.section == .browse, let browseSidebar = features.browseSidebar {
            // N21.1: with Browse selected, the filters take the decks' place.
            browseSidebar(navigation, AnyView(sectionRows(nativePress: true) { BrowseSidebarTag.section($0) }))
        } else {
            // N20.1: the deck search's field tops the sidebar; its results replace this list.
            features.sidebarSearch(AnyView(list))
        }
    }

    /// The section rows at the top (N21.1: Today and Browse, each with its
    /// symbol), each tagged for the list it is in.
    /// `nativePress`: Browse's list, whose own selection follows the route only
    /// (`MacSidebarNativePress`).
    private func sectionRows<Tag: Hashable>(nativePress: Bool = false, tag: @escaping (AppSection) -> Tag) -> some View {
        ForEach(features.availableSections.filter(features.sectionShown), id: \.self) { section in
            Button {
                navigation.selectFromSidebar(.section(section))
                #if os(macOS)
                // Browse's own row is selected there already.
                if nativePress, section != .browse, navigation.sidebarInteractionPending {
                    MacSidebarNativePress.selectPressedRow()
                }
                #endif
            } label: {
                Label {
                    // Rows grow with the text size rather than cut it.
                    Text(homeTitle(section))
                        .fixedSize(horizontal: false, vertical: true)
                } icon: {
                    // The title names the row; the symbol is decoration.
                    Image(systemName: homeSymbol(section))
                        .accessibilityHidden(true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            #if os(macOS)
            // A source list selects on mouse-down, not on release.
            .buttonStyle(SidebarRowPressStyle())
            #else
            .buttonStyle(.plain)
            #endif
            .accessibilityIdentifier("shell.root.sidebar.\(section.rawValue)")
            #if os(macOS)
            .modifier(SidebarSelectedTrait(navigation: navigation, item: .section(section)))
            #else
            .accessibilityAddTraits(navigation.displayedSidebarSelection == .section(section) ? .isSelected : [])
            #endif
            .tag(tag(section))
        }
    }

    private var list: some View {
        List(selection: Binding<SidebarItem?>(get: { navigation.displayedSidebarSelection }, set: { item in
            if let item { navigation.selectFromSidebar(item) }
        })) {
            Section {
                sectionRows { SidebarItem.section($0) }
            }
            if features.nativeMacWorkspace {
                // N14.6: a system section label under Today.
                Section {
                    features.sidebarDecks(navigation)
                } header: {
                    Text("Decks")
                        .accessibilityIdentifier("shell.root.sidebarDecks")
                }
            } else {
                Section {
                    features.sidebarDecks(navigation)
                } header: {
                    // The system's header grey falls short of 4.5:1 on the sidebar.
                    Text("Decks")
                        .foregroundStyle(.token(.textSecondary))
                        .accessibilityIdentifier("shell.root.sidebarDecks")
                }
            }
        }
        #if !os(macOS)
        // H12: with the list focused (a hardware keyboard), Return or S starts the selected
        // deck's review, or Today's Study on the Today row; once per press, never on a key's
        // repeat, and never while a text input (the deck search field) has focus (R197).
        .onKeyPress(keys: [.return, KeyEquivalent("s")], phases: .down) { press in
            guard press.modifiers.isEmpty, !textInputHasFocus,
                  features.sidebarStudy(navigation.sidebarSelection) else { return .ignored }
            return .handled
        }
        #endif
    }

    #if os(macOS)
    /// Take the key now, then use the existing Study path after this row commits.
    func studyOnReturn() -> Bool {
        guard navigation.sidebarInteractionPending else {
            guard navigation.section != .browse else { return false }
            return features.sidebarStudy(navigation.sidebarSelection)
        }
        let item = navigation.displayedSidebarSelection
        switch item {
        case .deck, .section(.home):
            navigation.afterMacSidebarSelection { _ = features.sidebarStudy(item) }
            return true
        case .section: return false
        }
    }
    #endif

    private var textInputHasFocus: Bool {
        #if os(macOS)
        NSApp.keyWindow?.firstResponder is NSText
        #else
        TextInputFocus.shared.editing
        #endif
    }

    /// N14.1: with a collection, the first row is Today on every sidebar layout.
    private func homeTitle(_ section: AppSection) -> LocalizedStringResource {
        guard section == .home else { return section.title }
        return features.todayRoot ? "Today" : section.title
    }

    private func homeSymbol(_ section: AppSection) -> String {
        guard section == .home else { return section.systemImage }
        // N21.1: Today's system symbol, as Browse has its own.
        return features.todayRoot ? "calendar" : section.systemImage
    }
}

#if os(macOS)
/// H12: Return in the main window's sidebar layout, through a local key monitor that
/// lives as long as the sidebar. `act` returns whether it used the key.
private struct ReturnKeyStudyMonitor: View {
    /// Read when the key arrives.
    let allowed: @MainActor () -> (noReview: Bool, noSheet: Bool, noTextInput: Bool, homeActivityDayPinned: Bool)
    let act: @MainActor () -> Bool
    @State private var monitor: Any?
    var body: some View {
        Color.clear
            .onAppear {
                guard monitor == nil else { return }
                monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                    let used = MainActor.assumeIsolated { () -> Bool in
                        let state = allowed()
                        guard SidebarReturnKey.acts(keyCode: event.keyCode, isRepeat: event.isARepeat,
                                modifiers: event.modifierFlags.intersection(.deviceIndependentFlagsMask),
                                inMainWindow: event.window != nil && event.window === NSApp.mainWindow,
                                windowSheet: event.window?.attachedSheet != nil, appSheet: !state.noSheet,
                                review: !state.noReview, textInput: !state.noTextInput,
                                homeActivityDayPinned: state.homeActivityDayPinned) else { return false }
                        return act()
                    }
                    return used ? nil : event
                }
            }
            .onDisappear {
                if let monitor { NSEvent.removeMonitor(monitor) }
                monitor = nil
            }
    }
}
#endif

