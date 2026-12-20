import AppModel
import CoreBridge
import DesignSystem
import SwiftUI

/// Edit Template (`notetypes/workspace` W17; native-interface-contract N34):
/// one card type's Front, Back and Styling beside the card they make, opened
/// from the card itself. The Note Types workspace's own editor column and
/// preview, on its draft: the same Save, Revert and live issues.
///
/// - **Mac.** A window of its own: the code on the left, the card on the
///   right, Revert and Save in the toolbar, then Open in Note Types.
/// - **iPad.** The same halves over the app, with Close and Save in the bar.
/// - **iPhone.** The card above the code; the handle between them shares the
///   height. In landscape and at the largest text sizes one of them shows at
///   a time, chosen with Template | Preview.
public struct TemplateEditorView: View {
    @Bindable private var flow: TemplateEditorFlow
    private let openNoteTypes: (() -> Bool)?
    private let close: () -> Void
    @Environment(\.locale) private var locale
    @State private var jobShown = SaveJobShown()
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    /// The card's share of the height on iPhone, set by the handle.
    @State private var previewShare: CGFloat = 0.42
    @GestureState private var dragStart: CGFloat?
    @State private var showsPreview = false
    #endif

    /// `openNoteTypes` shows the Note Types section on this note type, true
    /// once it did (nil where the layout has no section to show); `close`
    /// closes the window or the cover (the flow asks first, when it must).
    public init(flow: TemplateEditorFlow, openNoteTypes: (() -> Bool)?, close: @escaping () -> Void) {
        self.flow = flow
        self.openNoteTypes = openNoteTypes
        self.close = close
    }

    private var model: NoteTypesModel { flow.noteTypes }
    private var id: Int64? { model.selection }

    public var body: some View {
        #if os(macOS)
        page
        #else
        NavigationStack { page }
        #endif
    }

    private var page: some View {
        content
            .navigationTitle(Text(verbatim: title))
            .navigationSubtitle(Text(verbatim: subtitle))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar { toolbar }
            .task(id: model.progress?.notetypeId) { await SaveJobShown.follow(model.progress?.notetypeId, into: $jobShown) }
            .confirmationDialog(Text("noteTypes.discard.title", bundle: .module), isPresented: confirmingRevert, titleVisibility: .visible) {
                Button(role: .destructive) { if let id { model.revert(id) } } label: { Text("noteTypes.discard.discard", bundle: .module) }
                Button(role: .cancel) { model.confirmingRevert = false } label: { Text("noteTypes.discard.keepEditing", bundle: .module) }
            }
            // D4's question about this note type shows over the editor, not the main window.
            .sheet(isPresented: $flow.questionShown) { NoteTypeSaveSheet(model: model) }
            .alert(Text(verbatim: NoteTypesStrings.closeTitle(name, locale: locale)), isPresented: $flow.closeAsked) {
                Button { flow.saveAndClose() } label: { Text("noteTypes.save", bundle: .module) }
                    .disabled(!(id.map(model.canSave) ?? false))
                Button(role: .destructive) { flow.discardAndClose() } label: { Text("noteTypes.templateEditor.dontSave", bundle: .module) }
                Button(role: .cancel) { flow.keepEditing() } label: { Text("noteTypes.templateEditor.cancel", bundle: .module) }
            } message: {
                Text("noteTypes.templateEditor.closeMessage", bundle: .module)
            }
            .modifier(SaveOutcomeAlerts(model: model))
            .onChange(of: saveState) { flow.saveStateChanged() }
            .onChange(of: model.saveEnded) { flow.saveStateChanged() }
            .onChange(of: flow.closeRequests) { close() }
            #if os(macOS)
            .background {
                // ⌘S saves, as File › Save does in the main window (N4).
                Button("") { save() }
                    .keyboardShortcut("s", modifiers: .command)
                    .disabled(!canSave)
                    .opacity(0)
                    .accessibilityHidden(true)
            }
            #else
            // The cover ends only by Close (which asks first) or Save.
            .interactiveDismissDisabled(true)
            .onDisappear { flow.closed() }
            #endif
            // A container: on iOS an identifier on the page alone would replace its controls' own.
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("noteTypes.templateEditor.screen")
    }

