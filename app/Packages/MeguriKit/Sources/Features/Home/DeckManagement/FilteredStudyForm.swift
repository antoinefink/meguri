import AppModel
import CoreBridge
import SwiftUI

/// F1/F6: the name and searches lead; preview delays appear only when needed.
public struct FilteredStudyForm: View {
    @Bindable private var model: FilteredStudyModel
    public init(model: FilteredStudyModel) { self.model = model }
    public var body: some View {
        StudyFormFrame(title: model.editingDeck == nil ? "Create Filtered Deck" : "Edit Filtered Deck",
                       model: model, id: "home.filteredStudy") {
            Section {
                StudyTextField("Name", text: $model.definition.name, id: "home.filteredStudy.name")
            }
            if !model.definition.terms.isEmpty {
                Section {
                    FilteredTermFields(term: $model.definition.terms[0], limit: $model.firstLimitText, id: "first")
                } header: { Text("First Search", bundle: .module) }
            }
            Section {
                Toggle(isOn: $model.usesSecondTerm) { Text("Use a second search", bundle: .module) }
                    .accessibilityIdentifier("home.filteredStudy.secondEnabled")
                if model.usesSecondTerm { FilteredTermFields(term: $model.secondTerm, limit: $model.secondLimitText, id: "second") }
            } header: { Text("Second Search", bundle: .module) }
            Section {
                Toggle(isOn: $model.definition.reschedule) { Text("Reschedule cards", bundle: .module) }
                    .accessibilityIdentifier("home.filteredStudy.reschedule")
                if !model.definition.reschedule {
                    StudyTextField("Again (seconds)", text: $model.againText, id: "home.filteredStudy.again")
                    StudyTextField("Hard (seconds)", text: $model.hardText, id: "home.filteredStudy.hard")
                    StudyTextField("Good (seconds)", text: $model.goodText, id: "home.filteredStudy.good")
                }
            } footer: {
                if !model.definition.reschedule {
                    Text("Preview preserves each card’s home schedule. A zero delay finishes the card; Easy always finishes.", bundle: .module)
                }
            }
        }
    }
}

private struct FilteredTermFields: View {
    @Binding var term: FilteredStudyTerm
    @Binding var limit: String
    let id: String
    private let orders: [LocalizedStringKey] = [
        "Oldest review first", "Random", "Shortest interval first", "Longest interval first", "Most lapses first",
        "Oldest note first", "Due first", "Newest note first", "Lowest retrievability first",
        "Highest retrievability first", "Relative overdueness"
    ]
    var body: some View {
        StudyTextField("Search", text: $term.search, multiline: true, id: "home.filteredStudy.\(id).search")
        StudyTextField("Card limit", text: $limit, id: "home.filteredStudy.\(id).limit")
        Picker(selection: $term.order) {
            ForEach(orders.indices, id: \.self) { index in Text(orders[index], bundle: .module).tag(UInt32(index)) }
            if term.order > 10 { Text("Unknown order", bundle: .module).tag(term.order) }
        } label: { Text("Order", bundle: .module) }
        .accessibilityIdentifier("home.filteredStudy.\(id).order")
    }
}

