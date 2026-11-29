import AppModel
import CoreBridge
import DesignSystem
import SwiftUI
#if os(macOS)
import AppKit
#endif

/// One option's row or rows, by the way it is edited (N20.9, owner's picks 1B and 3B).
struct DeckOptionRow: View {
    @Bindable var model: DeckOptionsPageModel
    let row: DeckOptionsPageRow
    let focus: FocusState<DeckOptionsPageRow?>.Binding
    @Environment(\.locale) private var locale

    var body: some View {
        switch row.kind {
        case .integer, .seconds, .percent, .steps:
            if row.isScoped {
                ScopedNumberRow(model: model, row: row, focus: focus)
            } else {
                #if os(iOS)
                if DeckOptionsStrings.descriptionCatalogKey(row) != nil {
                    DescribedFieldRow(row: row) { fieldContent }
                } else {
                    LabeledContent { fieldContent } label: { optionLabel(row) }
                }
                #else
                LabeledContent { fieldContent } label: { optionLabel(row) }
                #endif
            }
            IssueLines(model: model, row: row)
        case .choice:
            ChoiceRow(model: model, row: row)
            IssueLines(model: model, row: row)
        case .toggle:
            Toggle(isOn: Binding(get: { model.isOn(row) }, set: { model.setOn(row, $0) })) {
                optionLabel(row)
            }
            // Reached by the controls rotor or by Tab, a global option still says so (K10).
            .accessibilityHint(row.global ? Text("deckOptions.allDecks.hint", bundle: .module) : Text(verbatim: ""))
            .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue)")
        case .date:
            IgnoreDateRows(model: model)
        }
    }
}

extension DeckOptionRow {
    /// A field row's control: the field, the percentage's stepper, the unit.
    @ViewBuilder fileprivate var fieldContent: some View {
        HStack {
            DeckOptionTextField(model: model, row: row, focus: focus)
            if row.kind == .percent { PercentStepper(model: model, row: row) }
            if let unit = DeckOptionsStrings.unit(row, value: model.value(row), locale: locale) {
                Text(verbatim: unit)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue).unit")
            }
        }
    }
}

#if os(iOS)
/// A field row with a description at compact width. `LabeledContent` puts
/// its value under a label that wraps, so the field would leave the trailing
/// edge where the toggles of the same page keep theirs; this row keeps the
/// label and its description leading and the control trailing, centred as
/// a toggle's switch is, and stacks them only at accessibility text sizes,
/// as the system's rows do.
private struct DescribedFieldRow<Content: View>: View {
    let row: DeckOptionsPageRow
    @ViewBuilder let content: Content
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
        layout {
            VStack(alignment: .leading) {
                Text(DeckOptionsStrings.optionKey(row), bundle: .module)
                if let description = DeckOptionsStrings.descriptionCatalogKey(row) {
                    Text(LocalizedStringKey(description), bundle: .module)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue).description")
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            content
        }
    }
}
#endif

/// An option's name and, on the Advanced page, the line under it that says
/// what the option does. A second text in a form row's label is the system's
/// subtitle, in the secondary style, as System Settings explains a row.
@ViewBuilder private func optionLabel(_ row: DeckOptionsPageRow) -> some View {
    Text(DeckOptionsStrings.optionKey(row), bundle: .module)
    if let description = DeckOptionsStrings.descriptionCatalogKey(row) {
        Text(LocalizedStringKey(description), bundle: .module)
            .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue).description")
    }
}

/// A numeric or steps field, trailing in its row at a value's width.
struct DeckOptionTextField: View {
    @Bindable var model: DeckOptionsPageModel
    let row: DeckOptionsPageRow
    let focus: FocusState<DeckOptionsPageRow?>.Binding
    /// Four digits and a margin at the body size (`range` tops at 9999).
    @ScaledMetric(relativeTo: .body) private var numberWidth: CGFloat = 64
    /// A few steps ("1m 10m 1h") at the body size.
    @ScaledMetric(relativeTo: .body) private var stepsWidth: CGFloat = 132
    @Environment(\.locale) private var locale

