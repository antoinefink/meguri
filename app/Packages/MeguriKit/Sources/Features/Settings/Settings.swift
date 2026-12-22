import AppModel
import CoreBridge
import DesignSystem
import SwiftUI

/// N15.1: Settings is one flat page, a grouped form with Sync then Collection.
/// Where there is room beside it (an unfolded iPhone held wide), the shell shows
/// `SettingsSectionList` beside `SettingsSectionDetail` instead, as in the
/// system's Settings.
public struct SettingsView: View {
    private let collection: ReviewCollection
    #if !os(macOS)
    @Environment(\.shellLayout) private var shellLayout
    @AppStorage("settings.selectedSection") private var selectedSection = "accountSync"
    #endif
    /// Held above the layout switch, so turning the Duo keeps what was typed.
    private var draft: MeguriSignInDraft { collection.navigation.featureState { MeguriSignInDraft() } }
    public init(collection: ReviewCollection) { self.collection = collection }
    public var body: some View {
        flat
            .navigationTitle(Text("Settings", bundle: .module))
            #if !os(macOS)
            // As the Decks tab's root (N14.8).
            .toolbarTitleDisplayMode(shellLayout == .compact ? .inlineLarge : .automatic)
            #endif
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("settings.root.content")
            .onAppear { draft.pageAppeared() }
            .onDisappear { draft.pageDisappeared() }
            #if !os(macOS)
            .onAppear { SettingsSectionList.consumeSyncRequest(collection) { selectedSection = $0 } }
            .onChange(of: collection.syncPresentation.settingsRequest) { _, _ in
                SettingsSectionList.consumeSyncRequest(collection) { selectedSection = $0 }
            }
            #endif
    }
    private var flat: some View {
        Form {
            SyncSettingsSections(collection: collection, draft: draft)
            SettingsCollectionFilesSection(collection: collection)
            Section {
                NavigationLink(value: Destination.settingsPage(.backups)) { SettingsPageLabel(page: .backups) }
                    .accessibilityIdentifier("settings.backups.open")
            }
            if SettingsPage.showsAnkiServer {
                // The hidden legacy interface keeps its pages for its own suites.
                Section {
                    NavigationLink(value: Destination.settingsPage(.collection)) {
                        Text("Server Transfers", bundle: .module)
                    }
                    .accessibilityIdentifier("settings.root.collection")
                    NavigationLink(value: Destination.settingsPage(.ankiServer)) {
                        SettingsPageLabel(page: .ankiServer)
                    }
                    .accessibilityIdentifier("settings.root.ankiServer")
                }
            }
        }
        .formStyle(.grouped)
    }
}

#if !os(macOS)
/// The opened Duo held wide (decisions.md, settings.root, 2026-11-29): Settings'
/// sections in the shell's split view sidebar column. The system's sidebar list
/// with its own rounded selection, which iOS draws only in that column, and each
/// section's symbol in a Settings-app icon tile.
public struct SettingsSectionList: View {
    private let collection: ReviewCollection
    @AppStorage("settings.selectedSection") private var selectedSection = "accountSync"
    public init(collection: ReviewCollection) { self.collection = collection }
    public var body: some View {
        List(selection: Binding<String?>(get: { SettingsSectionDetail.section(selectedSection) },
                                         set: { if let value = $0 { select(value) } })) {
            ForEach([SettingsPage.accountSync, .collection, .backups], id: \.self) { page in
                SettingsPageLabel(page: page, tiled: true)
                    .tag(page.rawValue)
                    .accessibilityIdentifier(page.rowIdentifier)
            }
        }
        .listStyle(.sidebar)
        .navigationTitle(Text("Settings", bundle: .module))
        // The large leading title, as the flat page and the Decks list beside a deck (N14.8).
        .toolbarTitleDisplayMode(.inlineLarge)
        .accessibilityIdentifier("settings.root.content")
        .onAppear {
            adoptPushedSection()
            Self.consumeSyncRequest(collection) { select($0) }
        }
        .onChange(of: collection.syncPresentation.settingsRequest) { _, _ in
            Self.consumeSyncRequest(collection) { select($0) }
        }
    }
    /// A section chosen in the list shows from its own root, as in the system's
    /// Settings: a page pushed in the detail column goes.
    private func select(_ value: String) {
        selectedSection = value
        collection.navigation.setCompactPath([], for: .settings)
    }
    /// Turned wide with a section's page pushed on the flat page (Backups): the list
    /// selects that section, which the detail column shows at its root. The path keeps
    /// the page (the shell's detail stack leaves it out), so turning tall again shows it.
    private func adoptPushedSection() {
        if let page = Self.pushedSection(in: collection.navigation.compactPath(.settings)) {
            selectedSection = page.rawValue
        }
    }
    /// The section page at the bottom of the Settings path, pushed on the flat page.
    public static func pushedSection(in path: [Destination]) -> SettingsPage? {
        guard case let .settingsPage(page)? = path.first, [.accountSync, .collection, .backups].contains(page) else { return nil }
        return page
    }
    /// A request to show the Sync section selects it where sections are a list.
    static func consumeSyncRequest(_ collection: ReviewCollection, select: (String) -> Void) {
        guard collection.syncPresentation.settingsRequest != nil else { return }
        let page = collection.syncPresentation.settingsPage
        collection.syncPresentation.settingsPage = .accountSync
        collection.syncPresentation.settingsRequest = nil
        select(page.rawValue)
    }
}