/// F5: only the chosen preset's inputs are shown; Core supplies availability and suggestions.
public struct CustomStudyForm: View {
    @Bindable private var model: FilteredStudyModel
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    private let modes: [LocalizedStringKey] = ["Adjust today’s new limit", "Adjust today’s review limit", "Forgotten cards",
        "Review ahead", "Preview recent new cards", "Study by state or tags"]
    private let states: [LocalizedStringKey] = ["New cards", "Due cards", "Previously introduced cards", "All cards (preview)"]
    public init(model: FilteredStudyModel) { self.model = model }
    public var body: some View {
        StudyFormFrame(title: "Custom Study", model: model, id: "home.customStudy") {
            Section {
                LabeledContent { Text(verbatim: model.sourceName) } label: { Text("Deck", bundle: .module) }
                    .accessibilityIdentifier("home.customStudy.deck")
                if dynamicTypeSize.isAccessibilitySize && (model.editingSetting == .new || model.editingSetting == .review) {
                    LabeledContent {
                        Text(modes[model.editingSetting == .new ? 0 : 1], bundle: .module)
                            .lineLimit(nil)
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("home.customStudy.mode")
                    } label: { Text("Study", bundle: .module) }
                } else {
                    Picker(selection: $model.modeIndex) {
                        ForEach(modes.indices.filter { model.editingSetting != .session || $0 >= 2 }, id: \.self) { index in Text(modes[index], bundle: .module).tag(index) }
                    } label: { Text("Study", bundle: .module) }
                    .disabled(model.editingSetting == .new || model.editingSetting == .review)
                    .accessibilityIdentifier("home.customStudy.mode")
                }
                if let defaults = model.defaults, model.modeIndex < 2 {
                    LabeledContent {
                        Text(model.modeIndex == 0 ? defaults.availableNew : defaults.availableReview, format: .number)
                    } label: { Text("Available cards before daily limits", bundle: .module) }
                    .accessibilityIdentifier("home.customStudy.available")
                }
                StudyAmountField(title: model.modeIndex < 2 ? (model.editingSetting == nil ? "Change in today’s limit" : "Today’s adjustment") : model.modeIndex == 5 ? "Card limit" : "Days",
                                 text: $model.amountText)
                if model.modeIndex == 2 { Text("Choose 1–30 days.", bundle: .module) }
            } footer: {
                if model.editingSetting != nil && model.modeIndex < 2 {
                    Text("Replaces this deck’s adjustment today. Reviews already recorded are kept.", bundle: .module)
                }
                if model.modeIndex < 2 { Text("Positive changes allow more cards today. Negative changes reduce today’s allowance.", bundle: .module) }
                if model.modeIndex == 2 || model.modeIndex == 4 || (model.modeIndex == 5 && model.stateIndex == 3) {
                    Text("Preview preserves each card’s home schedule.", bundle: .module)
                }
            }
            if model.modeIndex == 5 {
                Section {
                    Picker(selection: $model.stateIndex) {
                        ForEach(states.indices, id: \.self) { index in Text(states[index], bundle: .module).tag(index) }
                    } label: { Text("Card state", bundle: .module) }
                    .accessibilityIdentifier("home.customStudy.state")
                    StudyTextField("Include tags", text: $model.includeTags, multiline: true, id: "home.customStudy.includeTags")
                    StudyTextField("Exclude tags", text: $model.excludeTags, multiline: true, id: "home.customStudy.excludeTags")
                } footer: {
                    Text("Enter one complete tag per line. Match any included tag and exclude every excluded tag. Leave inclusions blank to include all tags.", bundle: .module)
                }
            }
        }
    }
}

/// Stack at accessibility sizes so the label keeps the full row width and the editor stays trailing.
private struct StudyAmountField: View {
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    let title: LocalizedStringKey
    @Binding var text: String

    var body: some View {
        #if os(macOS)
        StudyTextField(title, text: $text, id: "home.customStudy.amount")
        #else
        (dynamicTypeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .trailing))
            : AnyLayout(HStackLayout())) {
            Text(title, bundle: .module)
                .lineLimit(nil)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityHidden(true)
            // The same body font measures the widest signed daily adjustment at any text size.
            Text(verbatim: "-99999")
                .hidden()
                .accessibilityHidden(true)
                .fixedSize()
                .overlay(alignment: .trailing) {
                    TextField("", text: $text)
                        .multilineTextAlignment(.trailing)
                        .accessibilityLabel(Text(title, bundle: .module))
                        .accessibilityIdentifier("home.customStudy.amount")
                }
                .monospacedDigit()
        }
        .font(.body)
        #endif
    }
}

/// Touch fields keep their purpose visible after entry; long input gets the full row width.
private struct StudyTextField: View {
    let title: LocalizedStringKey
    @Binding var text: String
    let multiline: Bool
    let id: String

    init(_ title: LocalizedStringKey, text: Binding<String>, multiline: Bool = false, id: String) {
        self.title = title
        self._text = text
        self.multiline = multiline
        self.id = id
    }

    var body: some View {
        #if os(macOS)
        field
        #else
        if multiline {
            VStack(alignment: .leading) {
                Text(title, bundle: .module).accessibilityHidden(true)
                field.accessibilityLabel(Text(title, bundle: .module))
            }
        } else {
            LabeledContent {
                field.accessibilityLabel(Text(title, bundle: .module))
            } label: { Text(title, bundle: .module) }
        }
        #endif
    }