    var body: some View {
        TextField(text: Binding(get: { model.fieldText[row] ?? "" }, set: { model.fieldText[row] = $0 }),
                  prompt: row.kind == .seconds ? Text("deckOptions.seconds.off", bundle: .module) : nil) {
            Text(DeckOptionsStrings.optionKey(row), bundle: .module)
        }
        .labelsHidden()
        .multilineTextAlignment(.trailing)
        // A value's width, scaled with the text: a text field's own ideal
        // width is wide enough that the row would put its value under the
        // label at compact width.
        .frame(width: row.kind == .steps ? stepsWidth : numberWidth)
        .focused(focus, equals: row)
        .onSubmit { model.commit(row) }
        .disabled(!model.canEdit(row))
        #if os(iOS)
        .keyboardType(keyboard)
        .autocorrectionDisabled()
        .textInputAutocapitalization(.never)
        #endif
        .accessibilityLabel(Text(DeckOptionsStrings.optionKey(row), bundle: .module))
        .accessibilityHint(Text(model.issues(for: row).map { DeckOptionsStrings.issue($0, range: model.range(row), locale: locale) }
            .joined(separator: " ")))
        .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue)")
    }

    #if os(iOS)
    private var keyboard: UIKeyboardType {
        switch row.kind {
        case .percent, .seconds: .decimalPad
        case .steps: .asciiCapable
        default: .numberPad
        }
    }
    #endif
}

/// The 1 % stepper of a percentage row (O3).
private struct PercentStepper: View {
    @Bindable var model: DeckOptionsPageModel
    let row: DeckOptionsPageRow
    var body: some View {
        Stepper(onIncrement: { model.step(row, by: 1) }, onDecrement: { model.step(row, by: -1) }) {
            Text(DeckOptionsStrings.optionKey(row), bundle: .module)
        }
        .labelsHidden()
        .disabled(!model.canEdit(row))
        .accessibilityIdentifier("deckOptions.options.stepper.\(row.rawValue)")
    }
}

/// 2C: a row a deck can override. The value in force trails the row; under
/// the label a small menu states where it comes from and switches it.
private struct ScopedNumberRow: View {
    @Bindable var model: DeckOptionsPageModel
    let row: DeckOptionsPageRow
    let focus: FocusState<DeckOptionsPageRow?>.Binding
    @Environment(\.locale) private var locale

    var body: some View {
        HStack {
            VStack(alignment: .leading) {
                Text(DeckOptionsStrings.optionKey(row), bundle: .module)
                scopeMenu
            }
            Spacer()
            DeckOptionTextField(model: model, row: row, focus: focus)
            if row.kind == .percent { PercentStepper(model: model, row: row) }
        }
    }

    private var scopeMenu: some View {
        let scope = model.scope(row)
        return Menu {
            // A checkmark on the scope in force; none while Today only holds.
            Toggle(isOn: Binding(get: { model.scope(row) == .preset }, set: { if $0 { model.useScope(.preset, for: row) } })) {
                Text(verbatim: DeckOptionsStrings.usePreset(model.presetValue(row), kind: row.kind, locale: locale))
            }
            .accessibilityIdentifier("deckOptions.options.scope.\(row.rawValue).preset")
            Toggle(isOn: Binding(get: { model.scope(row) == .thisDeck }, set: { if $0 { model.useScope(.thisDeck, for: row) } })) {
                Text("deckOptions.scope.useThisDeck", bundle: .module)
            }
            .accessibilityIdentifier("deckOptions.options.scope.\(row.rawValue).thisDeck")
        } label: {
            let caption = Text(verbatim: DeckOptionsStrings.scopeCaption(scope, value: model.value(row),
                presetValue: model.presetValue(row), kind: row.kind, locale: locale))
            #if os(macOS)
            // Exception (N20.9): the plain style draws no menu indicator, so the
            // label carries the chevron a borderless pop-up button shows.
            HStack(spacing: Spacing.xxSmall) {
                caption
                Image(systemName: "chevron.down").imageScale(.small).fontWeight(.semibold).accessibilityHidden(true)
            }
            #else
            caption
            #endif
        }
        .menuStyle(.button)
        #if os(macOS)
        // The caption starts on the label's leading edge. A borderless pop-up
        // button insets its title from its frame (owner, 2026-11-29: "Not fully
        // aligned to the left"); the plain style draws the label where it is.
        .buttonStyle(.plain)
        #else
        .buttonStyle(.borderless)
        #endif
        .disabled(model.changedElsewhere)
        .controlSize(.small)
        .font(.footnote)
        .fixedSize()
        .accessibilityIdentifier("deckOptions.options.scope.\(row.rawValue)")
    }
}

