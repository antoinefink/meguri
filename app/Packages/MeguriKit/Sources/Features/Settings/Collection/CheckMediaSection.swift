import AppModel
import CoreBridge
import DesignSystem
import SwiftUI

/// Native Settings form content shared by production and synthetic capture routes.
/// Status first, one action per row (owner-approved redesign, 2026-12-06): the
/// first row says what the last check found; file lists and Move to Trash live
/// in a sheet, never in the form.
public struct CheckMediaSection: View {
    private let model: MediaMaintenanceModel
    @State private var sheet: MediaFilesSheet.Content?
    @State private var confirmingRestore = false
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    public init(model: MediaMaintenanceModel) { self.model = model }

    public var body: some View {
        Section {
            // Each presenter sits on the control that opens it: a lazy List drops rows
            // scrolled out of view, and a presenter on such a row cannot present.
            statusRow
            #if !os(macOS)
            touchButton(primaryLabel, identifier: primaryIdentifier, disabled: primaryDisabled, action: primaryAction)
            #endif
            if !cancellable, let report = model.report {
                if !report.unused.isEmpty {
                    actionRow(Text("Unused Files", bundle: .module), value: report.unused.count,
                              button: Text("Review", bundle: .module),
                              touchButton: Text("Review Unused Files", bundle: .module),
                              kind: .unused, identifier: "settings.media.unused") { sheet = .unused(report) }
                } else if !report.held.isEmpty {
                    actionRow(Text("Kept Files", bundle: .module), value: report.held.count,
                              button: Text("Show", bundle: .module),
                              touchButton: Text("Show Kept Files", bundle: .module),
                              kind: .kept, identifier: "settings.media.kept") { sheet = .kept(report.held) }
                }
                if !report.missing.isEmpty {
                    actionRow(Text("Missing Files", bundle: .module), value: report.missing.count,
                              button: Text("Show", bundle: .module),
                              touchButton: Text("Show Missing Files", bundle: .module),
                              kind: .missing, identifier: "settings.media.missing") { sheet = .missing(report.missing) }
                }
            }
            if !cancellable, let result = model.trashResult, !result.skipped.isEmpty {
                actionRow(Text("Kept Files", bundle: .module), value: result.skipped.count,
                          button: Text("Show", bundle: .module),
                          touchButton: Text("Show Kept Files", bundle: .module),
                          kind: .kept, identifier: "settings.media.kept") { sheet = .kept(result.skipped) }
            }
        } header: {
            Text("Media Files", bundle: .module)
        } footer: {
            Text("Meguri also checks about once a week while it is open and idle. A check changes nothing.", bundle: .module)
        }
        Section {
            trashRow
            #if !os(macOS)
            if needsTrashRead {
                touchButton(Text("Refresh", bundle: .module), identifier: "settings.media.trashStatus",
                            disabled: !model.canScan) { model.refreshTrash() }
            } else {
                restoreButton
            }
            #endif
            if model.work == nil, model.failure == .restore {
                Text("Restore did not finish. Files already restored stay.", bundle: .module)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("settings.media.error")
            }
        } header: {
            Text("Media Trash", bundle: .module)
        } footer: {
            Text("Meguri keeps files in Media Trash so you can restore them.", bundle: .module)
        }
    }

    // MARK: Status

    private enum Tone { case good, attention, failure, neutral }

    /// Check and move failures belong to the status row; trash failures to the trash row.
    private var statusFailure: MediaMaintenanceModel.Failure? {
        guard let failure = model.failure, failure != .status, failure != .restore else { return nil }
        return failure
    }
    private var cancellable: Bool { model.work == .scan || model.work == .trash }
    private var primaryLabel: Text {
        if cancellable { return Text("Cancel", bundle: .module) }
        return statusFailure == .scan ? Text("Try Again", bundle: .module) : Text("Check Now", bundle: .module)
    }
    /// Media Trash must be read again before Restore All means anything: after a failed
    /// read, or a failed move or restore that left the count unknown.
    private var needsTrashRead: Bool {
        guard model.work == nil, model.trashSummary == nil else { return false }
        return model.failure == .status || model.failure == .restore || model.failure == .trash
    }
    private var primaryIdentifier: String { cancellable ? "settings.media.cancel" : "settings.media.check" }
    private var primaryDisabled: Bool { cancellable ? false : !model.canScan }
    private func primaryAction() {
        if cancellable { model.cancel() } else { model.scan() }
    }

