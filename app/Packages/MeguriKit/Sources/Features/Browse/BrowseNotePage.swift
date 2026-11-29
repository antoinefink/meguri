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

    /// `close` goes back to the list (the note gone, no results left); `undo`
    /// is More's first item (N21.10), drawn as a menu item.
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
            .sheet(isPresented: Binding(get: { inspector.cardInfoSheetShown }, set: { inspector.cardInfoSheetShown = $0 })) {
                cardInfo
            }
            .onChange(of: colorScheme, initial: true) { _, scheme in
                inspector.preview.setAppearance(scheme == .dark ? .dark : .light)
            }
            // V12: leaving the page saves the note it shows.
            .onDisappear { inspector.browseLeft() }
            .onChange(of: results.list?.count) { _, count in
                if count == 0, !besideNote { close() }
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("browse.note.page")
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
            if inspector.content == .note {
                Button { results.step(by: -1) } label: {
                    Label { Text("browse.touch.previous", bundle: .module) } icon: { Image(systemName: "chevron.up") }
                }
                .disabled(!results.canStep(by: -1))
                .accessibilityIdentifier("browse.note.previous")
                Button { results.step(by: 1) } label: {
                    Label { Text("browse.touch.next", bundle: .module) } icon: { Image(systemName: "chevron.down") }
                }
                .disabled(!results.canStep(by: 1))
                .accessibilityIdentifier("browse.note.next")
                moreMenu
            }
        }
    }

    // MARK: More

    /// Undo, Card Info, the shown card's commands (Suspend or Unsuspend,
    /// Flag, Change Deck), then Delete Note in red (V8.2 asks when it must).
    private var moreMenu: some View {
        let rows: Set<Int> = results.currentIndex.map { [$0] } ?? []
        let commands = model.commands
        let suspend = BrowseTouchSwipe.suspendCommand(suspend: commands.state(.suspend, rows: rows),
                                                      unsuspend: commands.state(.unsuspend, rows: rows))
        let delete = commands.state(.delete, rows: rows)
        return Menu {
            if let undo { Section { undo } }
            Button { inspector.cardInfoSheetShown = true } label: {
                Label { Text("browse.touch.cardInfo", bundle: .module) } icon: { Image(systemName: "info.circle") }
            }
            .accessibilityIdentifier("browse.note.cardInfo")
            Section {
                BrowseTouchCommandButton(model: model, command: suspend, rows: rows,
                                         symbol: BrowseTouchSwipe.symbol(suspend), place: "browse.note")
                BrowseTouchFlagMenu(model: model, rows: rows)
                BrowseTouchCommandButton(model: model, command: .changeDeck, rows: rows, symbol: "folder", place: "browse.note")
            }
            Section {
                Button(role: .destructive) { commands.perform(.delete, rows: rows) } label: {
                    Label { Text(verbatim: BrowseCommandText.title(.delete, delete, locale: locale)) }
                        icon: { Image(systemName: "trash") }
                }
                .disabled(!delete.enabled)
                .accessibilityIdentifier("browse.note.delete")
            }
        } label: {
            Label { Text("browse.touch.more", bundle: .module) } icon: { Image(systemName: "ellipsis.circle") }
        }
        .accessibilityIdentifier("browse.note.more")
    }

    private var cardInfo: some View {
        NavigationStack {
            CardInfoView(model: inspector.cardInfo)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button { inspector.cardInfoSheetShown = false } label: { Text("browse.touch.done", bundle: .module) }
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

private struct BrowseNoteBody: View {
    let model: BrowseModel
    let note: BrowseInspectorNote
    /// The page's visible height: the mask editor takes it while it shows.
    @State private var pageHeight: CGFloat = 0

    private var inspector: BrowseInspector { model.inspector }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                BrowseNotePreview(inspector: inspector, note: note)
                if let error = note.error {
                    ContentUnavailableView {
                        Label { Text("browse.inspector.editorUnavailable", bundle: .module) } icon: { Image(systemName: "exclamationmark.triangle") }
                    } description: { Text(verbatim: error) }
                } else {
                    Divider().padding(.horizontal)
                    BrowseNoteSelectionRows(model: model, note: note)
                    Divider().padding(.horizontal)
                    if let host = note.runtime as? FieldEditorHost { BrowseNoteFields(host: host, pageHeight: pageHeight) }
                    BrowseEmptyFieldsRow(inspector: inspector, note: note, place: "browse.note")
                    Divider().padding(.horizontal)
                    // A field per note: what was typed for one note never reaches the next.
                    BrowseNoteTags(inspector: inspector, note: note).id(ObjectIdentifier(note))
                    if let failure = note.saveFailure { BrowseSaveFailureLabel(failure: failure, place: "browse.note") }
                }
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .onScrollGeometryChange(for: CGFloat.self) { $0.containerSize.height } action: { _, height in pageHeight = height }
        .accessibilityIdentifier("browse.note.scroll")
    }
}

private struct BrowseNotePreview: View {
    let inspector: BrowseInspector
    let note: BrowseInspectorNote

    var body: some View {
        VStack(spacing: Spacing.small) {
            Group {
                if let pair = inspector.preview.pair {
                    CardWebView(pair: pair)
                } else {
                    Color.clear
                }
            }
            .frame(height: BrowseNotePageMetrics.previewHeight)
            .frame(maxWidth: .infinity)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("browse.note.preview")
            HStack {
                BrowsePreviewSidePicker(preview: inspector.preview, place: "browse.note")
                Spacer()
                BrowsePreviewCardControls(inspector: inspector, note: note, place: "browse.note")
            }
            .padding(.horizontal)
        }
        .padding(.vertical, Spacing.small)
    }
}

/// Deck and Type, as the Mac inspector's rows (N17.1).
private struct BrowseNoteSelectionRows: View {
    let model: BrowseModel
    let note: BrowseInspectorNote
    @Environment(\.locale) private var locale

    private var inspector: BrowseInspector { model.inspector }

    var body: some View {
        // One line each: a long deck path is shortened in its middle, never drawn over Type.
        VStack(alignment: .leading, spacing: Spacing.small) {
            LabeledContent {
                Picker(selection: Binding(get: { note.card?.deckId ?? 0 }, set: { inspector.chooseDeck($0) })) {
                    ForEach(inspector.deckChoices(for: note), id: \.id) { deck in
                        Text(verbatim: inspector.deckName(deck, for: note)).tag(deck.id)
                    }
                } label: { Text("browse.inspector.deck", bundle: .module) }
                .labelsHidden()
                .lineLimit(1)
                .truncationMode(.middle)
                .accessibilityIdentifier("browse.note.deck")
            } label: { Text("browse.inspector.deck", bundle: .module) }
            LabeledContent {
                Menu {
                    // Choosing another type opens Change Note Type… on this note (U284).
                    ForEach(model.notetypes.filter { $0.id != note.notetype.id }, id: \.id) { type in
                        Button {} label: { Text(verbatim: type.name) }.disabled(true)
                    }
                    if model.notetypes.count > 1 { Divider() }
                    Button { model.commands.openNoteType(note.notetype.id) } label: {
                        Text(verbatim: BrowseCommandText.title(.editNoteType, .of(.editNoteType, facts: nil, available: true), locale: locale))
                    }
                    .accessibilityIdentifier("browse.note.type.editNoteType")
                } label: { Text(verbatim: note.notetype.name).lineLimit(1) }
                .accessibilityLabel(Text("browse.inspector.type", bundle: .module))
                .accessibilityIdentifier("browse.note.type")
            } label: { Text("browse.inspector.type", bundle: .module) }
        }
        .padding(.horizontal)
        .padding(.vertical, Spacing.xSmall)
    }
}

private struct BrowseNoteFields: View {
    let host: FieldEditorHost
    let pageHeight: CGFloat

    var body: some View {
        OcclusionNoteEditor(host: host)
            // The page, not the note: the next note opens in the same web view.
            .id(ObjectIdentifier(host.webView))
            // As tall as its fields: the page never scrolls, the page around it does.
            .frame(maxWidth: .infinity)
            // As the Mac's Note tab: the mask canvas gets the page's height, not the fields'.
            .frame(height: host.maskEditorVisible
                   ? max(BrowseNotePageMetrics.maskEditorMinimumHeight, pageHeight)
                   : max(BrowseNotePageMetrics.fieldsMinimumHeight, host.contentHeight))
            .accessibilityIdentifier("browse.note.fields")
    }
}

/// Tags in the Add Tags sheet's field: separated by spaces, saved when the
/// field loses the focus or the page goes.
private struct BrowseNoteTags: View {
    let inspector: BrowseInspector
    let note: BrowseInspectorNote
    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.xxSmall) {
            Text("browse.inspector.tags", bundle: .module)
                .font(.subheadline)
                .foregroundStyle(.secondary)
            TextField(text: $text, axis: .vertical) { Text("browse.tags.prompt", bundle: .module) }
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .focused($focused)
                .onSubmit { save() }
                .accessibilityIdentifier("browse.note.tags")
        }
        .padding(.horizontal)
        .padding(.vertical, Spacing.small)
        .onChange(of: note.draft.tags, initial: true) { _, tags in
            if !focused { text = tags.joined(separator: " ") }
        }
        // In the note's draft as typed: leaving the note (Next, a row beside the
        // page, Delete) saves them with it before the focus goes.
        .onChange(of: text) { _, text in
            let next = Self.tags(text)
            if next != note.draft.tags { note.draft.setTags(next) }
        }
        .onChange(of: focused) { _, focused in
            if !focused { save() }
        }
        .onDisappear { save() }
    }

    /// The tags are in the draft already: saving the note keeps them, as a
    /// field's blur does. A note no longer shown was saved when it was left.
    private func save() {
        guard inspector.note === note else { return }
        inspector.saveNow()
    }

    private static func tags(_ text: String) -> [String] {
        text.split(whereSeparator: \.isWhitespace).map(String.init)
    }
}

enum BrowseNotePageMetrics {
    static let previewHeight: CGFloat = 220
    /// The fields' page before it reports its height.
    static let fieldsMinimumHeight: CGFloat = 44
    /// The mask editor before the page reports its height.
    static let maskEditorMinimumHeight: CGFloat = 180
}
#endif