/// 1B: at compact width (and at accessibility text sizes on iOS) a choice
/// setting is a navigation row to its list of choices; on the Mac and at
/// regular width it is one line: the label, its help button, and a native
/// menu picker trailing at its own width.
private struct ChoiceRow: View {
    @Bindable var model: DeckOptionsPageModel
    let row: DeckOptionsPageRow
    @State private var helpShown = false
    @Environment(\.locale) private var locale
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.dynamicTypeSize) private var typeSize
    private var showsList: Bool { sizeClass == .compact || typeSize.isAccessibilitySize }
    #else
    private let showsList = false
    #endif

    var body: some View {
        if showsList, let deck = model.deckID {
            NavigationLink(value: Destination.deckOptionsChoice(DeckID(deck), row)) {
                LabeledContent {
                    if let value = model.choice(row) { Text(DeckOptionsStrings.choiceKey(row, value: value), bundle: .module) }
                } label: {
                    Text(DeckOptionsStrings.optionKey(row), bundle: .module)
                }
            }
            .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue)")
        } else {
            HStack {
                Text(DeckOptionsStrings.optionKey(row), bundle: .module)
                ChoiceHelpButton(row: row, choices: model.choices(row), helpShown: $helpShown)
                Spacer()
                Picker(selection: Binding(get: { model.choice(row) ?? -1 }, set: { model.setChoice(row, $0) })) {
                    ForEach(model.choices(row), id: \.self) { choice in
                        Text(DeckOptionsStrings.choiceKey(row, value: choice), bundle: .module).tag(choice)
                    }
                } label: {
                    Text(DeckOptionsStrings.optionKey(row), bundle: .module)
                }
                .pickerStyle(.menu)
                .labelsHidden()
                .fixedSize()
                // N11.9: Help is also a custom action on the control.
                .accessibilityAction(named: Text(verbatim: DeckOptionsStrings.helpLabel(row, locale: locale))) { helpShown = true }
                .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue)")
            }
        }
    }
}

/// 1B's list of a choice setting: every choice in the core's order, a
/// checkmark on the current one and a line on what it does. No footer.
public struct DeckOptionsChoicePage: View {
    @Bindable private var model: DeckOptionsPageModel
    private let row: DeckOptionsPageRow

    public init(model: DeckOptionsPageModel, row: DeckOptionsPageRow) {
        self.model = model
        self.row = row
    }

    public var body: some View {
        Form {
            Section {
                ForEach(model.choices(row), id: \.self) { choice in
                    Button { model.setChoice(row, choice) } label: {
                        HStack {
                            VStack(alignment: .leading) {
                                Text(DeckOptionsStrings.choiceKey(row, value: choice), bundle: .module)
                                    .foregroundStyle(.primary)
                                if let explanation = DeckOptionsStrings.helpChoiceKey(row, value: choice) {
                                    Text(LocalizedStringKey(explanation), bundle: .module)
                                        .font(.footnote)
                                        .foregroundStyle(.secondary)
                                }
                            }
                            Spacer()
                            if model.choice(row) == choice {
                                Image(systemName: "checkmark")
                                    .foregroundStyle(Color.accentColor)
                                    .accessibilityHidden(true)
                            }
                        }
                        .contentShape(Rectangle())
                    }
                    // A list of choices reads as text with a checkmark, as Settings' lists do,
                    // not as a column of tinted buttons.
                    .tint(.primary)
                    .accessibilityAddTraits(model.choice(row) == choice ? .isSelected : [])
                    .accessibilityIdentifier("deckOptions.options.choice.\(row.rawValue).\(choice)")
                }
            }
        }
        .formStyle(.grouped)
        .disabled(model.phase != .editing)
        .navigationTitle(Text(DeckOptionsStrings.optionKey(row), bundle: .module))
        .modifier(DraftBackButton(model: model))
    }
}