    private var statusRow: some View {
        HStack(alignment: .center, spacing: Spacing.small) {
            statusIcon
            VStack(alignment: .leading, spacing: Spacing.xxSmall) {
                statusTitle
                Group { statusDetails }
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            #if os(macOS)
            Button(action: primaryAction) { primaryLabel }
                .disabled(primaryDisabled)
                .accessibilityIdentifier(primaryIdentifier)
            #endif
        }
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private var statusIcon: some View {
        // As the shared state views do: at accessibility sizes the symbol gives its width to the text.
        if dynamicTypeSize.isAccessibilitySize, !cancellable {
            EmptyView()
        } else if cancellable {
            ProgressView().controlSize(.small)
        } else {
            switch tone {
            case .good: symbol("checkmark.circle.fill")
            case .attention: symbol("exclamationmark.triangle.fill")
            case .failure: symbol("xmark.octagon.fill")
            case .neutral: symbol("magnifyingglass").foregroundStyle(.secondary)
            }
        }
    }

    private func symbol(_ name: String) -> some View {
        Image(systemName: name)
            .symbolRenderingMode(.multicolor)
            .imageScale(.large)
            .accessibilityHidden(true)
    }

    private var tone: Tone {
        if statusFailure != nil { return .failure }
        if let result = model.trashResult {
            return result.cancelled || !result.skipped.isEmpty ? .attention : .good
        }
        if model.restored { return .good }
        if let report = model.report {
            return report.unused.isEmpty && report.missing.isEmpty ? .good : .attention
        }
        return .neutral
    }

    @ViewBuilder private var statusTitle: some View {
        if model.work == .scan {
            Text("Checking media files…", bundle: .module)
        } else if model.work == .trash {
            Text("Moving files to Media Trash…", bundle: .module)
        } else if let failure = statusFailure {
            failureTitle(failure).accessibilityIdentifier("settings.media.error")
        } else if let result = model.trashResult {
            Text("\(result.names.count) files moved to Media Trash", bundle: .module)
                .accessibilityIdentifier("settings.media.trashed")
        } else if model.restored {
            Text("Files restored", bundle: .module)
                .accessibilityIdentifier("settings.media.restored")
        } else if let report = model.report {
            reportTitle(report).accessibilityIdentifier("settings.media.report")
        } else if let date = model.lastSuccess {
            checked(date).accessibilityIdentifier("settings.media.lastSuccess")
        } else {
            Text("Not checked yet", bundle: .module)
        }
    }

    private func checked(_ date: Date) -> Text {
        Text("Checked \(Text(date, format: .dateTime.month().day().hour().minute()))", bundle: .module)
    }

    private func reportTitle(_ report: MediaCheckReport) -> Text {
        let unused = Text("\(report.unused.count) unused files", bundle: .module)
        let missing = Text("\(report.missing.count) missing files", bundle: .module)
        switch (report.unused.isEmpty, report.missing.isEmpty) {
        case (true, true): return Text("No problems found", bundle: .module)
        case (false, true): return unused
        case (true, false): return missing
        case (false, false): return Text("\(unused) · \(missing)", bundle: .module)
        }
    }

    private func failureTitle(_ failure: MediaMaintenanceModel.Failure) -> Text {
        switch failure {
        case .trash: Text("Some files may not have moved", bundle: .module)
        case .stale: Text("These results are out of date", bundle: .module)
        default: Text("Couldn’t check media", bundle: .module)
        }
    }

    @ViewBuilder private var statusDetails: some View {
        if cancellable {
            EmptyView()
        } else if let failure = statusFailure {
            switch failure {
            case .trash:
                if let result = model.trashResult {
                    Text("\(result.names.count) files moved to Media Trash", bundle: .module)
                        .accessibilityIdentifier("settings.media.trashed")
                }
                Text("Check again before you try to move files again.", bundle: .module)
            case .stale: Text("Check again before you move files.", bundle: .module)
            default: Text("Try again when study, editing and sync are finished.", bundle: .module)
            }
        } else if let result = model.trashResult {
            if result.backup != nil { Text("Meguri saved a backup first.", bundle: .module) }
            if !result.skipped.isEmpty { Text("Meguri kept \(result.skipped.count) files.", bundle: .module) }
            if result.cancelled { Text("Stopped. Files already moved stay in Media Trash.", bundle: .module) }
        } else if model.restored {
            Text("Check again to update the results.", bundle: .module)
        } else if model.report != nil {
            if let date = model.reportDate ?? model.lastSuccess { checked(date) }
        } else if model.lastSuccess != nil {
            Text("Check again to see the results.", bundle: .module)
        } else {
            Text("Finds files that no card uses, and files that cards need but this device does not have.", bundle: .module)
        }
        if model.work == nil, !model.canScan {
            Text("You can check when study, editing and sync are finished.", bundle: .module)
                .accessibilityIdentifier("settings.media.unavailable")
        }
    }

    // MARK: Trash

    private var restoreTitle: Text {
        Text("Restore \(Int(clamping: model.trashSummary?.entries ?? 0)) Files?", bundle: .module)
    }

    private var trashRow: some View {
        LabeledContent {
            HStack(spacing: Spacing.small) {
                trashValue
                #if os(macOS)
                if needsTrashRead {
                    Button { model.refreshTrash() } label: { Text("Refresh", bundle: .module) }
                        .disabled(!model.canScan)
                        .accessibilityIdentifier("settings.media.trashStatus")
                } else {
                    restoreButton
                }
                #endif
            }
        } label: {
            Text("Files in Media Trash", bundle: .module)
        }
        // The count reads itself when the row appears and whenever Meguri becomes free again
        // (sync can add files to Media Trash); there is no Check Trash button. A read clears
        // failures, so check, move and restore failures stay until the person acts.
        .task { if model.failure == nil || model.failure == .status { model.refreshTrash() } }
        .onChange(of: model.context.eligibleForMediaConfirmation) { _, eligible in
            if eligible, model.failure == nil { model.refreshTrash() }
        }
        // A read refused while other work ran: try once that work ends, while the count is unknown.
        .onChange(of: model.work) { _, work in
            if work == nil, model.trashSummary == nil, model.failure == nil { model.refreshTrash() }
        }
    }

    private var restoreButton: some View {
        Button { confirmingRestore = true } label: { Text("Restore All", bundle: .module) }
            .disabled(!model.canRestore)
            .accessibilityIdentifier("settings.media.restore")
            .onChange(of: model.canRestore) { _, canRestore in if !canRestore { confirmingRestore = false } }
            .confirmationDialog(restoreTitle, isPresented: $confirmingRestore, titleVisibility: .visible) {
                Button { model.restore() } label: { Text("Restore", bundle: .module) }
                    .accessibilityIdentifier("settings.media.confirmRestore")
                Button(role: .cancel) {} label: { Text("Cancel", bundle: .module) }
            } message: {
                Text("If a file with the same name exists, the restored file gets a new name.", bundle: .module)
            }
    }

    @ViewBuilder private var trashValue: some View {
        // A read keeps the known count on screen until the new one arrives.
        if model.work == .restore || model.work == .status && model.trashSummary == nil {
            ProgressView().controlSize(.small)
        } else if let summary = model.trashSummary {
            if summary.entries == 0 {
                Text("None", bundle: .module).accessibilityIdentifier("settings.media.trash")
            } else {
                Text("\(Int(clamping: summary.entries)) files · \(Text(Int64(clamping: summary.bytes), format: .byteCount(style: .file)))", bundle: .module)
                    .monospacedDigit()
                    .accessibilityIdentifier("settings.media.trash")
            }
        } else if model.failure == .status {
            Text("Couldn’t read", bundle: .module).accessibilityIdentifier("settings.media.trash")
        } else {
            Text(verbatim: "—")
                .accessibilityLabel(Text("Unknown", bundle: .module))
                .accessibilityIdentifier("settings.media.trash")
        }
    }

    // MARK: Rows

    /// Mac: label, value and a trailing button, as the Collection rows above.
    /// Touch: a plain button row, as Settings uses for an action that opens a sheet (N15.1).
    private func actionRow(_ label: Text, value: Int, button: Text, touchButton title: Text,
                           kind: MediaFilesSheet.Kind, identifier: String,
                           action: @escaping () -> Void) -> some View {
        Group {
            #if os(macOS)
            LabeledContent {
                HStack(spacing: Spacing.small) {
                    Text(value, format: .number).monospacedDigit()
                    Button(action: action) { button }
                        .accessibilityIdentifier(identifier)
                }
            } label: { label }
            #else
            touchButton(title, identifier: identifier, disabled: false, action: action)
            #endif
        }
        .sheet(item: Binding(get: { presented(kind) }, set: { sheet = $0 })) { content in
            MediaFilesSheet(content: content, model: model)
        }
    }

    /// The open sheet of this kind, only while it still shows the current results: a row
    /// that disappeared with its sheet open must not reopen stale names later.
    private func presented(_ kind: MediaFilesSheet.Kind) -> MediaFilesSheet.Content? {
        guard let sheet, sheet.kind == kind else { return nil }
        switch sheet {
        case .unused(let report): return report.id == model.report?.id ? sheet : nil
        case .missing(let names): return names == model.report?.missing ? sheet : nil
        case .kept(let files):
            return files == model.report?.held || files == model.trashResult?.skipped ? sheet : nil
        }
    }

    private func touchButton(_ title: Text, identifier: String, disabled: Bool,
                             action: @escaping () -> Void) -> some View {
        Button(action: action) { title }
            .disabled(disabled)
            .accessibilityIdentifier(identifier)
    }
}

/// File names from a media check, and the one place that moves files (C25.4):
/// the sheet states the count, the fresh backup, the per-file check and the trash.
struct MediaFilesSheet: View {
    enum Content: Identifiable {
        case unused(MediaCheckReport)
        case missing([String])
        case kept([MediaHeldFile])
        var id: String {
            switch self {
            case .unused(let report): "unused-\(report.id)"
            case .missing: "missing"
            case .kept: "kept"
            }
        }
        var kind: Kind {
            switch self {
            case .unused: .unused
            case .missing: .missing
            case .kept: .kept
            }
        }
    }
    enum Kind { case unused, missing, kept }
    let content: Content
    let model: MediaMaintenanceModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        sheetBody
            // A new report, or losing eligibility for a move, ends the sheet: the
            // confirmation always holds the exact visible report (C25.3).
            .onChange(of: model.report?.id) { _, _ in dismiss() }
            .onChange(of: model.context.generation) { _, _ in dismiss() }
            .onChange(of: model.context) { _, context in
                if case .unused = content, !context.eligibleForMediaConfirmation { dismiss() }
            }
    }

    @ViewBuilder private var sheetBody: some View {
        #if os(macOS)
        VStack(spacing: 0) {
            form
            HStack(spacing: Spacing.small) {
                Spacer()
                if case .unused(let report) = content {
                    Button { dismiss() } label: { Text("Cancel", bundle: .module) }
                        .keyboardShortcut(.cancelAction)
                        .accessibilityIdentifier("settings.media.sheetCancel")
                    moveButton(report)
                } else {
                    Button { dismiss() } label: { Text("Done", bundle: .module) }
                        .keyboardShortcut(.defaultAction)
                        .accessibilityIdentifier("settings.media.sheetDone")
                }
            }
            .padding(Spacing.large)
        }
        .frame(width: ContentWidth.readable * 0.8, height: 440)
        #else
        NavigationStack {
            form
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    if case .unused(let report) = content {
                        ToolbarItem(placement: .cancellationAction) {
                            Button { dismiss() } label: { Text("Cancel", bundle: .module) }
                                .accessibilityIdentifier("settings.media.sheetCancel")
                        }
                        ToolbarItem(placement: .destructiveAction) { moveButton(report) }
                    } else {
                        ToolbarItem(placement: .confirmationAction) {
                            Button { dismiss() } label: { Text("Done", bundle: .module) }
                                .accessibilityIdentifier("settings.media.sheetDone")
                        }
                    }
                }
        }
        .presentationSizing(.form)
        #endif
    }

