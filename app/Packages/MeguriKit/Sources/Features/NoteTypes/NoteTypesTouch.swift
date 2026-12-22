#if os(iOS)
import AppModel
import CoreBridge
import DesignSystem
import SwiftUI

/// Note Types on iPad (`native-interface-contract` N22.1, N22.7): the list of
/// note types is the section's root, with the system search field as its
/// filter and a large title; a note type is a navigation step whose page
/// holds Fields and Cards, Revert and Save. Field rows open their options in
/// a popover, and Edit gives drag handles and delete buttons.
struct NoteTypesTouchRoot: View {
    @Bindable var model: NoteTypesModel
    @Environment(\.locale) private var locale
    @Environment(\.horizontalSizeClass) private var sizeClass
    /// The sync button (N23.6), in the list's trailing place.
    @Environment(\.syncStatusItem) private var syncStatusItem
    @State private var jobShown = SaveJobShown()
    @State private var onScreen = false

    private var removalProgress: NoteTypesModel.Progress? {
        guard let progress = model.progress, progress.removing,
              jobShown.shown(for: progress.notetypeId) else { return nil }
        return progress
    }

    private var subtitle: String {
        guard sizeClass == .compact, let progress = removalProgress else { return "" }
        return SaveStatusView.text(progress, locale: locale)
    }