    @ViewBuilder private var field: some View {
        #if os(macOS)
        if multiline {
            TextField(text: $text, axis: .vertical) { Text(title, bundle: .module) }
                .accessibilityIdentifier(id)
        } else {
            TextField(text: $text) { Text(title, bundle: .module) }
                .accessibilityIdentifier(id)
        }
        #else
        if multiline {
            TextField("", text: $text, axis: .vertical)
                .accessibilityIdentifier(id)
        } else {
            TextField("", text: $text)
                .accessibilityIdentifier(id)
        }
        #endif
    }
}

private struct StudyFormFrame<Content: View>: View {
    let title: LocalizedStringKey
    @Bindable var model: FilteredStudyModel
    let id: String
    @ViewBuilder let content: () -> Content
    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading) {
            Text(title, bundle: .module).font(.headline)
            form
            HStack {
                cancel
                Spacer()
                confirm
            }
        }
        .padding()
        .presentationSizing(.form)
        .interactiveDismissDisabled(model.busy)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(id + ".sheet")
        #else
        NavigationStack {
            form.navigationTitle(Text(title, bundle: .module))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { cancel }
                    ToolbarItem(placement: .confirmationAction) { confirm }
                }
        }
        .interactiveDismissDisabled(model.busy)
        .accessibilityIdentifier(id + ".sheet")
        #endif
    }
    private var form: some View {
        Form {
            Group { content() }.disabled(!model.loaded || model.busy || model.needsRefresh || model.failure == .saved)
            if model.busy { ProgressView().accessibilityIdentifier(id + ".progress") }
            if let failure = model.failure {
                Section {
                    Text(message(failure), bundle: .module)
                        .accessibilityIdentifier(id + ".message")
                    if model.canSaveEmpty {
                        Button { model.confirmEmpty() } label: { Text("Save Empty Deck", bundle: .module) }
                            .accessibilityIdentifier(id + ".saveEmpty")
                    }
                    if !model.loaded && failure != .changed {
                        Button { model.load() } label: { Text("Try Again", bundle: .module) }
                            .disabled(model.busy)
                            .accessibilityIdentifier(id + ".retry")
                    }
                }
            }
        }
        .formStyle(.grouped)
    }
    private var cancel: some View {
        Button { model.cancel() } label: { Text(model.failure == .saved ? "Close" : "Cancel", bundle: .module) }
            .keyboardShortcut(.cancelAction)
            .disabled(model.busy)
            .accessibilityIdentifier(id + ".cancel")
    }
    private var confirm: some View {
        Button {
            if model.failure == .saved { model.cancel() }
            else if model.needsRefresh { model.refresh() } else { model.submit() }
        } label: {
            Text(model.failure == .saved ? "Done" : model.needsRefresh ? "Refresh Decks" : model.sourceDeck != nil ? "Apply" : "Save and Build", bundle: .module)
        }
        .keyboardShortcut(.defaultAction)
        .disabled(!model.canSubmit && !model.needsRefresh && model.failure != .saved)
        .accessibilityIdentifier(id + ".save")
    }
    private func message(_ failure: FilteredStudyModel.Failure) -> LocalizedStringKey {
        switch failure {
        case .load: "Couldn’t read study settings. Try again."
        case .changed: "Study settings changed. Close and reopen Custom Study."
        case .write: "Couldn’t apply study settings. Check the name, search and amounts. No eligible cards may match. A normal deck with the session’s name must be renamed first."
        case .noMatches:
            model.sourceDeck == nil
                ? "No eligible cards matched. Edit the search or choose Save Empty Deck. The previous deck is unchanged."
                : "No eligible cards matched. Edit the study choices and try again. The previous session is unchanged."
        case .refresh: "The change was saved. Refresh decks to continue."
        case .saved: "The change was saved. Close this sheet to continue."
        }
    }
}

/// Shared by Home and Browse; an operation only publishes feedback to its current route.
public struct FilteredStudyFeedback: ViewModifier {
    @Bindable var model: FilteredStudyModel
    public init(model: FilteredStudyModel) { self.model = model }
    public func body(content: Content) -> some View {
        content.alert(Text(model.operationNeedsRefresh ? "Study Deck Updated" : "Couldn’t Update Study Deck", bundle: .module), isPresented: $model.operationFailed) {
            if model.operationNeedsRefresh {
                Button { model.refreshOperation() } label: { Text("Refresh Decks", bundle: .module) }
            }
            Button(role: .cancel) {} label: { Text("OK", bundle: .module) }
        } message: {
            Text(model.operationNeedsRefresh
                 ? "The change was saved. Refresh decks to continue."
                 : "Try again, or edit the search and card limits.", bundle: .module)
        }
    }
}