    private var title: Text {
        switch content {
        case .unused: Text("Unused Files", bundle: .module)
        case .missing: Text("Missing Files", bundle: .module)
        case .kept: Text("Kept Files", bundle: .module)
        }
    }

    private func moveButton(_ report: MediaCheckReport) -> some View {
        Button(role: .destructive) {
            model.moveToTrash(confirming: report); dismiss()
        } label: { Text("Move to Trash", bundle: .module) }
        .disabled(!model.canTrash || report.unused.isEmpty)
        .accessibilityIdentifier("settings.media.confirmMove")
    }

    private var form: some View {
        Form {
            switch content {
            case .unused(let report):
                Section {
                    names(report.unused)
                } header: {
                    header(Text("No card or template uses these \(report.unused.count) files.", bundle: .module))
                } footer: {
                    if report.held.isEmpty { moveFooter(report) }
                }
                if !report.held.isEmpty {
                    Section {
                        held(report.held)
                    } header: {
                        Text("Kept for Safety", bundle: .module)
                            .accessibilityIdentifier("settings.media.held")
                    } footer: {
                        moveFooter(report)
                    }
                }
            case .missing(let missing):
                Section {
                    names(missing)
                } header: {
                    header(Text("Cards use these files, but they are not on this device.", bundle: .module))
                } footer: {
                    Text("Sync to download them, or add the files to their notes again.", bundle: .module)
                }
            case .kept(let files):
                Section {
                    held(files)
                } header: {
                    header(Text("Meguri keeps these files for safety.", bundle: .module))
                }
            }
        }
        .formStyle(.grouped)
    }