    // MARK: The content

    @ViewBuilder private var content: some View {
        if let id, model.draft(id) != nil {
            editor(id)
        } else {
            DelayedProgress()
        }
    }

    @ViewBuilder private func editor(_ id: Int64) -> some View {
        #if os(macOS)
        HSplitView {
            NoteTypeTemplateEditorColumn(model: model, id: id, cardTypeMenu: true)
                .frame(minWidth: ContentWidth.primaryAction, idealWidth: Self.editorIdeal, maxWidth: .infinity, maxHeight: .infinity)
            NoteTypePreviewPane(model: model, id: id)
                .frame(minWidth: NoteTypePreviewLayout.previewMinimum, idealWidth: NoteTypePreviewLayout.previewIdeal,
                       maxWidth: .infinity, maxHeight: .infinity)
        }
        #else
        // One arrangement for every size: the code view keeps its identity (its
        // caret and undo) when the phone turns or the iPad window is resized.
        let arrangement = arrangement
        VStack(spacing: .zero) {
            if arrangement == .overlaid {
                // Too short, or text too large, for both: one at a time.
                Picker(selection: $showsPreview) {
                    Text("noteTypes.templateEditor.template", bundle: .module).tag(false)
                    Text("noteTypes.templateEditor.preview", bundle: .module).tag(true)
                } label: {
                    Text("noteTypes.templateEditor.shows", bundle: .module)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .padding(.horizontal, Spacing.medium)
                .padding(.bottom, Spacing.xSmall)
                .accessibilityIdentifier("noteTypes.templateEditor.shows")
            }
            Divider()
            GeometryReader { geometry in
                // The handle's own height is neither the card's nor the code's.
                let height = max(geometry.size.height - Spacing.medium, 0)
                let codeHidden = arrangement == .overlaid && showsPreview
                let cardHidden = arrangement == .overlaid && !showsPreview
                TemplateEditorArrangement(arrangement: arrangement, previewHeight: Self.previewHeight(share: previewShare, of: height),
                                          handleHeight: Spacing.medium) {
                    NoteTypeTemplateEditorColumn(model: model, id: id, cardTypeMenu: true)
                        .opacity(codeHidden ? 0 : 1)
                        .allowsHitTesting(!codeHidden)
                        .accessibilityHidden(codeHidden)
                    // The card can go while hidden (its page renders again when shown):
                    // only the code must keep its identity. VoiceOver would otherwise find both.
                    if cardHidden {
                        Color.clear
                    } else {
                        NoteTypePreviewPane(model: model, id: id)
                    }
                    TemplateEditorSeparator(arrangement: arrangement) { handle(height: height) }
                        .zIndex(1)
                }
            }
        }
        #endif
    }

    #if os(macOS)
    private static let editorIdeal: CGFloat = 480
    #endif

    #if os(iOS)
    /// iPad and the opened Duo: halves; too short or text too large for both:
    /// one at a time; otherwise (iPhone) the card above the code.
    private var arrangement: TemplateEditorArrangement.Kind {
        if horizontalSizeClass == .regular && verticalSizeClass != .compact { return .halves }
        if verticalSizeClass == .compact || dynamicTypeSize.isAccessibilitySize { return .overlaid }
        return .stacked
    }

    /// The card keeps at least a strip, the code at least a few lines.
    static func previewHeight(share: CGFloat, of height: CGFloat) -> CGFloat {
        let minimum: CGFloat = 120
        guard height > 2 * minimum else { return max(height / 2, 0) }
        return min(max(height * share, minimum), height - minimum)
    }

    /// The handle between the card and the code: a drag shares the height.
    private func handle(height: CGFloat) -> some View {
        ZStack {
            Rectangle()
                .fill(.background.secondary)
            Capsule()
                .fill(.tertiary)
                .frame(width: Spacing.xxLarge, height: Spacing.xxSmall)
        }
        .frame(height: Spacing.medium)
        .overlay(alignment: .top) { Divider() }
        .overlay(alignment: .bottom) { Divider() }
        .contentShape(Rectangle().inset(by: -Spacing.small))
        .gesture(
            // The share when the drag began; a cancelled drag forgets it too.
            DragGesture(minimumDistance: 1, coordinateSpace: .global)
                .updating($dragStart) { _, start, _ in if start == nil { start = previewShare } }
                .onChanged { value in
                    guard height > 0 else { return }
                    let start = dragStart ?? previewShare
                    previewShare = min(max(start + value.translation.height / height, 0.15), 0.85)
                }
        )
        .accessibilityElement()
        .accessibilityLabel(Text("noteTypes.templateEditor.divider", bundle: .module))
        .accessibilityValue(Text(previewShare, format: .percent.precision(.fractionLength(0))))
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: previewShare = min(previewShare + 0.1, 0.85)
            case .decrement: previewShare = max(previewShare - 0.1, 0.15)
            @unknown default: break
            }
        }
        .accessibilityIdentifier("noteTypes.templateEditor.divider")
    }
    #endif

    // MARK: The toolbar

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        #if os(macOS)
        NoteTypeSaveToolbar(model: model, running: jobShown.running(in: model))
        if openNoteTypes != nil { ToolbarItem(placement: .primaryAction) { openNoteTypesButton } }
        #else
        ToolbarItem(placement: .cancellationAction) {
            Button { if flow.requestClose() { close() } } label: {
                Label { Text("noteTypes.templateEditor.close", bundle: .module) } icon: { Image(systemName: "xmark") }
            }
            .accessibilityIdentifier("noteTypes.templateEditor.close")
        }
        ToolbarItem(placement: .primaryAction) {
            Menu {
                Button { model.confirmingRevert = true } label: {
                    Label { Text("noteTypes.revert", bundle: .module) } icon: { Image(systemName: "arrow.uturn.backward") }
                }
                .disabled(!(id.map { model.isEdited($0) && model.editable($0) } ?? false))
                .accessibilityIdentifier("noteTypes.templateEditor.revert")
                if openNoteTypes != nil { openNoteTypesButton }
            } label: {
                Label { Text("noteTypes.templateEditor.more", bundle: .module) } icon: { Image(systemName: "ellipsis") }
            }
            .accessibilityIdentifier("noteTypes.templateEditor.more")
        }
        ToolbarItem(placement: .confirmationAction) {
            if let running = jobShown.running(in: model) {
                ProgressView()
                    .accessibilityLabel(Text("noteTypes.saving", bundle: .module))
                    .accessibilityValue(Text(verbatim: SaveStatusView.text(running.progress, locale: locale)))
                    .accessibilityIdentifier("noteTypes.templateEditor.progress")
            } else {
                Button { save() } label: {
                    Label { Text(saveAsks ? "noteTypes.saveAsks" : "noteTypes.save", bundle: .module) } icon: { Image(systemName: "checkmark") }
                }
                .disabled(!canSave)
                .accessibilityIdentifier("noteTypes.templateEditor.save")
            }
        }
        #endif
    }

    private var openNoteTypesButton: some View {
        Button {
            // The draft goes on in the section; the editor closes without asking.
            if openNoteTypes?() == true { flow.handOff() }
        } label: {
            Label { Text("noteTypes.templateEditor.openInNoteTypes", bundle: .module) } icon: { Image(systemName: "rectangle.stack") }
        }
        .help(Text("noteTypes.templateEditor.openInNoteTypes", bundle: .module))
        .accessibilityIdentifier("noteTypes.templateEditor.openInNoteTypes")
    }

    // MARK: State

    private var name: String { id.flatMap { model.draft($0)?.name ?? model.item($0)?.name } ?? "" }

    /// "Card 1 · Standard": the card type, then its note type.
    private var title: String {
        guard let id, let row = model.shownCard(id), let card = model.draft(id)?.cardRow(row)?.name else {
            return NoteTypesStrings.text("noteTypes.templateEditor.windowTitle", locale: locale)
        }
        return NoteTypesStrings.templateEditorTitle(card: card, notetype: name, locale: locale)
    }

    /// "Used by 17,589 cards": every card this card type's template draws,
    /// so a change is never mistaken for one card's.
    private var subtitle: String {
        guard let id, let row = model.shownCard(id), let line = model.draft(id)?.cardRow(row),
              let cards = model.cardCount(id, row: line) else { return "" }
        return NoteTypesStrings.usedBy(cards: cards, locale: locale)
    }

    private var canSave: Bool { id.map(model.canSave) ?? false }
    private var saveAsks: Bool { id.map(model.saveAsks) ?? false }

    private func save() {
        guard let id, model.canSave(id) else { return }
        model.save(id)
    }

    private var confirmingRevert: Binding<Bool> {
        Binding(get: { model.confirmingRevert }, set: { model.confirmingRevert = $0 })
    }

    /// What a save that is under way looks like, for closing after Save.
    private var saveState: SaveState {
        SaveState(progress: model.progress?.notetypeId, asking: model.question != nil, preparing: model.preparing)
    }

    private struct SaveState: Equatable {
        let progress: Int64?
        let asking: Bool
        let preparing: Int64?
    }
}