/// The section selected in `SettingsSectionList`, at the root of the detail
/// column's stack: its value links push there (AppNavigation's Settings path).
public struct SettingsSectionDetail: View {
    private let collection: ReviewCollection
    @AppStorage("settings.selectedSection") private var selectedSection = "accountSync"
    /// The flat page's draft, held above the layout switch (`SettingsView`).
    private var draft: MeguriSignInDraft { collection.navigation.featureState { MeguriSignInDraft() } }
    public init(collection: ReviewCollection) { self.collection = collection }
    public var body: some View {
        Group {
            switch Self.section(selectedSection) {
            case "backups": BackupsView(collection: collection)
            case "collection": Form { SettingsCollectionFilesSection(collection: collection) }.formStyle(.grouped)
            default: Form { SyncSettingsSections(collection: collection, draft: draft) }.formStyle(.grouped)
            }
        }
        .onAppear { draft.pageAppeared() }
        .onDisappear { draft.pageDisappeared() }
    }
    static func section(_ stored: String) -> String {
        ["collection", "backups"].contains(stored) ? stored : "accountSync"
    }
}
#endif

struct SettingsPageLabel: View {
    let page: SettingsPage
    /// The section list beside the selected section on the opened Duo draws each
    /// symbol in its coloured tile, as the system's Settings does.
    var tiled = false
    var body: some View {
        if tiled {
            // Not a Label: a sidebar draws a Label's icon with vibrancy, which in dark
            // mode lightens the tile's colour. One element: the row reads its name.
            HStack {
                SettingsIconTile(systemImage: symbol, color: tint)
                title
            }
            .accessibilityElement(children: .combine)
        } else {
            Label { title } icon: { Image(systemName: symbol) }
        }
    }
    private var title: Text {
        switch page {
        case .accountSync: Text(SyncText.value("sync.settings.sync.section"))
        case .backups: Text("Backups", bundle: .module)
        case .collection: Text("Collection", bundle: .module)
        case .integrations: Text("Integrations")
        case .ankiServer: Text("Anki Server", bundle: .module)
        }
    }
    private var symbol: String {
        switch page {
        case .accountSync: "arrow.trianglehead.2.clockwise.rotate.90"
        case .backups: "clock.arrow.circlepath"
        case .collection: "rectangle.stack"
        case .integrations: "puzzlepiece.extension"
        case .ankiServer: "network"
        }
    }
    /// Each section's tile colour, from the system palette.
    private var tint: Color {
        switch page {
        case .accountSync: .green
        case .collection: .orange
        case .backups, .ankiServer: .gray
        case .integrations: .blue
        }
    }
}

/// A Settings-app icon tile: the white symbol on a rounded square of the section's
/// colour. Its side follows the body text size, so the tile grows with Dynamic Type.
struct SettingsIconTile: View {
    let systemImage: String
    let color: Color
    @ScaledMetric(relativeTo: .body) private var side = 29
    var body: some View {
        Image(systemName: systemImage)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.white)
            .frame(width: side, height: side)
            .background(color, in: .rect(cornerRadius: side * 0.24, style: .continuous))
            // A sidebar's material blends its content vibrantly, which in dark mode
            // lightens the tile; the system's Settings keeps its tiles' colours.
            .environment(\.backgroundMaterial, nil)
            .accessibilityHidden(true)
    }
}