    var body: some View {
        List {
            ForEach(model.filteredItems) { item in
                // A navigation row: the page is a `Destination` of the section's stack.
                NavigationLink(value: Destination.noteType(item.id)) {
                    NoteTypeListRow(item: item, edited: model.isEdited(item.id))
                }
                // Its record is read ahead (a pure read), so its page opens drawn.
                .onAppear { model.warm(item.id) }
                .contextMenu { NoteTypeListMenu(model: model, id: item.id) }
                .swipeActions {
                    Button(role: .destructive) { model.delete(item.id) } label: {
                        Label { Text("noteTypes.delete.menu", bundle: .module) } icon: { Image(systemName: "trash") }
                    }
                    .disabled(!model.canDelete(item.id))
                    .accessibilityIdentifier("noteTypes.list.delete")
                }
            }
        }
        .overlay {
            switch model.phase {
            case .loading:
                DelayedProgress()
            case .noCollection:
                // Nothing failed: there is no collection to read yet (N18.3's welcome is on Today).
                ContentUnavailableView {
                    Label { Text("noteTypes.list.noCollection.title", bundle: .module) } icon: { Image(systemName: "rectangle.stack") }
                } description: {
                    Text("noteTypes.list.noCollection.message", bundle: .module)
                }
                .accessibilityIdentifier("noteTypes.list.noCollection")
            case .failed:
                ContentUnavailableView {
                    Label { Text("noteTypes.list.failed.title", bundle: .module) } icon: { Image(systemName: "rectangle.stack") }
                } description: {
                    Text("noteTypes.list.failed.message", bundle: .module)
                } actions: {
                    Button { model.reloadList() } label: { Text("noteTypes.tryAgain", bundle: .module) }
                }
            case .ready where model.filteredItems.isEmpty && !model.items.isEmpty:
                ContentUnavailableView.search(text: model.filter)
            default:
                EmptyView()
            }
        }
        .accessibilityIdentifier("noteTypes.list.table")
        .navigationTitle(Text("noteTypes.title", bundle: .module))
        .navigationSubtitle(subtitle)
        .toolbar {
            if let syncStatusItem { ToolbarItem(placement: .primaryAction) { syncStatusItem } }
            if let progress = removalProgress {
                if sizeClass == .compact {
                    // N22.5: keep the stage in the subtitle, clear of the tab bar.
                    if syncStatusItem != nil { ToolbarSpacer(.fixed, placement: .primaryAction) }
                    ToolbarItem(placement: .primaryAction) {
                        ProgressView()
                            .accessibilityLabel(Text("noteTypes.delete.confirm", bundle: .module))
                            .accessibilityValue(Text(verbatim: SaveStatusView.text(progress, locale: locale)))
                            .accessibilityIdentifier("noteTypes.list.progress")
                    }
                    .sharedBackgroundVisibility(.hidden)
                } else {
                    ToolbarItem(placement: .status) {
                        SaveStatusView(progress: progress, notes: nil)
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
            }
        }
        .searchable(text: $model.filter, prompt: Text("noteTypes.list.filter", bundle: .module))
        .modifier(RenameNoteTypeAlert(model: model))
        // A rename or removal from the list tells its outcome here; a pushed page tells its own.
        .modifier(SaveOutcomeAlerts(model: model, active: onScreen && !model.templateEditorShown))
        .task(id: model.progress?.notetypeId) { await SaveJobShown.follow(model.progress?.notetypeId, into: $jobShown) }
        .onAppear { onScreen = true; model.appear() }
        .onDisappear { onScreen = false }
    }
}

/// Rename on touch (W12): the system's alert with a name field, as Notes and
/// Files ask for a folder's name.
private struct RenameNoteTypeAlert: ViewModifier {
    let model: NoteTypesModel
    @State private var name = ""

    func body(content: Content) -> some View {
        content.alert(Text("noteTypes.rename.title", bundle: .module), isPresented: Binding(
            get: { model.renamingType != nil }, set: { if !$0 { model.cancelRenamingType() } }), presenting: model.renamingType) { id in
            TextField(text: $name) { Text("noteTypes.rename.name", bundle: .module) }
                .autocorrectionDisabled()
                .accessibilityIdentifier("noteTypes.rename.name")
            Button(role: .cancel) { model.cancelRenamingType() } label: { Text("noteTypes.save.cancel", bundle: .module) }
            Button { model.renameType(id, to: name) } label: { Text("noteTypes.rename.menu", bundle: .module) }
                .keyboardShortcut(.defaultAction)
                .disabled(!NoteTypesModel.acceptsTypeName(name))
        }
        .onChange(of: model.renamingType, initial: true) { _, id in
            if let id { name = model.item(id)?.name ?? "" }
        }
    }
}

/// One note type's page (iPad, N22.7): its name with "412 notes · 786 cards"
/// under it, Fields | Cards, then Revert and Save. Leaving it keeps the draft (D1).
public struct NoteTypePage: View {
    @Bindable private var model: NoteTypesModel
    private let id: Int64
    @Environment(\.locale) private var locale
    @Environment(\.horizontalSizeClass) private var sizeClass
    /// The sync button (N23.6): after Fields | Cards, before Save, as on the Mac.
    @Environment(\.syncStatusItem) private var syncStatusItem
    @State private var jobShown = SaveJobShown()
    private var jobRuns: Bool {
        guard let progress = model.progress else { return false }
        return (progress.removing || progress.notetypeId == id) && jobShown.shown(for: progress.notetypeId)
    }

    public init(model: NoteTypesModel, id: Int64) {
        self.model = model
        self.id = id
    }

    public var body: some View {
        NoteTypeDetailContent(model: model, id: id)
            .navigationTitle(Text(verbatim: model.draft(id)?.name ?? model.item(id)?.name ?? ""))
            .navigationSubtitle(subtitle)
            .navigationBarTitleDisplayMode(.inline)
            .onAppear {
                model.optionsField = nil
                if model.selection != id { model.selection = id }
            }
            .onDisappear { model.optionsField = nil }
            .toolbar {
                if model.isEdited(id) && !jobRuns {
                    ToolbarItem(placement: .topBarLeading) {
                        Button { model.confirmingRevert = true } label: { Text("noteTypes.revert", bundle: .module) }
                            .disabled(!model.editable(id))
                            .accessibilityIdentifier("noteTypes.list.revert")
                    }
                }
                // The centre keeps the note type's name and counts; Fields | Cards sit with Save.
                // The segmented control draws its own capsule: no toolbar glass around it,
                // or it reads as one capsule inside another.
                ToolbarItem(placement: .topBarTrailing) {
                    Picker(selection: $model.tab) {
                        Text("noteTypes.tab.fields", bundle: .module).tag(NoteTypesModel.Tab.fields)
                        Text("noteTypes.tab.cards", bundle: .module).tag(NoteTypesModel.Tab.cards)
                    } label: {
                        Text("noteTypes.tabs", bundle: .module)
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                    .accessibilityIdentifier("noteTypes.list.tabs")
                }
                .sharedBackgroundVisibility(.hidden)
                if let syncStatusItem {
                    ToolbarSpacer(.fixed, placement: .topBarTrailing)
                    ToolbarItem(placement: .topBarTrailing) { syncStatusItem }
                }
                if let progress = model.progress, jobRuns, sizeClass == .compact {
                    // N22.5 at compact width, where the tab bar takes the bottom bar's
                    // middle: the spinner takes Save's place and the stage text the
                    // subtitle's, under the note type's name.
                    ToolbarSpacer(.fixed, placement: .topBarTrailing)
                    ToolbarItem(placement: .topBarTrailing) {
                        ProgressView()
                            .accessibilityLabel(progress.removing ? Text("noteTypes.delete.confirm", bundle: .module) : Text("noteTypes.saving", bundle: .module))
                            .accessibilityValue(Text(verbatim: SaveStatusView.text(progress, locale: locale)))
                            .accessibilityIdentifier("noteTypes.list.progress")
                    }
                    .sharedBackgroundVisibility(.hidden)
                } else if let progress = model.progress, jobRuns {
                    // N22.5: the job's status takes Save's and Revert's place. It sits in the
                    // bottom toolbar's status place, as Mail's does: the top bar keeps only
                    // narrow items beside the title, so nothing there can run into the
                    // tabs at any width; the bottom bar has the room at every width.
                    ToolbarItem(placement: .status) {
                        SaveStatusView(progress: progress, notes: progress.removing ? nil : model.typeCounts[progress.notetypeId]?.notes)
                    }
                    .sharedBackgroundVisibility(.hidden)
                } else {
                    // Its own glass shape, apart from the tabs'. Not prominent: it is disabled
                    // until there is a draft, and a tinted disabled button reads as broken.
                    ToolbarSpacer(.fixed, placement: .topBarTrailing)
                    ToolbarItem(placement: .topBarTrailing) {
                        Button { model.save(id) } label: {
                            model.saveAsks(id) ? Text("noteTypes.saveAsks", bundle: .module) : Text("noteTypes.save", bundle: .module)
                        }
                        .disabled(!model.canSave(id))
                        .accessibilityIdentifier("noteTypes.list.save")
                    }
                }
                // The Cards tab's preview toggle, last, as on the Mac (N22.7).
                if model.tab == .cards {
                    ToolbarSpacer(.fixed, placement: .topBarTrailing)
                    ToolbarItem(placement: .topBarTrailing) { PreviewToggle(preview: model.preview, elsewhere: model.templateEditorShown) }
                }
            }
            .task(id: model.progress?.notetypeId) { await SaveJobShown.follow(model.progress?.notetypeId, into: $jobShown) }
            .confirmationDialog(Text("noteTypes.discard.title", bundle: .module), isPresented: Binding(
                get: { model.confirmingRevert && !model.templateEditorShown }, set: { model.confirmingRevert = $0 }),
                                titleVisibility: .visible) {
                Button(role: .destructive) { model.revert(id) } label: { Text("noteTypes.discard.discard", bundle: .module) }
                Button(role: .cancel) { model.confirmingRevert = false } label: { Text("noteTypes.discard.keepEditing", bundle: .module) }
            }
            .modifier(SaveOutcomeAlerts(model: model, active: !model.templateEditorShown))
    }

    private var subtitle: String {
        if sizeClass == .compact, jobRuns, let progress = model.progress {
            return SaveStatusView.text(progress, locale: locale)
        }
        guard let counts = model.typeCounts[id] else { return "" }
        return NoteTypesStrings.subtitle(notes: counts.notes, cards: counts.cards, locale: locale)
    }
}

/// The Fields tab on iPad (W3, N22.7): a list with the Mac table's columns
/// (Name, Sort, Used On, Notes), the name taking the width it needs. A tap
/// opens the field's options in a popover; Edit gives drag handles and
/// delete buttons; a swipe deletes or restores. Nothing writes before Save.
struct NoteTypeFieldsTouchList: View {
    @Bindable var model: NoteTypesModel
    let id: Int64
    let lines: [FieldLine]
    @Environment(\.editMode) private var editMode
    @Environment(\.locale) private var locale
    /// The Mac table's Used On and Notes column widths, scaled with the text; Name takes the rest.
    @ScaledMetric(relativeTo: .body) private var usedOnWidth: CGFloat = 200
    @ScaledMetric(relativeTo: .body) private var notesWidth: CGFloat = 120
    /// The Sort column, header and radios alike.
    @ScaledMetric(relativeTo: .body) private var sortWidth: CGFloat = 44

    private var editable: Bool { model.editable(id) }

    var body: some View {
        // The column header stays above the rows, which never scroll under it.
        VStack(spacing: .zero) {
            // The navigation bar's edge, as on the Cards tab.
            Divider()
            header
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .padding(.horizontal, Spacing.medium)
                .padding(.vertical, Spacing.xSmall)
            Divider()
            list
        }
    }

    private var list: some View {
        List {
            Section {
                ForEach(lines) { line in
                    row(line)
                        .deleteDisabled(line.deleted || line.deleteBlock != nil)
                        .swipeActions(edge: .trailing) {
                            if line.deleted, model.draft(id)?.canRestore(line.id) == true {
                                Button { model.restoreField(id, row: line.id) } label: { Text("noteTypes.fields.restore", bundle: .module) }
                                    .tint(.accentColor)
                            } else if !line.deleted, line.deleteBlock == nil {
                                Button(role: .destructive) { model.deleteField(id, row: line.id) } label: {
                                    Text("noteTypes.fields.delete", bundle: .module)
                                }
                            }
                        }
                }
                .onMove { offsets, destination in model.moveFields(id, fromOffsets: offsets, toOffset: destination) }
                .onDelete { offsets in
                    for offset in offsets { model.deleteField(id, row: lines[offset].id) }
                }
            }
        }
        .listStyle(.plain)
        // The last row scrolls clear of the floating bottom bar (+ and Edit).
        .safeAreaInset(edge: .bottom, spacing: .zero) {
            Color.clear.frame(height: ControlMetrics.minimumTarget + Spacing.large)
        }
        .disabled(!editable)
        .toolbar {
            ToolbarItemGroup(placement: .bottomBar) {
                Button { model.addField(id) } label: {
                    Label { Text("noteTypes.fields.add", bundle: .module) } icon: { Image(systemName: "plus") }
                }
                .disabled(!editable)
                .accessibilityIdentifier("noteTypes.fields.add")
                Spacer()
                EditButton()
                    .disabled(!editable)
                    .accessibilityIdentifier("noteTypes.fields.edit")
            }
        }
        // + adds a field and opens its options with the name to type (W3).
        .onChange(of: model.renaming) { _, row in
            guard let row else { return }
            model.cancelRename()
            model.optionsField = row
        }
        .accessibilityIdentifier("noteTypes.fields.table")
    }

    private var header: some View {
        HStack(spacing: Spacing.small) {
            Text("noteTypes.fields.name", bundle: .module)
            Spacer(minLength: Spacing.small)
            Text("noteTypes.fields.sort", bundle: .module)
                .frame(minWidth: sortWidth)
            Text("noteTypes.fields.usedOn", bundle: .module)
                .frame(width: usedOnWidth, alignment: .leading)
            Text("noteTypes.fields.notes", bundle: .module)
                .frame(width: notesWidth, alignment: .leading)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("noteTypes.fields.header")
    }


    private func row(_ line: FieldLine) -> some View {
        HStack(spacing: Spacing.small) {
            Button {
                model.selectedField[id] = line.id
                model.optionsField = line.id
            } label: {
                VStack(alignment: .leading, spacing: Spacing.xxSmall) {
                    Text(verbatim: line.name)
                        .strikethrough(line.deleted)
                        .foregroundStyle(line.deleted ? .secondary : .primary)
                        .lineLimit(1)
                    // W3: a refused name shows under its row, after the popover closed too.
                    if let refusal = model.renameRefusal, refusal.row == line.id {
                        Text(NoteTypesStrings.refusal(refusal.refusal, locale: locale))
                            .font(.caption)
                            .foregroundStyle(.red)
                            .accessibilityIdentifier("noteTypes.fields.renameRefusal.\(line.id)")
                    }
                }
                .frame(maxWidth: .infinity, minHeight: ControlMetrics.minimumTarget, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(line.deleted || editMode?.wrappedValue.isEditing == true)
            .popover(isPresented: Binding(get: { model.optionsField == line.id }, set: { if !$0 { model.optionsField = nil } })) {
                NoteTypeFieldInspector(model: model, id: id)
                    .frame(minWidth: ContentWidth.primaryAction, minHeight: ContentWidth.primaryAction)
                    .presentationCompactAdaptation(.popover)
            }
            .accessibilityValue(line.deleted ? Text("noteTypes.fields.deleted", bundle: .module) : Text(verbatim: ""))
            .accessibilityIdentifier("noteTypes.fields.row.\(line.id)")
            Button {
                model.setSortField(id, row: line.id)
            } label: {
                Image(systemName: line.isSort ? "largecircle.fill.circle" : "circle")
                    .foregroundStyle(line.isSort ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                    .frame(minWidth: sortWidth, minHeight: ControlMetrics.minimumTarget)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(line.deleted)
            .accessibilityLabel(Text(NoteTypesStrings.sortBy(line.name, locale: locale)))
            .accessibilityAddTraits(line.isSort ? .isSelected : [])
            .accessibilityIdentifier("noteTypes.fields.sort.\(line.id)")
            Group {
                if let names = line.usedOn {
                    if names.isEmpty {
                        Text("noteTypes.fields.notUsed", bundle: .module).foregroundStyle(.secondary)
                    } else {
                        Text(verbatim: names.joined(separator: ", ")).foregroundStyle(line.deleted ? .secondary : .primary)
                    }
                } else {
                    Text(verbatim: "")
                }
            }
            .lineLimit(1)
            .frame(width: usedOnWidth, alignment: .leading)
            .accessibilityIdentifier("noteTypes.fields.usedOn.\(line.id)")
            HStack(spacing: Spacing.xSmall) {
                if let notes = line.notes, let total = line.ofNotes {
                    ProgressView(value: Double(notes), total: Double(max(total, 1)))
                        .progressViewStyle(.linear)
                        .accessibilityHidden(true)
                    Text(notes, format: .number)
                        .monospacedDigit()
                        .foregroundStyle(line.deleted ? .secondary : .primary)
                        .strikethrough(line.deleted)
                }
            }
            .frame(width: notesWidth, alignment: .leading)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("noteTypes.fields.notes.\(line.id)")
        }
        .listRowSeparator(.visible)
    }
}
#endif