/// A section page (3B): its options in O3's order, edited in the one draft
/// the main page saves.
public struct DeckOptionsSectionPage: View {
    @Bindable private var model: DeckOptionsPageModel
    private let section: DeckOptionsSection
    @FocusState private var focused: DeckOptionsPageRow?

    public init(model: DeckOptionsPageModel, section: DeckOptionsSection) {
        self.model = model
        self.section = section
    }

    public var body: some View {
        Form {
            switch section {
            case .newCards:
                Section { row(.learnSteps) }
                Section { row(.insertOrder) } footer: { Text("deckOptions.insertOrder.footer", bundle: .module) }
            case .burying:
                Section { rows(section.rows) } footer: { Text("deckOptions.burying.footer", bundle: .module) }
            case .advanced:
                Section { rows([.maximumInterval, .historicalRetention]) }
                Section { row(.ignoreRevlogsBefore) }
                // The collection's options, in a group of their own; its header is
                // what tells VoiceOver too that they apply to every deck.
                Section { rows([.newCardsIgnoreReviewLimit, .applyAllParentLimits, .loadBalancer]) } header: {
                    Text("deckOptions.allDecks.header", bundle: .module)
                        .accessibilityAddTraits(.isHeader)
                        .accessibilityIdentifier("deckOptions.options.allDecksHeader")
                } footer: {
                    Text("deckOptions.allDecks.footer", bundle: .module)
                        .accessibilityIdentifier("deckOptions.options.allDecksFooter")
                }
            default:
                Section { rows(section.rows) }
            }
        }
        .formStyle(.grouped)
        .disabled(model.phase != .editing || model.addingPreset)
        .navigationTitle(Text(DeckOptionsStrings.sectionKey(section), bundle: .module))
        .modifier(DraftBackButton(model: model))
        .onChange(of: focused) { previous, _ in if let previous { model.commit(previous) } }
        // Back to the main page commits the field being edited (O15.3).
        .onDisappear { if let focused { model.commit(focused) } }
        .onAppear { if section == .advanced { model.requestIgnoreCount() } }
    }

    private func row(_ row: DeckOptionsPageRow) -> some View {
        DeckOptionRow(model: model, row: row, focus: $focused)
    }

    private func rows(_ rows: [DeckOptionsPageRow]) -> some View {
        ForEach(rows, id: \.self) { row in DeckOptionRow(model: model, row: row, focus: $focused) }
    }
}

/// A section or choice page above the main page. On iOS the system back
/// button's long press lists the deck page, which would close the whole
/// draft without asking (N20.9): while the draft differs, Back goes one page
/// up only, as the system's button does with a tap. The Mac's detail stack
/// shows no system back button at this depth (seen in the VM run of
/// 2026-11-29), so it gets the shell's own Back with ⌘[ (`PendingDeckDetail`).
private struct DraftBackButton: ViewModifier {
    @Bindable var model: DeckOptionsPageModel
    @Environment(\.dismiss) private var dismiss

    func body(content: Content) -> some View {
        #if os(iOS)
        content
            .navigationBarBackButtonHidden(model.hasChanges)
            .toolbar {
                if model.hasChanges {
                    ToolbarItem(placement: .topBarLeading) {
                        Button { dismiss() } label: {
                            Label { Text("deckOptions.back", bundle: .module) } icon: { Image(systemName: "chevron.backward") }
                        }
                        .accessibilityIdentifier("deckOptions.options.back")
                    }
                }
            }
        #else
        content
            .navigationBarBackButtonHidden(true)
            .toolbar {
                ToolbarItem(placement: .navigation) {
                    Button { dismiss() } label: {
                        Label { Text("deckOptions.back", bundle: .module) } icon: { Image(systemName: "chevron.backward") }
                    }
                    .keyboardShortcut("[", modifiers: .command)
                    .accessibilityIdentifier("deckOptions.options.back")
                }
            }
        #endif
    }
}

