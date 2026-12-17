import AppModel
import CardRendering
import CoreBridge
import DesignSystem
import SwiftUI
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The Deck Preview window (native-interface-contract N33, `package/deck-preview`):
/// Browse's three panes on a deck file that is not imported yet. The sidebar
/// lists what is in the file, the table its cards or notes, and the trailing
/// pane the selected card as review draws it, with its fields. Nothing here
/// edits; Import is the window's one action.
public struct DeckPreviewView: View {
    @Bindable var model: DeckPreviewModel
    let close: () -> Void
    #if os(macOS)
    let closer: DeckPreviewWindowCloser
    #endif
    @Environment(\.locale) private var locale
    @Environment(\.colorScheme) private var colorScheme
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    #if os(macOS)
    public init(model: DeckPreviewModel, closer: DeckPreviewWindowCloser, close: @escaping () -> Void) {
        self.model = model
        self.closer = closer
        self.close = close
    }
    #else
    public init(model: DeckPreviewModel, close: @escaping () -> Void) {
        self.model = model
        self.close = close
    }
    #endif

    public var body: some View {
        content
            #if os(macOS)
            .navigationTitle(title)
            .navigationSubtitle(subtitle)
            #endif
            .onChange(of: colorScheme, initial: true) { _, scheme in
                model.card.setAppearance(scheme == .dark ? .dark : .light)
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("deckPreview")
            #if os(macOS)
            .background(DeckPreviewWindowIdentifier(closer: closer))
            #endif
    }

    @ViewBuilder private var content: some View {
        switch model.phase {
        case .reading:
            stacked { reading }
        case .failed(let refusal):
            stacked { failed(refusal) }
        case .ready:
            ready
                #if os(iOS)
                // At compact width the pane is a sheet: it opens only when a row is tapped.
                .onChange(of: sizeClass, initial: true) { _, next in
                    if next == .compact { model.showsPreviewPane = false }
                }
                #endif
        }
    }

    /// iPhone and iPad: a bar for the title and Close where no split view gives one.
    @ViewBuilder private func stacked(@ViewBuilder _ body: () -> some View) -> some View {
        #if os(iOS)
        NavigationStack { body().navigationTitle(title) }
        #else
        body()
        #endif
    }

    /// The file's name without its extension, as Finder's titles show it.
    private var title: String {
        (model.fileName as NSString).deletingPathExtension
    }

    private var subtitle: String {
        guard let facts = model.facts else { return model.fileName }
        return [model.fileName, DeckPreviewText.notes(Int(facts.notes), locale: locale),
                DeckPreviewText.cards(Int(facts.cards), locale: locale)].joined(separator: " · ")
    }

    // MARK: States

    private var reading: some View {
        VStack(spacing: Spacing.small) {
            if model.readingVisible {
                ProgressView()
                Text(String(format: String(localized: "deckPreview.reading", bundle: .module), model.fileName))
                    .foregroundStyle(.secondary)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .toolbar { closeItem }
        .accessibilityIdentifier("deckPreview.reading")
    }

    private func failed(_ refusal: DeckImportRefusal) -> some View {
        ContentUnavailableView {
            Label { Text("deckPreview.failed.title", bundle: .module) } icon: { Image(systemName: "exclamationmark.triangle") }
        } description: {
            Text(DeckPreviewText.refusal(refusal, fileName: model.fileName))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .toolbar { closeItem }
        .accessibilityIdentifier("deckPreview.failed")
    }

    @ToolbarContentBuilder private var closeItem: some ToolbarContent {
        #if os(iOS)
        ToolbarItem(placement: .cancellationAction) {
            Button(action: close) {
                Label { Text("deckPreview.close", bundle: .module) } icon: { Image(systemName: "xmark") }
            }
            .accessibilityIdentifier("deckPreview.close")
        }
        #else
        ToolbarItem(placement: .automatic) { EmptyView() }
        #endif
    }

    // MARK: Ready

    private var ready: some View {
        #if os(macOS)
        NavigationSplitView {
            DeckPreviewSidebar(model: model)
                .navigationSplitViewColumnWidth(min: 180, ideal: 220, max: 320)
        } detail: {
            detail
        }
        .toolbar { readyToolbar }
        #else
        // iOS draws only the columns' own toolbars.
        NavigationSplitView {
            DeckPreviewSidebar(model: model)
                .navigationTitle(title)
                .toolbar { closeItem }
        } detail: {
            // Close stays on the sidebar column: one Close, and the compact
            // stack keeps its Back button here.
            detail
                .navigationTitle(title)
                .toolbar { readyToolbar }
        }
        #endif
    }

    @ToolbarContentBuilder private var readyToolbar: some ToolbarContent {
        #if os(macOS)
        closeItem
        #endif
        if model.scope != .overview {
            ToolbarItem(placement: .principal) {
                Picker(selection: $model.notesMode) {
                    Text("deckPreview.mode.cards", bundle: .module).tag(false)
                    Text("deckPreview.mode.notes", bundle: .module).tag(true)
                } label: {
                    Text("deckPreview.mode", bundle: .module)
                }
                .pickerStyle(.segmented)
                .fixedSize()
                .accessibilityIdentifier("deckPreview.mode")
            }
        }
        #if os(macOS)
        ToolbarItemGroup(placement: .primaryAction) {
            importButton
            if model.scope != .overview {
                paneToggleButton
            }
        }
        if model.scope != .overview {
            ToolbarItem(placement: .primaryAction) {
                DeckPreviewToolbarSearchField(
                    text: $model.searchText,
                    prompt: String(localized: "deckPreview.search", bundle: .module, locale: locale))
                    .frame(minWidth: DeckPreviewMetrics.searchMinimum, idealWidth: DeckPreviewMetrics.searchIdeal,
                           maxWidth: DeckPreviewMetrics.searchMaximum)
            }
        }
        #else
        if model.scope != .overview {
            ToolbarItem(placement: .primaryAction) { paneToggleButton }
        }
        ToolbarItem(placement: .primaryAction) { importButton }
        #endif
    }

    private var paneToggleButton: some View {
        Button { model.showsPreviewPane.toggle() } label: {
            Label { Text("deckPreview.togglePane", bundle: .module) }
                icon: { Image(systemName: "sidebar.trailing") }
        }
        .accessibilityIdentifier("deckPreview.togglePane")
    }

    private var importButton: some View {
        Button { model.importDeck() } label: {
            Text("deckPreview.import", bundle: .module)
        }
        .buttonStyle(.borderedProminent)
        .disabled(!model.canImport)
        .accessibilityIdentifier("deckPreview.import")
        .help(Text("deckPreview.import.help", bundle: .module))
    }

    @ViewBuilder private var detail: some View {
        if model.scope == .overview {
            DeckPreviewOverviewPage(model: model)
        } else {
            DeckPreviewTable(model: model)
                #if os(iOS)
                .searchable(text: $model.searchText, placement: .toolbar,
                            prompt: Text("deckPreview.search", bundle: .module))
                #endif
                .inspector(isPresented: $model.showsPreviewPane) {
                    DeckPreviewCardPane(model: model)
                        .inspectorColumnWidth(min: 280, ideal: 340, max: 520)
                }
        }
    }
}

#if os(macOS)
private struct DeckPreviewToolbarSearchField: NSViewRepresentable {
    @Binding var text: String
    let prompt: String

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSSearchField {
        let field = NSSearchField()
        field.setAccessibilityIdentifier("deckPreview.toolbar.search")
        field.delegate = context.coordinator
        field.target = context.coordinator
        field.action = #selector(Coordinator.searchChanged(_:))
        field.sendsSearchStringImmediately = true
        field.stringValue = text
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }

    func updateNSView(_ field: NSSearchField, context: Context) {
        context.coordinator.parent = self
        field.placeholderString = prompt
        field.setAccessibilityLabel(prompt)
        // Avoid replacing the field editor's selection during model updates.
        if field.stringValue != text { field.stringValue = text }
    }

    final class Coordinator: NSObject, NSSearchFieldDelegate {
        var parent: DeckPreviewToolbarSearchField
        init(_ parent: DeckPreviewToolbarSearchField) { self.parent = parent }

        func controlTextDidChange(_ notification: Notification) {
            guard let field = notification.object as? NSSearchField else { return }
            searchChanged(field)
        }

        /// Native clear/cancel also sends the search field's action.
        @objc func searchChanged(_ field: NSSearchField) {
            if parent.text != field.stringValue { parent.text = field.stringValue }
        }
    }
}
#endif

// MARK: - Sidebar

struct DeckPreviewSidebar: View {
    @Bindable var model: DeckPreviewModel
    @Environment(\.locale) private var locale

    var body: some View {
        List(selection: scope) {
            Label { Text("deckPreview.overview", bundle: .module) } icon: { Image(systemName: "info.circle") }
                .tag(DeckPreviewModel.Scope.overview)
                .accessibilityIdentifier("deckPreview.sidebar.overview")
            Label { Text("deckPreview.allCards", bundle: .module) } icon: { Image(systemName: "rectangle.stack") }
                .badge(Text(Int(model.facts?.cards ?? 0).formatted(.number.locale(locale))))
                .tag(DeckPreviewModel.Scope.all)
                .accessibilityIdentifier("deckPreview.sidebar.all")
            if let overview = model.overview, overview.notesInCollection > 0 {
                Label { Text("deckPreview.notInCollection", bundle: .module) } icon: { Image(systemName: "plus.circle") }
                    .tag(DeckPreviewModel.Scope.notInCollection)
                    .accessibilityIdentifier("deckPreview.sidebar.notInCollection")
            }
            if let overview = model.overview {
                Section { decks(overview.decks) } header: { Text("deckPreview.decks", bundle: .module) }
                if !overview.notetypes.isEmpty {
                    Section {
                        ForEach(overview.notetypes) { kind in
                            Label(kind.name, systemImage: "doc.text")
                                .tag(DeckPreviewModel.Scope.notetype(kind.id))
                        }
                    } header: { Text("deckPreview.notetypes", bundle: .module) }
                }
                if !overview.tags.isEmpty {
                    Section {
                        ForEach(overview.tags) { tag in
                            Label(tag.name, systemImage: "tag")
                                .tag(DeckPreviewModel.Scope.tag(tag.name))
                        }
                    } header: { Text("deckPreview.tags", bundle: .module) }
                }
            }
        }
        .listStyle(.sidebar)
        .accessibilityIdentifier("deckPreview.sidebar")
    }

    /// The sidebar keeps one selection; nil (a click on empty space) keeps the last.
    private var scope: Binding<DeckPreviewModel.Scope?> {
        Binding(get: { model.scope }, set: { if let value = $0 { model.scope = value } })
    }

    private func decks(_ decks: [DeckPreviewDeck]) -> some View {
        ForEach(decks) { deck in
            Label { Text(deck.leaf) } icon: { Image(systemName: "rectangle.stack") }
                .badge(Text(Int(deck.cards).formatted(.number.locale(locale))))
                .padding(.leading, CGFloat(deck.depth) * DeckPreviewMetrics.indent)
                .tag(DeckPreviewModel.Scope.deck(deck.id))
                .accessibilityLabel(Text(DeckPreviewText.deckPath(deck.name)))
        }
    }
}

/// Fixed measurements with their reason.
enum DeckPreviewMetrics {
    /// A subdeck's indent per level, as the main sidebar's deck tree draws it.
    static let indent: CGFloat = 12
    /// The card's height in the trailing pane before the fields.
    static let cardHeight: CGFloat = 260
    /// The overview's readable width.
    static let readable: CGFloat = 640
    /// A compact toolbar search at 1100pt with a 220pt sidebar and 340pt inspector;
    /// it can shrink or grow as the window is resized.
    static let searchMinimum: CGFloat = 140
    static let searchIdeal: CGFloat = 180
    static let searchMaximum: CGFloat = 240
}

// MARK: - Table

struct DeckPreviewTable: View {
    @Bindable var model: DeckPreviewModel
    @Environment(\.locale) private var locale

    var body: some View {
        VStack(spacing: 0) {
            if model.searched && model.rows.isEmpty {
                ContentUnavailableView.search(text: model.searchText)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                table
            }
            Divider()
            HStack {
                Text(status)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("deckPreview.status")
                Spacer()
            }
            .padding(.horizontal)
            .padding(.vertical, Spacing.xSmall)
        }
    }

    @ViewBuilder private var table: some View {
        #if os(macOS)
        DeckPreviewNativeTable(model: model, rows: model.rows, revision: model.rowsRevision,
                               notesMode: model.notesMode, selection: model.selection)
        #else
        // Touch rows are buttons, as Browse's touch list's (app/AGENTS.md).
        List(model.rows) { row in
            Button {
                model.selection = row.cardID
                model.showsPreviewPane = true
            } label: {
                VStack(alignment: .leading) {
                    Text(row.sortField).lineLimit(1)
                    Text([DeckPreviewText.deckPath(row.deck), cardLabel(row)].joined(separator: " · "))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .badge(row.inCollection ? Text(Image(systemName: "checkmark.circle")) : nil)
            .accessibilityAddTraits(row.cardID == model.selection ? .isSelected : [])
        }
        .accessibilityIdentifier("deckPreview.table")
        #endif
    }

    /// The template's name, or in Notes mode how many cards the note has.
    private func cardLabel(_ row: DeckPreviewRow) -> String {
        model.notesMode ? DeckPreviewText.cards(row.noteCards, locale: locale) : row.card
    }

    private var status: String {
        let count = model.rows.count
        return model.notesMode ? DeckPreviewText.notes(count, locale: locale) : DeckPreviewText.cards(count, locale: locale)
    }
}

// MARK: - Card pane

struct DeckPreviewCardPane: View {
    @Bindable var model: DeckPreviewModel

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Spacing.small) {
                HStack {
                    Text("deckPreview.preview", bundle: .module).font(.headline)
                    Spacer()
                    Button { model.card.replay() } label: {
                        Label { Text("deckPreview.play", bundle: .module) } icon: { Image(systemName: "speaker.wave.2") }
                    }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .disabled(!model.card.hasAudio)
                    .accessibilityIdentifier("deckPreview.play")
                    Picker(selection: side) {
                        Text("deckPreview.front", bundle: .module).tag(CardRenderSide.question)
                        Text("deckPreview.back", bundle: .module).tag(CardRenderSide.answer)
                    } label: { Text("deckPreview.side", bundle: .module) }
                        .pickerStyle(.segmented)
                        .labelsHidden()
                        .fixedSize()
                        .accessibilityIdentifier("deckPreview.side")
                }
                card
                if let note = model.note {
                    fields(note)
                }
            }
            .padding()
        }
        .accessibilityIdentifier("deckPreview.pane")
    }

    private var side: Binding<CardRenderSide> {
        Binding(get: { model.card.side }, set: { model.card.selectSide($0) })
    }

    private var card: some View {
        ZStack {
            if let pair = model.card.pair, model.card.hasRequestedCard {
                DeckPreviewCardHost(pair: pair)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("deckPreview.card")
            }
            if model.selection == nil {
                Text("deckPreview.noSelection", bundle: .module)
                    .foregroundStyle(.secondary)
            } else if model.card.failed {
                ContentUnavailableView {
                    Label { Text("deckPreview.unavailable", bundle: .module) } icon: { Image(systemName: "rectangle.slash") }
                }
                .background(.background)
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: DeckPreviewMetrics.cardHeight)
        .clipShape(Radius.rounded(Radius.small))
        .overlay { Radius.rounded(Radius.small).strokeBorder(.separator) }
    }

    private func fields(_ note: DeckPreviewNote) -> some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            if note.inCollection {
                Label { Text("deckPreview.inCollection", bundle: .module) } icon: { Image(systemName: "checkmark.circle") }
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            if note.cards.count > 1 {
                Picker(selection: cardChoice(note)) {
                    ForEach(Array(note.cards.enumerated()), id: \.element) { index, id in
                        Text(String(index + 1)).tag(id)
                    }
                } label: {
                    Text("deckPreview.cardOfNote", bundle: .module)
                }
                .pickerStyle(.segmented)
                .accessibilityIdentifier("deckPreview.noteCards")
            }
            detail(Text("deckPreview.detail.deck", bundle: .module), DeckPreviewText.deckPath(note.deck))
            detail(Text("deckPreview.detail.type", bundle: .module), "\(note.notetype) · \(note.card)")
            ForEach(Array(note.fields.enumerated()), id: \.offset) { _, field in
                detail(Text(field.name), field.value)
            }
            if !note.tags.isEmpty {
                detail(Text("deckPreview.detail.tags", bundle: .module), note.tags.joined(separator: " "))
            }
        }
        .accessibilityIdentifier("deckPreview.fields")
    }

    private func cardChoice(_ note: DeckPreviewNote) -> Binding<Int64> {
        Binding(get: { model.shownCard ?? note.cards[0] }, set: { model.showCard($0) })
    }

    private func detail(_ name: Text, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: Spacing.xxSmall) {
            name.font(.caption).foregroundStyle(.secondary)
            Text(value.isEmpty ? " " : value)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// The card's page pair, inside the pane.
#if os(macOS)
struct DeckPreviewCardHost: NSViewRepresentable {
    let pair: CardPagePair
    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        attach(view)
        return view
    }
    func updateNSView(_ view: NSView, context: Context) { attach(view) }
    private func attach(_ view: NSView) {
        guard pair.container.superview !== view else { return }
        // A closed pair's page leaves with it: the card pane holds one page at a time.
        for old in view.subviews where old !== pair.container { old.removeFromSuperview() }
        pair.container.removeFromSuperview()
        pair.container.frame = view.bounds
        pair.container.autoresizingMask = [.width, .height]
        view.addSubview(pair.container)
    }
}
#else
struct DeckPreviewCardHost: UIViewRepresentable {
    let pair: CardPagePair
    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        attach(view)
        return view
    }
    func updateUIView(_ view: UIView, context: Context) { attach(view) }
    private func attach(_ view: UIView) {
        guard pair.container.superview !== view else { return }
        for old in view.subviews where old !== pair.container { old.removeFromSuperview() }
        pair.container.removeFromSuperview()
        pair.container.frame = view.bounds
        pair.container.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(pair.container)
    }
}
#endif

// MARK: - Overview

struct DeckPreviewOverviewPage: View {
    @Bindable var model: DeckPreviewModel
    @Environment(\.locale) private var locale

    var body: some View {
        if let overview = model.overview, let facts = model.facts {
            Form {
                if !overview.description.isEmpty {
                    Section {
                        Text(overview.description)
                            .textSelection(.enabled)
                            .accessibilityIdentifier("deckPreview.description")
                    }
                }
                Section {
                    LabeledContent { Text(Int(facts.notes).formatted(.number.locale(locale))) } label: {
                        Text("deckPreview.fact.notes", bundle: .module)
                    }
                    LabeledContent { Text(Int(facts.cards).formatted(.number.locale(locale))) } label: {
                        Text("deckPreview.fact.cards", bundle: .module)
                    }
                    LabeledContent {
                        Text(DeckPreviewText.media(facts.mediaFiles, bytes: facts.mediaBytes, locale: locale))
                    } label: { Text("deckPreview.fact.media", bundle: .module) }
                    LabeledContent {
                        Text(Int(overview.notesInCollection).formatted(.number.locale(locale)))
                    } label: { Text("deckPreview.fact.inCollection", bundle: .module) }
                        .accessibilityIdentifier("deckPreview.fact.inCollection")
                    LabeledContent {
                        Text(LocalizedStringKey(facts.hasScheduling ? "deckPreview.fact.scheduling.included"
                                                : "deckPreview.fact.scheduling.none"), bundle: .module)
                    } label: { Text("deckPreview.fact.scheduling", bundle: .module) }
                }
                Section {
                    LabeledContent {
                        Text(overview.notetypes.map(\.name).joined(separator: ", "))
                    } label: { Text("deckPreview.notetypes", bundle: .module) }
                    LabeledContent {
                        Text(overview.decks.filter { $0.depth == 0 }.map { DeckPreviewText.deckPath($0.name) }
                            .joined(separator: ", "))
                    } label: { Text("deckPreview.decks", bundle: .module) }
                }
                if !overview.sampleRows.isEmpty {
                    Section {
                        DeckPreviewSamples(model: model, rows: overview.sampleRows)
                    } header: {
                        HStack {
                            Text("deckPreview.samples", bundle: .module)
                            Spacer()
                            Button { model.showAll() } label: { Text("deckPreview.showAll", bundle: .module) }
                                #if os(macOS)
                                .buttonStyle(.link)
                                #else
                                .buttonStyle(.borderless)
                                #endif
                                .accessibilityIdentifier("deckPreview.showAll")
                        }
                    }
                }
            }
            .formStyle(.grouped)
            .frame(maxWidth: DeckPreviewMetrics.readable)
            .frame(maxWidth: .infinity)
            .accessibilityIdentifier("deckPreview.overview")
        }
    }
}

/// The overview's first cards in sort order, as rows that open each one.
struct DeckPreviewSamples: View {
    let model: DeckPreviewModel
    let rows: [DeckPreviewRow]

    var body: some View {
        ForEach(rows) { row in
            Button { model.showSample(row.cardID) } label: {
                HStack {
                    Text(row.sortField).lineLimit(1)
                    Spacer()
                    Text(row.card).foregroundStyle(.secondary)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("deckPreview.sample.\(row.cardID)")
        }
    }
}

// MARK: - Text

enum DeckPreviewText {
    static func cards(_ count: Int, locale: Locale) -> String {
        let shown = count.formatted(.number.locale(locale))
        return String(localized: "deckPreview.cardCount", defaultValue: "\(count) \(shown)", bundle: .module, locale: locale)
    }

    static func notes(_ count: Int, locale: Locale) -> String {
        let shown = count.formatted(.number.locale(locale))
        return String(localized: "deckPreview.noteCount", defaultValue: "\(count) \(shown)", bundle: .module, locale: locale)
    }

    static func media(_ files: UInt64, bytes: UInt64, locale: Locale) -> String {
        if files == 0 { return String(localized: "deckPreview.mediaNone", bundle: .module, locale: locale) }
        let shown = Int(files).formatted(.number.locale(locale))
        let size = Int64(clamping: bytes).formatted(.byteCount(style: .file))
        return String(localized: "deckPreview.mediaCount", defaultValue: "\(Int(files)) \(shown) \(size)",
                      bundle: .module, locale: locale)
    }

    /// Nested deck names show their parents with " › ", never `::`.
    static func deckPath(_ name: String) -> String {
        name.components(separatedBy: "::").joined(separator: " › ")
    }

    static func refusal(_ refusal: DeckImportRefusal, fileName: String) -> String {
        switch refusal {
        case .unsupportedFile, .collectionPackage:
            String(format: String(localized: "deckPreview.failed.unsupported", bundle: .module), fileName)
        default:
            String(format: String(localized: "deckPreview.failed.damaged", bundle: .module), fileName)
        }
    }
}