    @ViewBuilder private func header(_ subtitle: Text) -> some View {
        #if os(macOS)
        SheetTitle(title, subtitle: subtitle, identifier: "settings.media.sheet")
        #else
        subtitle.textCase(nil)
        #endif
    }

    private func moveFooter(_ report: MediaCheckReport) -> some View {
        VStack(alignment: .leading, spacing: Spacing.xSmall) {
            if report.uncertainTemplates {
                Text("A template may use other files, so Meguri keeps files it is not sure about.", bundle: .module)
            }
            Text("Before Meguri moves the files, it saves a backup and checks each file again. You can restore them from Media Trash.", bundle: .module)
        }
    }

    private func names(_ names: [String]) -> some View {
        ForEach(names, id: \.self) { name in
            Text(verbatim: name).textSelection(.enabled)
        }
    }

    private func held(_ files: [MediaHeldFile]) -> some View {
        ForEach(Array(files.enumerated()), id: \.offset) { _, file in
            VStack(alignment: .leading, spacing: Spacing.xxSmall) {
                Text(verbatim: file.name).textSelection(.enabled)
                holdReason(file.reason).font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func holdReason(_ reason: MediaHoldReason) -> Text {
        switch reason {
        case .pending: Text("Waiting for sync or download", bundle: .module)
        case .attachment: Text("An attachment is still being added", bundle: .module)
        case .referenced: Text("A card or template uses this file", bundle: .module)
        case .static: Text("Static file for templates", bundle: .module)
        case .latex: Text("LaTeX image", bundle: .module)
        case .dynamic: Text("A template may use this file", bundle: .module)
        case .ambiguous: Text("The name matches more than one file", bundle: .module)
        case .unsupported: Text("Unsupported file or folder", bundle: .module)
        case .changed: Text("The file changed after the check", bundle: .module)
        case .gone: Text("The file is no longer there", bundle: .module)
        }
    }
}

private extension MediaMaintenanceModel.Context {
    var eligibleForMediaConfirmation: Bool { generation != nil && foreground && idle }
}