/// Ignore cards reviewed before: a toggle, the date when on, and M5's count (O2 item 7).
private struct IgnoreDateRows: View {
    @Bindable var model: DeckOptionsPageModel
    @Environment(\.locale) private var locale
    /// Dates are calendar days: the picker reads and writes them in UTC.
    private static let calendar: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    var body: some View {
        Toggle(isOn: Binding(get: { model.ignoreEnabled }, set: { model.setIgnoreEnabled($0) })) {
            optionLabel(.ignoreRevlogsBefore)
        }
        .accessibilityIdentifier("deckOptions.options.option.ignoreRevlogsBefore")
        if model.ignoreEnabled {
            if let day = model.ignoreDate, let date = Self.calendar.date(from: day) {
                DatePicker(selection: Binding(get: { date }, set: {
                    model.setIgnoreDate(Self.calendar.dateComponents([.year, .month, .day], from: $0))
                }), in: ...(model.today.flatMap(Self.calendar.date(from:)) ?? .distantFuture), displayedComponents: .date) {
                    Text("deckOptions.ignoreDate", bundle: .module)
                }
                .environment(\.timeZone, Self.calendar.timeZone)
                .environment(\.calendar, Self.calendar)
                .accessibilityIdentifier("deckOptions.options.option.ignoreRevlogsBefore.date")
            } else {
                // A stored text the picker cannot show stays as stored.
                LabeledContent {
                    Text(verbatim: model.ignoreDateText).foregroundStyle(.secondary)
                } label: {
                    Text("deckOptions.ignoreDate", bundle: .module)
                }
            }
            if let count = model.ignoreCount {
                Label {
                    Text(verbatim: DeckOptionsStrings.ignoreCount(count, locale: locale))
                } icon: {
                    if count.warning {
                        Image(systemName: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
                            .accessibilityHidden(true)
                    }
                }
                .font(.footnote)
                .accessibilityIdentifier("deckOptions.options.ignoreCount")
            }
            IssueLines(model: model, row: .ignoreRevlogsBefore)
        }
    }
}

/// O4's issues under their row, one symbol per severity (N11.9).
struct IssueLines: View {
    @Bindable var model: DeckOptionsPageModel
    let row: DeckOptionsPageRow
    @Environment(\.locale) private var locale

    var body: some View {
        ForEach(model.issues(for: row), id: \.self) { issue in
            Label {
                Text(DeckOptionsStrings.issue(issue, range: model.range(row), locale: locale))
                    .foregroundStyle(.primary)
            } icon: {
                // The text is read; the severity symbol is decoration.
                IssueSymbol(severity: issue.severity).accessibilityHidden(true)
            }
            .font(.footnote)
            .accessibilityIdentifier("deckOptions.options.issue.\(row.rawValue)-\(String(describing: issue.code))")
        }
    }
}

struct IssueSymbol: View {
    let severity: OptionSeverity
    var body: some View {
        switch severity {
        case .error: Image(systemName: "xmark.octagon").foregroundStyle(.red)
        case .strongWarning: Image(systemName: "exclamationmark.octagon.fill").foregroundStyle(.red)
        case .warning: Image(systemName: "exclamationmark.triangle.fill").symbolRenderingMode(.multicolor)
        }
    }
}

/// A choice row's small help button, right after its label (N20.9): a
/// popover on the Mac and at regular width, a sheet at compact width.
private struct ChoiceHelpButton: View {
    let row: DeckOptionsPageRow
    let choices: [Int32]
    @Binding var helpShown: Bool
    #if os(macOS)
    /// The help button's frame in its window, for the popover's height cap.
    @State private var helpAnchor: CGRect = .zero
    #endif
    @Environment(\.locale) private var locale

