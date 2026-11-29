#if os(iOS)
import AppModel
import CardInfo
import CardRendering
import CoreBridge
import DesignSystem
import Editor
import SwiftUI

/// The touch note page (N21.10, `browser/workspace` V14.3, V12): the current
/// result's note, read first. The card preview, Deck and Type, the fields as
/// the Mac inspector's Note tab shows them (plain text, editable when tapped,
/// with Edit Note's keyboard bar), then Tags. Previous and Next move through
/// the results; More holds Card Info, the card's commands and Delete Note.
/// Beside the list (the opened Duo) it shows V7's states too: No Selection, and
/// the summary of several rows with their commands.
public struct BrowseNotePage: View {
    private let model: BrowseModel
    private let close: () -> Void
    private let undo: AnyView?
    @Environment(\.browseBesideNote) private var besideNote
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.locale) private var locale
    @State private var showsCardInfo = false

    /// `close` goes back to the list (the note gone, no results left); `undo` is the bar's Undo.
    public init(model: BrowseModel, close: @escaping () -> Void = {}, undo: AnyView? = nil) {
        self.model = model
        self.close = close
        self.undo = undo
    }

    private var inspector: BrowseInspector { model.inspector }
    private var results: BrowseResults { model.results }

    public var body: some View {
        content
            .navigationTitle(Text(verbatim: ""))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar }
            .sheet(isPresented: $showsCardInfo) { cardInfo }
            .onChange(of: colorScheme, initial: true) { _, scheme in
                inspector.preview.setAppearance(scheme == .dark ? .dark : .light)
            }
            // V12: leaving the page saves the note it shows.
            .onDisappear { inspector.browseLeft() }
            // The last result deleted: back to the list, which says there are none.
            .onChange(of: results.list?.count) { _, count in
                if count == 0, !besideNote { close() }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("browse.note")
    }

    @ViewBuilder private var content: some View {
        switch inspector.content {
        case .note:
            if let note = inspector.note {
                BrowseNoteBody(model: model, note: note)
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        case .several:
            if let summary = inspector.summary {
                ScrollView { BrowseSelectionSummaryView(model: model, summary: summary) }
            }
        case .noSelection:
            if inspector.loading {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ContentUnavailableView { Text("browse.inspector.noSelection", bundle: .module) }
            }
        case .unavailable:
            ContentUnavailableView { Text("browse.inspector.unavailable", bundle: .module) }
        }
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .topBarTrailing) {
            if let undo { undo }
            if inspector.content == .note {
                Button { step(-1) } label: {
                    Label { Text("browse.touch.previous", bundle: .module) } icon: { Image(systemName: "chevron.up") }
                }
                .disabled(!canStep(-1))
                .accessibilityIdentifier("browse.note.previous")
                Button { step(1) } label: {
                    Label { Text("browse.touch.next", bundle: .module) } icon: { Image(systemName: "chevron.down") }
                }
                .disabled(!canStep(1))
                .accessibilityIdentifier("browse.note.next")
                moreMenu
            }
        }
    }

    // MARK: Previous and Next

    private func canStep(_ by: Int) -> Bool {
        guard let current = results.currentIndex, let count = results.list?.count else { return false }
        return (0..<count).contains(current + by)
    }

    private func step(_ by: Int) {
        guard canStep(by), let current = results.currentIndex else { return }
        results.select([current + by])
    }

    // MARK: More

    /// Card Info, the shown card's commands (Suspend or Unsuspend, Flag,
    /// Change Deck), then Delete Note in red (V8.2 asks when it must).
    private var moreMenu: some View {
        let rows: Set<Int> = results.currentIndex.map { [$0] } ?? []
        let commands = model.commands
        let suspend = BrowseTouchSwipe.suspendCommand(suspend: commands.state(.suspend, rows: rows),
                                                      unsuspend: commands.state(.unsuspend, rows: rows))
        return Menu {
            Button { showsCardInfo = true } label: {
                Label { Text("browse.touch.cardInfo", bundle: .module) } icon: { Image(systemName: "info.circle") }
            }
            .accessibilityIdentifier("browse.note.cardInfo")
            Section {
                item(suspend, rows: rows, symbol: suspend == .suspend ? "pause.circle" : "play.circle")
                Menu {
                    ForEach(Array(UInt8(0)...7), id: \.self) { flag in
                        Button { commands.perform(.flag(flag), rows: rows) } label: {
                            if flag == 0 {
                                Text(verbatim: BrowseCommandText.flag(0, names: model.flagNames, locale: locale))
                            } else {
                                Label { Text(verbatim: BrowseCommandText.flag(flag, names: model.flagNames, locale: locale)) }
                                    icon: { BrowseFlagSymbol(flag: flag) }
                            }
                        }
                    }
                } label: {
                    Label { Text("browse.command.flag", bundle: .module) } icon: { Image(systemName: "flag") }
                }
                item(.changeDeck, rows: rows, symbol: "folder")
            }
            Section {
                Button(role: .destructive) { commands.perform(.delete, rows: rows) } label: {
                    Label { Text(verbatim: BrowseCommandText.title(.delete, commands.state(.delete, rows: rows), locale: locale)) }
                        icon: { Image(systemName: "trash") }
                }
                .disabled(!commands.state(.delete, rows: rows).enabled)
                .accessibilityIdentifier("browse.note.delete")
            }
        } label: {
            Label { Text("browse.touch.more", bundle: .module) } icon: { Image(systemName: "ellipsis.circle") }
        }
        .accessibilityIdentifier("browse.note.more")
    }

    private func item(_ command: BrowseCommand, rows: Set<Int>, symbol: String) -> some View {
        let state = model.commands.state(command, rows: rows)
        return Button { model.commands.perform(command, rows: rows) } label: {
            Label { Text(verbatim: BrowseCommandText.title(command, state, locale: locale)) } icon: { Image(systemName: symbol) }
        }
        .disabled(!state.enabled)
        .accessibilityIdentifier("browse.note.\(BrowseCommandIdentifier.of(command))")
    }

    /// Card Info for the shown card: the model reads it while the sheet shows,
    /// and the inspector's kept tab is left as it is.
    private var cardInfo: some View {
        NavigationStack {
            CardInfoView(model: inspector.cardInfo)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button { showsCardInfo = false } label: { Text("browse.touch.done", bundle: .module) }
                    }
                }
        }
        .onAppear {
            inspector.cardInfo.active = true
            inspector.cardInfo.show(card: inspector.infoCard)
        }
        .onDisappear { inspector.cardInfo.active = inspector.tab == .info }
    }
}

