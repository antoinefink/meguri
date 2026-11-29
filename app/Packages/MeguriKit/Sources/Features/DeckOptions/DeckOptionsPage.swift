import AppModel
import CoreBridge
import DesignSystem
import SwiftUI
#if os(macOS)
import AppKit
#endif

/// The Deck Options page (`native-interface-contract` N20.9, `sched/deck-options`
/// O17, strings `decks/deck-options-strings` K6 and K10; owner's picks 1B, 2C,
/// 3B and 4A). The shell pushes it in place of the deck page and passes
/// `onClose`, which returns to the deck page after a save, a discard or the end
/// of the draft. Its section rows push the section pages; Save here saves them all.
public struct DeckOptionsPage: View {
    @Bindable private var model: DeckOptionsPageModel
    private let onClose: () -> Void
    @FocusState private var focused: DeckOptionsPageRow?
    @Environment(\.locale) private var locale
    #if os(macOS)
    /// app/AGENTS.md: no alert while the app is hidden; a save that fails
    /// then keeps its failure in the model until the app shows again.
    @State private var appVisible = !NSApplication.shared.isHidden
    #else
    private let appVisible = true
    #endif

    public init(model: DeckOptionsPageModel, onClose: @escaping () -> Void) {
        self.model = model
        self.onClose = onClose
    }