    var body: some View {
        let label = DeckOptionsStrings.helpLabel(row, locale: locale)
        Button { helpShown = true } label: {
            Label { Text(verbatim: label) } icon: { Image(systemName: "info.circle") }
                .labelStyle(.iconOnly)
        }
        .buttonStyle(.borderless)
        .foregroundStyle(.secondary)
        .help(Text(verbatim: label))
        .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue).help")
        #if os(macOS)
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { helpAnchor = $0 }
        #endif
        .popover(isPresented: $helpShown) {
            #if os(iOS)
            ViewThatFits(in: .vertical) {
                ChoiceHelp(row: row, choices: choices).padding()
                ScrollView { ChoiceHelp(row: row, choices: choices).padding() }
            }
            .frame(idealWidth: ContentWidth.primaryAction, maxHeight: .infinity, alignment: .top)
            .presentationCompactAdaptation(.sheet)
            .presentationDetents([.medium, .large])
            .presentationDragIndicator(.visible)
            #else
            ChoiceHelpPopover(row: row, choices: choices, maxHeight: ChoiceHelpPopover.heightCap(anchor: helpAnchor))
            #endif
        }
    }
}

#if os(macOS)
/// The Mac popover's content. A popover takes its content's ideal size, so the
/// help keeps its own height (no scroll bar, no empty space) up to `maxHeight`,
/// and scrolls above it: Review sort order's 13 choices can be taller than the
/// screen leaves beside the button.
private struct ChoiceHelpPopover: View {
    let row: DeckOptionsPageRow
    let choices: [Int32]
    let maxHeight: CGFloat

    var body: some View {
        // The unscrolled copy, hidden, gives the size: its own height, at most
        // maxHeight. The scroll view shows the help within that size.
        ChoiceHelp(row: row, choices: choices)
            .padding()
            .hidden()
            .accessibilityHidden(true)
            .frame(maxHeight: maxHeight, alignment: .top)
            .overlay(alignment: .top) {
                ScrollView { ChoiceHelp(row: row, choices: choices).padding() }
                    .scrollBounceBehavior(.basedOnSize)
            }
            .frame(width: ContentWidth.primaryAction)
    }

    /// The taller of the spaces the screen leaves above and below the help
    /// button, where the system can open the popover, less the popover's arrow
    /// and its inset from the screen's edge. Half the screen, which one side
    /// always leaves, when the button's window is unknown; no cap off screen.
    static func heightCap(anchor: CGRect) -> CGFloat {
        let margin = Spacing.xLarge
        guard let window = NSApp.keyWindow ?? NSApp.mainWindow, let screen = window.screen ?? NSScreen.main,
              let content = window.contentView else {
            return NSScreen.main.map { $0.visibleFrame.height / 2 - margin } ?? .infinity
        }
        // SwiftUI's global space on the Mac starts at the top of the window's content view.
        let height = content.frame.height
        let top = window.convertPoint(toScreen: CGPoint(x: anchor.minX, y: height - anchor.minY)).y
        let bottom = window.convertPoint(toScreen: CGPoint(x: anchor.minX, y: height - anchor.maxY)).y
        let visible = screen.visibleFrame
        return max(visible.maxY - top, bottom - visible.minY) - margin
    }
}
#endif

/// The help for one choice row: its name, what it does, then one line per
/// choice the core offers, in the menu's order, each name in bold.
private struct ChoiceHelp: View {
    let row: DeckOptionsPageRow
    let choices: [Int32]

    var body: some View {
        // A space between the lines, so a long list (Review sort order has 13) scans
        // choice by choice; the mock the owner approved spaced them the same way.
        VStack(alignment: .leading, spacing: Spacing.xSmall) {
            Text(DeckOptionsStrings.optionKey(row), bundle: .module)
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue).helpTitle")
            Text(LocalizedStringKey(DeckOptionsStrings.helpIntroKey(row)), bundle: .module)
            ForEach(choices, id: \.self) { choice in
                if let explanation = DeckOptionsStrings.helpChoiceKey(row, value: choice) {
                    let name = Text(DeckOptionsStrings.choiceKey(row, value: choice), bundle: .module).bold()
                    let text = Text(LocalizedStringKey(explanation), bundle: .module)
                    // "Name: explanation" (`deckOptions.help.choice %@ %@`).
                    Text("deckOptions.help.choice \(name) \(text)", bundle: .module)
                        .accessibilityIdentifier("deckOptions.options.option.\(row.rawValue).helpChoice.\(choice)")
                }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