public struct SettingsPageView: View {
    let collection: ReviewCollection
    let page: SettingsPage
    public init(collection: ReviewCollection, page: SettingsPage) { self.collection = collection; self.page = page }
    public var body: some View {
        if page == .accountSync { AccountSyncView(collection: collection) }
        else if page == .backups { BackupsView(collection: collection) }
        else {
            Form {
                if page == .collection {
                    SettingsCollectionFilesSection(collection: collection)
                    if SettingsPage.showsAnkiServer {
                        ManualTransferSections(model: collection.manualTransfers, area: .transfers)
                    }
                } else {
                    ManualTransferSections(model: collection.manualTransfers, area: .connection)
                    Section {
                        DisclosureGroup {
                            ConnectionMetadata(model: collection.manualTransfers)
                            ManualTransferSections(model: collection.manualTransfers, area: .history, inlineHistory: true)
                        } label: { Text("Connection details", bundle: .module) }
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle(Text(page == .collection ? "Collection" : "Anki Server", bundle: .module))
            .manualTransferPresentation(model: collection.manualTransfers, isActive: collection.navigation.sheet != .manualTransfer)
        }
    }
}

/// The same collection file actions appear in Settings render fixtures.
struct SettingsCollectionFilesSection: View {
    let collection: ReviewCollection?
    var present: ((SheetRoute) -> Void)? = nil
    /// The Mac Settings pane already names the section in its title bar.
    var showsHeading = true
    private var fileActionsAvailable: Bool {
        guard let collection else { return false }
        return collection.navigation.sheet == nil && !collection.manualTransfers.busy
            && collection.manualTransfers.preview == nil && collection.manualTransfers.mediaPreview == nil
    }
    private var canImport: Bool { fileActionsAvailable && collection?.intake.canChoose == true }
    private var canExport: Bool { fileActionsAvailable && collection?.collectionExport.canPresent == true }
    private func importCollection() {
        // U162: one Import for deck and collection packages (`package/file-intake` K1).
        if let present { present(.deckImport) } else { collection?.intake.choose() }
    }
    private func exportCollection() {
        if let present { present(.collectionExport) } else { collection?.collectionExport.start() }
    }
    var body: some View {
        Section {
            #if os(macOS)
            CollectionActionRow {
                Button(action: importCollection) { Text("Import", bundle: .module) }
                    .buttonStyle(.bordered)
                    .controlSize(.regular)
                    .frame(minWidth: ControlMetrics.minimumTarget, minHeight: ControlMetrics.minimumTarget)
                    .contentShape(Rectangle())
                    .disabled(!canImport)
                    .accessibilityIdentifier("settings.root.importCollection")
            } label: {
                Label { Text("From a file", bundle: .module) } icon: { Image(systemName: "square.and.arrow.down") }
            }
            CollectionActionRow {
                Button(action: exportCollection) { Text("Export Collection", bundle: .module) }
                    .buttonStyle(.bordered)
                    .controlSize(.regular)
                    .frame(minWidth: ControlMetrics.minimumTarget, minHeight: ControlMetrics.minimumTarget)
                    .contentShape(Rectangle())
                    .disabled(!canExport)
                    .accessibilityIdentifier("settings.root.exportCollection")
            } label: {
                Label { Text("To a file", bundle: .module) } icon: { Image(systemName: "square.and.arrow.up") }
            }
            #else
            if let collection, collection.hasCollection {
                NavigationLink(value: Destination.noteTypes) {
                    Text("Note Types", bundle: .module)
                }
                .accessibilityIdentifier("settings.root.noteTypes")
                NavigationLink(value: Destination.tags) {
                    Text("Tags", bundle: .module)
                }
                .accessibilityIdentifier("settings.root.tags")
            }
            // N15.1: plain rows, as the system's Settings has for an action that opens a sheet.
            Button(action: importCollection) { Text("Import", bundle: .module) }
                .disabled(!canImport)
                .accessibilityIdentifier("settings.root.importCollection")
            Button(action: exportCollection) { Text("Export Collection", bundle: .module) }
                .disabled(!canExport)
                .accessibilityIdentifier("settings.root.exportCollection")
            #endif
        } header: {
            if showsHeading {
                Text("Collection", bundle: .module)
                    .accessibilityIdentifier("settings.root.collectionHeading")
            }
        }
        footer: {
            // N17.3: one line under the Export row says what the file holds.
            Text("Export saves all decks, cards, review history and media in one file.", bundle: .module)
                .accessibilityIdentifier("settings.root.exportCollection.detail")
        }
        if let collection { CheckMediaSection(model: collection.mediaMaintenance) }
    }

}

#if os(macOS)
/// Compact native Mac rows: the label leading, its button trailing.
private struct CollectionActionRow<Content: View, RowLabel: View>: View {
    private let content: Content
    private let label: RowLabel
    init(@ViewBuilder content: () -> Content, @ViewBuilder label: () -> RowLabel) {
        self.content = content(); self.label = label()
    }
    var body: some View {
        HStack(alignment: .center) {
            label
            Spacer()
            content
        }
    }
}

/// Native Settings shares the collection. Only this device-local section is restored.
public struct MacSettingsView: View {
    private let collection: ReviewCollection
    private let present: (SheetRoute) -> Void
    @AppStorage("settings.selectedSection") private var selectedSection = "accountSync"
    @State private var detailPath: [SyncSettingsDestination] = []
    public init(collection: ReviewCollection, present: @escaping (SheetRoute) -> Void) {
        self.collection = collection; self.present = present
    }
    public var body: some View {
        NavigationSplitView(columnVisibility: .constant(.all)) {
            List(selection: Binding<String?>(get: { selectedSection }, set: {
                guard let value = $0, value != selectedSection else { return }
                if value != section { detailPath.removeAll() }
                selectedSection = value
            })) {
                ForEach(SettingsPage.visible.filter(matchesSearch), id: \.self) { page in
                    SettingsPageLabel(page: page)
                        .tag(page.rawValue)
                        .accessibilityIdentifier(page.rowIdentifier)
                }
            }
            .searchable(text: Binding(get: { collection.syncPresentation.settingsSearch },
                set: { collection.syncPresentation.settingsSearch = $0 }), placement: .sidebar)
            .background(SettingsSearchIdentifiers())
            .sidebarColumnChrome()
            .toolbar(removing: .sidebarToggle)
            .navigationSplitViewColumnWidth(min: 200, ideal: 215, max: 260)
        } detail: {
            NavigationStack(path: $detailPath) {
                Group { detailContent }
                    .navigationDestination(for: SyncSettingsDestination.self) { destination in
                        destination.view(collection: collection, host: .settings)
                    }
            }
        }
        .onAppear {
            if selectedSection == "connection" { selectedSection = "ankiServer" }
            if !SettingsPage.visible.contains(where: { $0.rawValue == selectedSection }) { selectedSection = "accountSync" }
            consumeAccountRequest()
        }
        .onChange(of: section) { _, _ in detailPath.removeAll() }
        .onChange(of: collection.syncPresentation.settingsRequest) { _, _ in consumeAccountRequest() }
        .manualTransferPresentation(model: collection.manualTransfers, isActive: collection.navigation.sheet != .manualTransfer)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("settings.root.content")
    }
    @ViewBuilder private var detailContent: some View {
        if section == "accountSync" {
            // The pane's title bar names it; the touch page keeps its section headers.
            AccountSyncView(collection: collection, host: .settings, showsHeading: false)
        } else if section == "backups" {
            BackupsView(collection: collection, host: .settings).detailColumnChrome()
        } else if section == "integrations" {
            SentenceMiningPane(model: collection.sentenceMining).detailColumnChrome()
        } else {
            Form {
                if section == "collection" {
                    SettingsCollectionFilesSection(collection: collection, present: present, showsHeading: false)
                    if SettingsPage.showsAnkiServer { serverActions }
                } else {
                    ManualTransferSections(model: collection.manualTransfers, area: .connection)
                    if hasActiveTransfer { continueTransfer }
                    Section {
                        DisclosureGroup {
                            VStack(alignment: .leading, spacing: Spacing.small) {
                                ConnectionMetadata(model: collection.manualTransfers)
                                ManualTransferSections(model: collection.manualTransfers, area: .history, inlineHistory: true)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        } label: { Text("Connection details", bundle: .module) }
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier("settings.anki.details")
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle(Text(section == "collection" ? "Collection" : "Anki Server", bundle: .module))
            .detailColumnChrome()
        }
    }
    /// A saved section that is now hidden shows Account & Sync, from the first render.
    private var section: String {
        SettingsPage.visible.contains { $0.rawValue == selectedSection } ? selectedSection : "accountSync"
    }
    private func consumeAccountRequest() {
        guard collection.syncPresentation.settingsRequest != nil else { return }
        detailPath.removeAll()
        selectedSection = collection.syncPresentation.settingsPage.rawValue
        collection.syncPresentation.settingsPage = .accountSync
        collection.syncPresentation.settingsSearch = ""
        collection.syncPresentation.settingsRequest = nil
    }
    private func matchesSearch(_ page: SettingsPage) -> Bool {
        let query = collection.syncPresentation.settingsSearch
        guard !query.isEmpty else { return true }
        let terms: String = switch page {
        case .accountSync: SyncText.value("sync.settings.sync.section") + " " + SyncText.value("sync.service.meguri")
            + " " + SyncText.value("sync.settings.troubleshooting")
        case .backups: String(localized: "Backups", bundle: .module) + " Restore Automatic Retention"
        case .collection: String(localized: "Collection", bundle: .module) + " Import Export"
        case .integrations: "Integrations Connectors Migaku Sentence Mining AnkiConnect"
        case .ankiServer: String(localized: "Anki Server", bundle: .module) + " Connection"
        }
        return terms.localizedStandardContains(query)
    }
    private var hasActiveTransfer: Bool {
        let model = collection.manualTransfers
        return model.busy || model.preview != nil || model.mediaPreview != nil
    }
    private var hasTransferDetails: Bool {
        let model = collection.manualTransfers
        return hasActiveTransfer || model.message != nil || model.result != nil
    }
    private var canOpenTransfer: Bool {
        collection.navigation.sheet == nil && !collection.entry.busy && !collection.collectionExport.busy
    }
    private var serverActions: some View {
        Section {
            serverAction(.import)
            serverAction(.export)
            if let message = collection.manualTransfers.message {
                Text(verbatim: message)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("settings.anki.result")
                if let category = collection.manualTransfers.failureCategory {
                    ManualTransferFailureCategoryDetails(category: category)
                }
                if let method = collection.manualTransfers.failureRequestMethod {
                    ManualTransferFailureRequestDetails(method: method)
                }
                if let diagnostic = collection.manualTransfers.redirectDiagnostic {
                    ManualTransferRedirectDetails(diagnostic: diagnostic)
                }
            }
            if hasTransferDetails {
                transferButton("Details…", id: "settings.anki.transferDetails")
            }
        } header: { Text("Server Transfers", bundle: .module) }
        footer: { Text("A transfer replaces the destination collection. Review preparation and media decisions before continuing.", bundle: .module) }
    }
    private func serverAction(_ direction: ManualTransferDirection) -> some View {
        CollectionActionRow {
            Button {
                guard canOpenTransfer, !hasActiveTransfer else { return }
                collection.manualTransfers.select(direction)
                present(.manualTransfer)
            } label: {
                Text(direction == .import ? "Import…" : "Export…", bundle: .module)
            }
            .buttonStyle(.bordered)
            .controlSize(.regular)
            .frame(minWidth: ControlMetrics.minimumTarget, minHeight: ControlMetrics.minimumTarget)
            .contentShape(Rectangle())
            .disabled(!canOpenTransfer || hasActiveTransfer)
            .accessibilityIdentifier(direction == .import ? "settings.anki.openImport" : "settings.anki.openExport")
        } label: {
            Label {
                Text(direction == .import ? "From the server" : "To the server", bundle: .module)
            } icon: { Image(systemName: direction == .import ? "arrow.down.circle" : "arrow.up.circle") }
        }
    }
    private var continueTransfer: some View {
        Section { transferButton("Continue…", id: "settings.anki.continueTransfer") }
    }
    private func transferButton(_ title: LocalizedStringKey, id: String) -> some View {
        CollectionActionRow {
            Button { present(.manualTransfer) } label: { Text(title, bundle: .module) }
                .buttonStyle(.bordered)
                .controlSize(.regular)
                .frame(minWidth: ControlMetrics.minimumTarget, minHeight: ControlMetrics.minimumTarget)
                .contentShape(Rectangle())
                .disabled(!canOpenTransfer)
                .accessibilityIdentifier(id)
        } label: { Text("Current transfer", bundle: .module) }
    }
}
#endif

/// Opening or closing this workflow has no transfer effect. The shared model
/// retains work and decisions when the sheet is closed.
public struct ManualTransferWorkflowView: View {
    private let model: ManualTransferCoordinator
    private let close: () -> Void
    public init(model: ManualTransferCoordinator, close: @escaping () -> Void) {
        self.model = model; self.close = close
    }
    public var body: some View {
        NavigationStack {
            ScrollViewReader { proxy in
                Form {
                    ManualTransferSections(model: model)
                    Section {} footer: {
                        Text("Closing this sheet keeps active work and pending decisions. Continue from Collection settings.", bundle: .module)
                    }
                }
                #if os(macOS)
                .formStyle(.grouped)
                #endif
                .task(id: model.mediaPreview != nil) {
                    guard model.mediaPreview != nil else { return }
                    await Task.yield()
                    guard !Task.isCancelled, model.mediaPreview != nil else { return }
                    proxy.scrollTo(ManualTransferSections.mediaDecisionID, anchor: .top)
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("settings.anki.transferWorkflow")
            .manualTransferPresentation(model: model)
            .navigationTitle(Text("Server Transfer", bundle: .module))
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(action: close) { Text("Done", bundle: .module) }
                        .disabled(model.mediaPreview != nil)
                        .accessibilityIdentifier("settings.anki.closeTransfer")
                }
            }
        }
        .interactiveDismissDisabled(model.confirmationPresented || model.copyDestinationPresented || model.mediaPreview != nil)
    }
}

private struct ConnectionMetadata: View {
    let model: ManualTransferCoordinator
    var body: some View {
        LabeledContent {
            Text(verbatim: sanitizedTransferEndpoint(model.endpoint))
                .accessibilityIdentifier("settings.anki.configuredEndpointValue")
        } label: {
            Text("Configured endpoint", bundle: .module)
                .accessibilityIdentifier("settings.anki.configuredEndpointLabel")
        }
        .accessibilityIdentifier("settings.anki.configuredEndpoint")
        LabeledContent("Current observed stage", value: model.stage.description)
        LabeledContent("Account", value: model.authenticated ? model.username : "No saved login")
        Text("Remote freshness is unknown. A prior transfer or saved login does not establish the server’s current state.", bundle: .module)
            .foregroundStyle(.token(.textSecondary))
        if let progress = model.progress {
            LabeledContent("Current progress", value: progress.total.map { "\(progress.completed) / \($0)" } ?? "\(progress.completed)")
        }
        ForEach(model.connectionEvents) { event in
            VStack(alignment: .leading, spacing: Spacing.xxSmall) {
                Text(event.instant, format: .dateTime.year().month().day().hour().minute().second())
                    .font(.caption)
                Text(verbatim: event.detail)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        if let category = model.failureCategory {
            ManualTransferFailureCategoryDetails(category: category)
        }
        if let method = model.failureRequestMethod {
            ManualTransferFailureRequestDetails(method: method)
        }
        if let diagnostic = model.redirectDiagnostic {
            ManualTransferRedirectDetails(diagnostic: diagnostic)
        }
        LabeledContent("Historical attempt time", value: "Not recorded")
        LabeledContent("Historical completion time", value: "Not recorded")
        LabeledContent("Historical stage timeline", value: "Not recorded")
    }
}

/// Injected by the shell into Review; the Review feature never imports Settings.
public struct ConnectionStatusView: View {
    private let model: ManualTransferCoordinator
    @State private var presented = false
    public init(model: ManualTransferCoordinator) { self.model = model }
    public var body: some View {
        Button { presented.toggle() } label: {
            Image(systemName: model.busy ? "arrow.triangle.2.circlepath" : "network")
                .frame(minWidth: ControlMetrics.minimumTarget, minHeight: ControlMetrics.minimumTarget)
                .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(Text("Connection status", bundle: .module))
        .accessibilityIdentifier("review.session.connectionStatus")
        .popover(isPresented: $presented) {
            ScrollView {
            VStack(alignment: .leading, spacing: Spacing.small) {
                Text("Connection status", bundle: .module).font(.headline)
                Text(verbatim: model.stage.description)
                if let message = model.message { Text(verbatim: message) }
                if let record = model.records.first {
                    Text("Last recorded preparation", bundle: .module).font(.subheadline)
                    Text(Date(timeIntervalSince1970: Double(record.record.preparedMilliseconds) / 1_000), format: .dateTime)
                    Text(record.record.collectionComplete ? "Collection stage completed; inspect Settings for media and overall outcome." : "Recorded operation is incomplete.", bundle: .module)
                } else {
                    Text("No recorded server transfer.", bundle: .module)
                }
                Text("Remote freshness is unknown. Review Connection settings for details.", bundle: .module)
                    .foregroundStyle(.token(.textSecondary))
            }
            .padding(Spacing.medium)
            .frame(idealWidth: ContentWidth.primaryAction)
            }
        }
        .task { await model.loadOffline() }
    }
}