struct FilteredDeckActions: View {
    let collection: ReviewCollection
    let deck: Int64
    var body: some View {
        Button { collection.filteredStudy.edit(deck) } label: {
            Label { Text("Edit Filtered Deck", bundle: .module) } icon: { Image(systemName: "pencil") }
        }
        #if os(macOS)
        .keyboardShortcut("o", modifiers: [.command, .option])
        #endif
        .disabled(!collection.filteredStudy.canEdit(deck))
        .accessibilityIdentifier("home.filteredDeck.edit.\(deck)")
        Button { collection.filteredStudy.rebuild(deck) } label: {
            Label { Text("Rebuild", bundle: .module) } icon: { Image(systemName: "arrow.clockwise") }
        }
        .disabled(!collection.filteredStudy.canEdit(deck))
        .accessibilityIdentifier("home.filteredDeck.rebuild.\(deck)")
        Button { collection.filteredStudy.empty(deck) } label: {
            Label { Text("Empty", bundle: .module) } icon: { Image(systemName: "tray") }
        }
        .disabled(!collection.filteredStudy.canEdit(deck))
        .accessibilityIdentifier("home.filteredDeck.empty.\(deck)")
    }
}

/// The app menu shares this feature's translated catalog with both package forms.
public enum StudyCommandText {
    public static var create: String { String(localized: "Create Filtered Deck", bundle: .module) }
    public static var edit: String { String(localized: "Edit Filtered Deck", bundle: .module) }
    public static var custom: String { String(localized: "Custom Study", bundle: .module) }
    public static var rebuild: String { String(localized: "Rebuild", bundle: .module) }
    public static var empty: String { String(localized: "Empty", bundle: .module) }
}


/// R4: recorded settings only; saved positive suggestions are not active state.
struct ActiveCustomStudySection: View {
    let model: FilteredStudyModel
    let page: ReviewCollection.DeckPageRefreshRequest
    let active: ActiveCustomStudy
    var body: some View {
        Section {
            if let amount = active.newAmount { daily("New cards today", amount: amount, setting: .new, id: "new") }
            if let amount = active.reviewAmount { daily("Reviews today", amount: amount, setting: .review, id: "review") }
            if active.sessionDeck != nil {
                VStack(alignment: .leading) {
                    Text("Custom Study Session", bundle: .module)
                        .accessibilityIdentifier("home.customStudy.active.session")
                    controls(.session, id: "session")
                }
            }
        } header: {
            Text("Custom Study", bundle: .module)
                .accessibilityIdentifier("home.customStudy.active")
        }
        footer: {
            if active.newAmount != nil || active.reviewAmount != nil {
                Text("These changes apply today.", bundle: .module)
            }
        }
    }
    private func daily(_ title: LocalizedStringKey, amount: Int32, setting: FilteredStudyModel.ActiveSetting, id: String) -> some View {
        VStack(alignment: .leading) {
            LabeledContent {
                Text(amount, format: .number.sign(strategy: .always()))
            } label: { Text(title, bundle: .module) }
            .accessibilityIdentifier("home.customStudy.active." + id)
            controls(setting, id: id)
        }
    }
    private func actionLabel(_ setting: FilteredStudyModel.ActiveSetting, clear: Bool) -> LocalizedStringKey {
        switch setting {
        case .new: clear ? "Clear new card adjustment" : "Edit new card adjustment"
        case .review: clear ? "Clear review adjustment" : "Edit review adjustment"
        case .session: clear ? "Clear Custom Study Session" : "Edit Custom Study Session"
        }
    }
    private func controls(_ setting: FilteredStudyModel.ActiveSetting, id: String) -> some View {
        HStack {
            Button { model.editActive(page, setting: setting, expected: active) } label: { Text("Edit", bundle: .module) }
                .accessibilityLabel(Text(actionLabel(setting, clear: false), bundle: .module))
                .accessibilityIdentifier("home.customStudy.active." + id + ".edit")
            Button { model.clearActive(page, setting: setting, expected: active) } label: { Text("Clear", bundle: .module) }
                .accessibilityLabel(Text(actionLabel(setting, clear: true), bundle: .module))
                .accessibilityIdentifier("home.customStudy.active." + id + ".clear")
        }
        .buttonStyle(.borderless)
        .disabled(!model.canCustom(page.deckID))
    }
}