/// The commands' questions and sheets for the whole touch Browse tab: the
/// list, the note page pushed over it, or both side by side ask once.
public struct BrowseTabFeedback: ViewModifier {
    let model: BrowseModel

    public init(model: BrowseModel) { self.model = model }

    public func body(content: Content) -> some View {
        content.modifier(BrowseCommandFeedback(model: model))
    }
}

/// One note, read first: the preview, Deck and Type, the fields, Tags.
private struct BrowseNoteBody: View {
    let model: BrowseModel
    let note: BrowseInspectorNote
    @Environment(\.locale) private var locale
    @State private var tagsText = ""
    @FocusState private var tagsFocused: Bool

    private var inspector: BrowseInspector { model.inspector }
    private var host: FieldEditorHost? { note.runtime as? FieldEditorHost }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                preview
                if let error = note.error {
                    ContentUnavailableView {
                        Label { Text("browse.inspector.editorUnavailable", bundle: .module) } icon: { Image(systemName: "exclamationmark.triangle") }
                    } description: { Text(verbatim: error) }
                } else {
                    Divider().padding(.horizontal)
                    selectionRows
                    Divider().padding(.horizontal)
                    fields
                    emptyFieldsRow
                    Divider().padding(.horizontal)
                    tags
                    if let failure = note.saveFailure { saveFailure(failure) }
                }
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .accessibilityIdentifier("browse.note.scroll")
    }

    // MARK: Preview

    private var preview: some View {
        VStack(spacing: Spacing.small) {
            Group {
                if let pair = inspector.preview.pair {
                    CardWebView(pair: pair)
                } else {
                    Color.clear
                }
            }
            .frame(height: BrowseNotePageMetrics.preview)
            .frame(maxWidth: .infinity)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("browse.note.preview")
            HStack {
                Picker(selection: Binding(get: { inspector.preview.side }, set: { inspector.preview.selectSide($0) })) {
                    Text("browse.inspector.preview.front", bundle: .module).tag(CardRenderSide.question)
                    Text("browse.inspector.preview.back", bundle: .module).tag(CardRenderSide.answer)
                } label: { Text("browse.inspector.preview.side", bundle: .module) }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                .disabled(!inspector.preview.hasRequestedCard)
                .accessibilityIdentifier("browse.note.preview.side")
                Spacer()
                if inspector.preview.hasAudio {
                    Button { inspector.preview.replay() } label: {
                        Label { Text("browse.inspector.preview.play", bundle: .module) } icon: { Image(systemName: "speaker.wave.2") }
                    }
                    .labelStyle(.iconOnly)
                    .accessibilityIdentifier("browse.note.preview.play")
                }
                if note.cards.count > 1 {
                    Button { inspector.showCard((note.cardIndex + 1) % note.cards.count) } label: {
                        HStack(spacing: Spacing.xxSmall) {
                            Text(verbatim: BrowseInspectorText.card(note.cardIndex, of: note.cards.count, locale: locale))
                            Image(systemName: "chevron.right").imageScale(.small)
                        }
                    }
                    .accessibilityIdentifier("browse.note.preview.nextCard")
                }
            }
            .padding(.horizontal)
        }
        .padding(.vertical, Spacing.small)
    }

    // MARK: Deck and Type

    private var selectionRows: some View {
        VStack(alignment: .leading, spacing: 0) {
            LabeledContent {
                Picker(selection: Binding(get: { note.card?.deckId ?? 0 }, set: { inspector.chooseDeck($0) })) {
                    ForEach(deckChoices, id: \.id) { deck in
                        Text(verbatim: Self.deckName(deck)).tag(deck.id)
                    }
                } label: { Text("browse.inspector.deck", bundle: .module) }
                .labelsHidden()
                .accessibilityIdentifier("browse.note.deck")
            } label: { Text("browse.inspector.deck", bundle: .module) }
            LabeledContent {
                Menu {
                    Button { model.commands.openNoteType(note.notetype.id) } label: {
                        Text(verbatim: BrowseCommandText.title(.editNoteType, .of(.editNoteType, facts: nil, available: true), locale: locale))
                    }
                    .accessibilityIdentifier("browse.note.type.editNoteType")
                } label: { Text(verbatim: note.notetype.name) }
                .accessibilityIdentifier("browse.note.type")
            } label: { Text("browse.inspector.type", bundle: .module) }
        }
        .padding(.horizontal)
        .padding(.vertical, Spacing.xSmall)
    }

    /// Normal decks by name; the card's own deck too when it is a filtered one.
    private var deckChoices: [DeckNameEntry] {
        var decks = inspector.decks.filter { !$0.filtered }.sorted { $0.fullName.localizedStandardCompare($1.fullName) == .orderedAscending }
        if let id = note.card?.deckId, !decks.contains(where: { $0.id == id }) {
            decks.insert(inspector.deckEntry(id) ?? DeckNameEntry(id: id, fullName: "", filtered: true), at: 0)
        }
        return decks
    }

    /// V5.1's words: the path joined with " › ".
    static func deckName(_ deck: DeckNameEntry) -> String {
        deck.fullName.components(separatedBy: "::").joined(separator: " › ")
    }

    // MARK: Fields

    @ViewBuilder private var fields: some View {
        if let host {
            OcclusionNoteEditor(host: host)
                // The page, not the note: the next note opens in the same web view.
                .id(ObjectIdentifier(host.webView))
                // As tall as its fields: the page never scrolls, the page around it does.
                .frame(maxWidth: .infinity)
                .frame(height: max(BrowseNotePageMetrics.fieldsMinimum, host.contentHeight))
                .accessibilityIdentifier("browse.note.fields")
        }
    }

    /// V12: "<e> Empty Fields", a disclosure; open, every field shows.
    @ViewBuilder private var emptyFieldsRow: some View {
        if !note.emptyFields.isEmpty {
            let open = inspector.emptyFieldsOpen(note.notetype.id)
            Button { inspector.setEmptyFieldsOpen(!open) } label: {
                Label {
                    Text(verbatim: BrowseInspectorText.counted("browse.inspector.emptyFields", UInt64(note.emptyFields.count), locale: locale))
                } icon: {
                    Image(systemName: "chevron.right").rotationEffect(.degrees(open ? 90 : 0)).imageScale(.small)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal)
            .padding(.vertical, Spacing.xSmall)
            .accessibilityIdentifier("browse.note.emptyFields")
        }
    }

    // MARK: Tags

    /// Tags as plain text until tapped, then the Add Tags sheet's field:
    /// separated by spaces, saved when the field loses the focus.
    private var tags: some View {
        VStack(alignment: .leading, spacing: Spacing.xxSmall) {
            Text("browse.inspector.tags", bundle: .module)
                .font(.subheadline)
                .foregroundStyle(.secondary)
            TextField(text: $tagsText, axis: .vertical) { Text("browse.tags.prompt", bundle: .module) }
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .focused($tagsFocused)
                .onSubmit { saveTags() }
                .accessibilityIdentifier("browse.note.tags")
        }
        .padding(.horizontal)
        .padding(.vertical, Spacing.small)
        .onChange(of: note.draft.tags, initial: true) { _, tags in
            if !tagsFocused { tagsText = tags.joined(separator: " ") }
        }
        .onChange(of: tagsFocused) { _, focused in
            if !focused { saveTags() }
        }
        .onDisappear { saveTags() }
    }

    private func saveTags() {
        let next = tagsText.split(whereSeparator: \.isWhitespace).map(String.init)
        guard next != note.draft.tags else { return }
        inspector.setTags(next, for: note)
    }

    private func saveFailure(_ failure: EditNoteFlow.SaveFailure) -> some View {
        Label {
            switch failure {
            case .checkDatabase: Text("browse.inspector.saveFailed.checkDatabase", bundle: .module)
            case .notSaved: Text("browse.inspector.saveFailed.notSaved", bundle: .module)
            }
        } icon: { Image(systemName: "exclamationmark.triangle") }
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal)
        .padding(.bottom, Spacing.xSmall)
        .accessibilityIdentifier("browse.note.saveFailed")
    }
}

enum BrowseNotePageMetrics {
    /// The card preview's height: about a card's question and answer at the body size.
    static let preview: CGFloat = 220
    /// The fields' page before it reports its height.
    static let fieldsMinimum: CGFloat = 44
}
#endif
