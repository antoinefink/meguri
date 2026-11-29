import AppModel
import CardInfo
import CardRendering
import CoreBridge
import DesignSystem
import Editor
import SwiftUI

/// The pieces of a note's page that the Mac inspector's Note tab and the touch
/// note page share (`browser/workspace` V12): the Deck choices and their
/// names, the Empty Fields disclosure, the save failure, the preview's side
/// control and card controls, and the Flag menu's items. Each takes its
/// place's identifier prefix (`browse.inspector`, `browse.note`).
extension BrowseInspector {
    /// Normal decks by name; the card's own deck too when it is a filtered one.
    func deckChoices(for note: BrowseInspectorNote) -> [DeckNameEntry] {
        var decks = decks.filter { !$0.filtered }.sorted { $0.fullName.localizedStandardCompare($1.fullName) == .orderedAscending }
        if let id = note.card?.deckId, !decks.contains(where: { $0.id == id }) {
            decks.insert(deckEntry(id) ?? DeckNameEntry(id: id, fullName: "", filtered: true), at: 0)
        }
        return decks
    }

    /// The deck's name in the Deck control: a filtered deck holding the
    /// note's card names its home deck too.
    func deckName(_ deck: DeckNameEntry, for note: BrowseInspectorNote) -> String {
        guard deck.filtered, let card = note.card, card.deckId == deck.id, card.originalDeckId != 0 else {
            return BrowseDeckName.of(deck, home: nil)
        }
        return BrowseDeckName.of(deck, home: deckEntry(card.originalDeckId))
    }
}

enum BrowseDeckName {
    /// V5.1's words: the path joined with " › "; a filtered deck with its
    /// home deck's last component in brackets.
    static func of(_ deck: DeckNameEntry, home: DeckNameEntry?) -> String {
        let path = deck.fullName.components(separatedBy: "::").joined(separator: " › ")
        guard let home, let last = home.fullName.components(separatedBy: "::").last else { return path }
        return "\(path) (\(last))"
    }
}

/// V12: "<e> Empty Fields", a disclosure; open, every field shows.
struct BrowseEmptyFieldsRow: View {
    let inspector: BrowseInspector
    let note: BrowseInspectorNote
    let place: String
    @Environment(\.locale) private var locale

    var body: some View {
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
            .accessibilityValue(Text(verbatim: open ? "expanded" : "collapsed"))
            .accessibilityIdentifier("\(place).emptyFields")
        }
    }
}

struct BrowseSaveFailureLabel: View {
    let failure: EditNoteFlow.SaveFailure
    let place: String

    var body: some View {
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
        .accessibilityIdentifier("\(place).saveFailed")
    }
}

/// The preview's Front / Back control.
struct BrowsePreviewSidePicker: View {
    let preview: BrowseCardPreview
    let place: String

    var body: some View {
        Picker(selection: Binding(get: { preview.side }, set: { preview.selectSide($0) })) {
            Text("browse.inspector.preview.front", bundle: .module).tag(CardRenderSide.question)
            Text("browse.inspector.preview.back", bundle: .module).tag(CardRenderSide.answer)
        } label: { Text("browse.inspector.preview.side", bundle: .module) }
        .pickerStyle(.segmented)
        .labelsHidden()
        .fixedSize()
        .disabled(!preview.hasRequestedCard)
        .accessibilityIdentifier("\(place).preview.side")
    }
}

/// The preview's Play, when the card has sound, and "Card <i> of <k> ›",
/// which steps through the note's cards.
struct BrowsePreviewCardControls: View {
    let inspector: BrowseInspector
    let note: BrowseInspectorNote
    let place: String
    @Environment(\.locale) private var locale

    var body: some View {
        if inspector.preview.hasAudio {
            Button { inspector.preview.replay() } label: {
                Label { Text("browse.inspector.preview.play", bundle: .module) } icon: { Image(systemName: "speaker.wave.2") }
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .help(Text("browse.inspector.preview.play", bundle: .module))
            .accessibilityIdentifier("\(place).preview.play")
        }
        if note.cards.count > 1 {
            Button { inspector.showCard((note.cardIndex + 1) % note.cards.count) } label: {
                HStack(spacing: Spacing.xxSmall) {
                    Text(verbatim: BrowseInspectorText.card(note.cardIndex, of: note.cards.count, locale: locale))
                    Image(systemName: "chevron.right").imageScale(.small)
                }
            }
            .buttonStyle(.borderless)
            .accessibilityIdentifier("\(place).preview.nextCard")
        }
    }
}

/// A flag's name in a Flag menu: No Flag alone, a flag with its colour.
struct BrowseFlagLabel: View {
    let flag: UInt8
    let names: [String]
    let locale: Locale

    var body: some View {
        if flag == 0 {
            Text(verbatim: BrowseCommandText.flag(0, names: names, locale: locale))
        } else {
            Label { Text(verbatim: BrowseCommandText.flag(flag, names: names, locale: locale)) } icon: { BrowseFlagSymbol(flag: flag) }
        }
    }
}

/// Card Info for the card the touch note page shows (V14.3), presented by the
/// shell (`SheetRoute.browseCardInfo`). The model reads while the sheet shows;
/// the inspector's kept tab is left as it is.
public struct BrowseCardInfoSheet: View {
    private let model: BrowseModel
    private let close: () -> Void

    public init(model: BrowseModel, close: @escaping () -> Void) {
        self.model = model
        self.close = close
    }

    private var inspector: BrowseInspector { model.inspector }

    public var body: some View {
        NavigationStack {
            CardInfoView(model: inspector.cardInfo)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(action: close) { Text("browse.touch.done", bundle: .module) }
                    }
                }
        }
        // The inspector's card, whichever tab the inspector keeps: a replaced card moves the sheet too.
        .onChange(of: inspector.infoCard, initial: true) { _, card in
            inspector.cardInfo.active = true
            inspector.cardInfo.show(card: card)
        }
        .onDisappear { inspector.cardInfo.active = inspector.tab == .info }
    }
}