    public var body: some View {
        content
            .navigationTitle(Text("deckOptions.v1.title", bundle: .module))
            #if os(macOS)
            .navigationSubtitle(DeckOptionsStrings.path(model.deckName))
            .onExitCommand { leave() }
            #endif
            .toolbar { toolbar }
            // N20.9: while the draft differs, Cancel replaces back and swipe back is off.
            .navigationBarBackButtonHidden(model.hasChanges || model.phase == .saving)
            .confirmationDialog(Text("deckOptions.discard.title", bundle: .module), isPresented: Binding(
                get: { model.confirmingDiscard }, set: { if !$0 { model.keepEditing() } }), titleVisibility: .visible) {
                Button(role: .destructive) { model.discardChanges() } label: { Text("deckOptions.discard.discard", bundle: .module) }
                Button(role: .cancel) { model.keepEditing() } label: { Text("deckOptions.discard.keepEditing", bundle: .module) }
            }
            .alert(Text("deckOptions.saveFailed.title", bundle: .module), isPresented: Binding(
                get: { appVisible && model.saveFailure != nil }, set: { if !$0, appVisible { model.saveFailure = nil } })) {
                Button(role: .cancel) { model.saveFailure = nil } label: { Text("deckOptions.saveFailed.ok", bundle: .module) }
            } message: {
                switch model.saveFailure {
                case .busy?: Text("deckOptions.saveFailed.busy", bundle: .module)
                case .invalid?: Text("deckOptions.saveFailed.invalid", bundle: .module)
                default: Text("deckOptions.saveFailed.failed", bundle: .module)
                }
            }
            #if os(macOS)
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didHideNotification)) { _ in appVisible = false }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didUnhideNotification)) { _ in appVisible = true }
            #endif
            .onChange(of: model.outcome) { _, outcome in
                // The model already returned to the deck page; the view only acknowledges.
                guard outcome != nil else { return }
                model.acknowledgeOutcome()
                onClose()
            }
            .onChange(of: focused) { previous, _ in
                if let previous { model.commit(previous) }
            }
            .onAppear { model.locale = locale }
            // A clean draft changed elsewhere while the collection was busy is read again once it is free.
            .onChange(of: model.pendingReloadAdmitted) { _, admitted in if admitted { model.reloadIfPending() } }
    }

    @ViewBuilder private var content: some View {
        switch model.phase {
        case .unavailable(let failure):
            ContentUnavailableView {
                Label { Text("deckOptions.unavailable.title", bundle: .module) } icon: { Image(systemName: "gearshape") }
            } description: {
                switch failure {
                case .notFound: Text("deckOptions.unavailable.notFound", bundle: .module)
                case .filtered: Text("deckOptions.unavailable.filtered", bundle: .module)
                case .failed: Text("deckOptions.unavailable.failed", bundle: .module)
                }
            } actions: {
                if failure == .failed {
                    Button { model.reload() } label: { Text("deckOptions.unavailable.tryAgain", bundle: .module) }
                        .accessibilityIdentifier("deckOptions.options.tryAgain")
                }
            }
        case .loading where model.presets.isEmpty, .closed:
            form.redacted(reason: .placeholder).disabled(true)
        case .loading:
            // A clean draft read again after a change elsewhere keeps its rows.
            form.disabled(true)
        case .editing, .saving:
            form.disabled(model.phase == .saving || model.addingPreset)
        }
    }

    private var form: some View {
        Form {
            statusRows
            Section {
                #if os(macOS)
                ViewThatFits(in: .horizontal) {
                    HStack { presetPicker; newPresetButton }
                    VStack(alignment: .leading) { presetPicker; newPresetButton }
                }
                #else
                // On touch the menu's value and New Preset sat flush on one line:
                // New Preset is a row of its own, as Settings lists an action.
                presetPicker
                newPresetButton
                #endif
            } footer: {
                Text(DeckOptionsStrings.presetFooter(count: model.selectedUseCount, locale: locale))
                    .accessibilityIdentifier("deckOptions.options.presetFooter")
                if model.presetMissing {
                    Text("deckOptions.preset.missing", bundle: .module)
                        .accessibilityIdentifier("deckOptions.options.presetMissing")
                }
                if model.presetValidationFailed {
                    Text("deckOptions.preset.validationFailed", bundle: .module)
                        .accessibilityIdentifier("deckOptions.options.presetValidationFailure")
                }
            }
            Section {
                DeckOptionRow(model: model, row: .newPerDay, focus: $focused)
                DeckOptionRow(model: model, row: .reviewsPerDay, focus: $focused)
            } header: {
                Text("deckOptions.v1.section.dailyLimits", bundle: .module)
                    .accessibilityIdentifier("deckOptions.options.limitsHeader")
            }
            Section {
                DeckOptionRow(model: model, row: .desiredRetention, focus: $focused)
            } header: {
                Text("deckOptions.v1.section.memory", bundle: .module)
                    .accessibilityIdentifier("deckOptions.options.memoryHeader")
            } footer: {
                Text("deckOptions.v1.desiredRetentionFooter", bundle: .module)
                    .accessibilityIdentifier("deckOptions.options.memoryFooter")
            }
            Section {
                ForEach(DeckOptionsSection.allCases, id: \.self) { section in sectionRow(section) }
            }
        }
        .formStyle(.grouped)
    }

    /// 4A and N11.9: a change made elsewhere, or why Save is unavailable, as
    /// plain rows at the top of the form.
    @ViewBuilder private var statusRows: some View {
        if model.changedElsewhere {
            Section {
                Text("deckOptions.changed.title", bundle: .module)
                    .accessibilityIdentifier("deckOptions.options.changedElsewhere")
                HStack {
                    Button { model.reload() } label: { Text("deckOptions.changed.reload", bundle: .module) }
                        .disabled(!model.canReload)
                        .accessibilityIdentifier("deckOptions.options.changedElsewhere.reload")
                    Spacer()
                    // An edit the core refused cannot be kept: only Reload brings them back in step.
                    if !model.draftOutOfStep {
                        Button { model.keepDraftOverChange() } label: { Text("deckOptions.changed.keepEditing", bundle: .module) }
                            .accessibilityIdentifier("deckOptions.options.changedElsewhere.keepEditing")
                    }
                }
                // Two actions in one row: each its own target.
                .buttonStyle(.borderless)
            }
        } else if let blocker = model.saveBlocker {
            Section {
                Text(verbatim: DeckOptionsStrings.blocker(blocker, locale: locale))
                    .accessibilityIdentifier("deckOptions.options.saveBlocked")
            }
        }
    }

    @ViewBuilder private func sectionRow(_ section: DeckOptionsSection) -> some View {
        if let deck = model.deckID {
            let summary = DeckOptionsStrings.summary(section, model: model, locale: locale)
            let error = model.hasError(in: section)
            NavigationLink(value: Destination.deckOptionsSection(DeckID(deck), section)) {
                LabeledContent {
                    HStack {
                        if error { IssueSymbol(severity: .error).accessibilityHidden(true) }
                        // Advanced has no summary: the chevron alone.
                        if !summary.isEmpty { Text(verbatim: summary) }
                    }
                } label: {
                    Text(DeckOptionsStrings.sectionKey(section), bundle: .module)
                }
            }
            // O17.1: the row's value says first that its page holds an error.
            .accessibilityValue(Text(verbatim: [error ? DeckOptionsStrings.hasError(locale: locale) : "", summary]
                .filter { !$0.isEmpty }.joined(separator: ", ")))
            .accessibilityIdentifier("deckOptions.options.section.\(section.rawValue)")
        }
    }

    private var presetPicker: some View {
        Picker(selection: Binding(get: { model.selectedPreset }, set: { model.selectPreset($0) })) {
            ForEach(model.presets) { preset in
                Text(DeckOptionsStrings.usedBy(name: preset.name, count: model.useCount(preset), locale: locale))
                    .tag(preset.id)
            }
        } label: {
            Text("deckOptions.v1.preset", bundle: .module)
        } currentValueLabel: {
            Text(model.selected?.name ?? "").truncationMode(.middle)
        }
        .pickerStyle(.menu)
        // An error in the selected preset is fixed before another is chosen.
        .disabled(!model.canSwitchPreset)
        .accessibilityIdentifier("deckOptions.options.presetPicker")
    }

    private var newPresetButton: some View {
        Button { model.beginNewPreset() } label: { Text("deckOptions.preset.new", bundle: .module) }
            .disabled(!model.canSwitchPreset || model.selectingPreset)
            .accessibilityIdentifier("deckOptions.options.newPreset")
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .confirmationAction) {
            if model.phase == .saving {
                ProgressView()
            } else {
                // O15.3: ⌘↩ here; ⌘S is File › Save, which saves this draft too.
                Button { model.save() } label: { Text("deckOptions.v1.save", bundle: .module) }
                    .disabled(!model.canSave)
                    .keyboardShortcut(.return, modifiers: .command)
                    .accessibilityIdentifier("deckOptions.options.save")
            }
        }
        if model.hasChanges {
            ToolbarItem(placement: .cancellationAction) {
                Button { leave() } label: { Text("deckOptions.cancel", bundle: .module) }
                    .disabled(model.phase == .saving)
                    .accessibilityIdentifier("deckOptions.options.cancel")
            }
        }
    }

    private func leave() {
        if let focused { model.commit(focused) }
        model.requestLeave()
    }
}