#if os(iOS)
/// Places Edit Template's code, card and separator (in that order) for each
/// arrangement, so the code view stays the same view as the arrangement changes.
struct TemplateEditorArrangement: Layout {
    enum Kind: Equatable {
        /// iPhone: the card above the code, the handle between them.
        case stacked
        /// iPad: the code and the card side by side, half each (N22.7).
        case halves
        /// One at a time, in the same place.
        case overlaid
    }

    let arrangement: Kind
    let previewHeight: CGFloat
    let handleHeight: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard subviews.count == 3 else { return }
        let code = subviews[0], card = subviews[1], separator = subviews[2]
        switch arrangement {
        case .stacked:
            card.place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: previewHeight))
            separator.place(at: CGPoint(x: bounds.minX, y: bounds.minY + previewHeight),
                            proposal: ProposedViewSize(width: bounds.width, height: handleHeight))
            let top = bounds.minY + previewHeight + handleHeight
            code.place(at: CGPoint(x: bounds.minX, y: top), proposal: ProposedViewSize(width: bounds.width, height: max(bounds.maxY - top, 0)))
        case .halves:
            let line = separator.sizeThatFits(ProposedViewSize(width: nil, height: bounds.height)).width
            let half = max((bounds.width - line) / 2, 0)
            code.place(at: bounds.origin, proposal: ProposedViewSize(width: half, height: bounds.height))
            separator.place(at: CGPoint(x: bounds.minX + half, y: bounds.minY), proposal: ProposedViewSize(width: line, height: bounds.height))
            card.place(at: CGPoint(x: bounds.minX + half + line, y: bounds.minY), proposal: ProposedViewSize(width: half, height: bounds.height))
        case .overlaid:
            let all = ProposedViewSize(bounds.size)
            code.place(at: bounds.origin, proposal: all)
            card.place(at: bounds.origin, proposal: all)
            separator.place(at: bounds.origin, proposal: .zero)
        }
    }
}

/// The line between the code and the card: the handle when stacked, a
/// divider beside the halves, nothing when one shows at a time.
struct TemplateEditorSeparator<Handle: View>: View {
    let arrangement: TemplateEditorArrangement.Kind
    @ViewBuilder let handle: () -> Handle

    var body: some View {
        ZStack {
            switch arrangement {
            case .stacked: handle()
            // A divider in an HStack is vertical.
            case .halves: HStack(spacing: .zero) { Divider() }
            case .overlaid: Color.clear.frame(width: 0, height: 0)
            }
        }
    }
}
#endif

