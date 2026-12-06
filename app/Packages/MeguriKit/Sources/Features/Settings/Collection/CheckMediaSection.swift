import AppModel
import CoreBridge
import SwiftUI

/// Native Settings form content shared by production and synthetic capture routes.
public struct CheckMediaSection: View {
    private let model: MediaMaintenanceModel
    @State private var confirmedReport: MediaCheckReport?
    @State private var confirmingTrash = false
    @State private var confirmingRestore = false
    public init(model: MediaMaintenanceModel) { self.model = model }
    public var body: some View {
        Section {
            Button { model.scan() } label: { Text("Check Media", bundle: .module) }
                .disabled(!model.canScan)
                .accessibilityIdentifier("settings.media.check")
            if let work = model.work {
                HStack {
                    ProgressView().controlSize(.small)
                    workLabel(work)
                    Spacer()
                    Button { model.cancel() } label: { Text("Cancel", bundle: .module) }
                        .accessibilityIdentifier("settings.media.cancel")
                }
            }
            if let date = model.lastSuccess {
                LabeledContent { Text(date, format: .dateTime.month().day().hour().minute()) }
                    label: { Text("Last checked", bundle: .module) }
                    .accessibilityIdentifier("settings.media.lastSuccess")
            }
            if let report = model.report {
                reportContent(report)
            } else if model.work != .scan {
                Text("Check for unused files and missing media. Checking does not change your files or cards.", bundle: .module)
                    .foregroundStyle(.secondary)
            }
            if let result = model.trashResult {
                Text("Moved to Trash: \(result.names.count)", bundle: .module)
                    .accessibilityIdentifier("settings.media.trashed")
                if result.backup != nil {
                    Text("A safety backup of the collection was saved before moving files.", bundle: .module)
                        .foregroundStyle(.secondary)
                }
                if !result.skipped.isEmpty { heldFiles(result.skipped, title: "Files kept") }
                if result.cancelled {
                    Text("Stopped. Files already moved remain in recoverable Trash.", bundle: .module)
                }
            }
            if model.restored {
                Text("Restore finished. Check Media again to refresh the report.", bundle: .module)
                    .accessibilityIdentifier("settings.media.restored")
            }
            if let failure = model.failure { failureLabel(failure).foregroundStyle(.secondary).accessibilityIdentifier("settings.media.error") }
            DisclosureGroup {
                if let summary = model.trashSummary {
                    LabeledContent { Text(summary.entries, format: .number) } label: { Text("Files", bundle: .module) }
                    LabeledContent { Text(Int64(clamping: summary.bytes), format: .byteCount(style: .file)) } label: { Text("Size", bundle: .module) }
                } else {
                    Text("Check Trash to see files available to restore.", bundle: .module).foregroundStyle(.secondary)
                }
                Button { model.refreshTrash() } label: { Text("Check Trash", bundle: .module) }
                    .disabled(!model.canScan)
                    .accessibilityIdentifier("settings.media.trashStatus")
                Button { confirmingRestore = true } label: { Text("Restore", bundle: .module) }
                    .disabled(!model.canRestore)
                    .accessibilityIdentifier("settings.media.restore")
            } label: {
                Text("Recoverable Trash", bundle: .module)
                    // Scope the identifier to the label: iOS lists pass group identifiers to every child.
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("settings.media.trash")
            }
        } header: {
            Text("Media", bundle: .module)
        } footer: {
            Text("Meguri checks about once a week while this collection is open and idle. Scheduled checks only report results. Files move to Trash only when you confirm.", bundle: .module)
        }
        .task { model.refreshTrash() }
        .onChange(of: model.report?.id) { _, _ in confirmedReport = nil; confirmingTrash = false }
        .onChange(of: model.context) { _, _ in
            if !model.context.eligibleForMediaConfirmation { confirmingTrash = false; confirmingRestore = false; confirmedReport = nil }
        }
        .confirmationDialog(Text("Move Unused Media to Trash?", bundle: .module), isPresented: $confirmingTrash, titleVisibility: .visible) {
            Button(role: .destructive) {
                if let confirmedReport { model.moveToTrash(confirming: confirmedReport) }
                confirmedReport = nil
            } label: { Text("Move to Trash", bundle: .module) }
            .accessibilityIdentifier("settings.media.confirmMove")
            Button(role: .cancel) { confirmedReport = nil } label: { Text("Cancel", bundle: .module) }
        } message: {
            if let confirmedReport {
                Text("Proposed files: \(confirmedReport.unused.count). Meguri checks each file again, keeps newly referenced or pending files, and saves a safety backup. You can restore moved files from Recoverable Trash.", bundle: .module)
            }
        }
        .confirmationDialog(Text("Restore Media from Trash?", bundle: .module), isPresented: $confirmingRestore, titleVisibility: .visible) {
            Button { model.restore() } label: { Text("Restore", bundle: .module) }
                .accessibilityIdentifier("settings.media.confirmRestore")
            Button(role: .cancel) {} label: { Text("Cancel", bundle: .module) }
        } message: {
            Text("Restore all recoverable media. Meguri keeps existing files. If a name conflicts, the restored file gets a different name.", bundle: .module)
        }
    }
    @ViewBuilder private func reportContent(_ report: MediaCheckReport) -> some View {
        Text("Unused: \(report.unused.count) · Missing: \(report.missing.count)", bundle: .module)
            .accessibilityIdentifier("settings.media.report")
        if !report.unused.isEmpty {
            files(report.unused, title: "Unused files", identifier: "settings.media.unused")
        }
        if !report.missing.isEmpty {
            files(report.missing, title: "Missing files", identifier: "settings.media.missing")
        }
        if !report.missing.isEmpty {
            Text("Missing media is referenced by your cards but is not available on this device. Check sync or restore a copy of the file.", bundle: .module).foregroundStyle(.secondary)
        }
        if !report.held.isEmpty { heldFiles(report.held, title: "Files kept") }
        if report.uncertainTemplates {
            Text("Dynamic templates may reference other files. Uncertain files are kept.", bundle: .module).foregroundStyle(.secondary)
        }
        Button(role: .destructive) {
            confirmedReport = report; confirmingTrash = true
        } label: { Text("Move to Trash…", bundle: .module) }
            .disabled(!model.canTrash)
            .accessibilityIdentifier("settings.media.moveToTrash")
    }
    private func files(_ names: [String], title: LocalizedStringKey, identifier: String) -> some View {
        DisclosureGroup {
            ForEach(names, id: \.self) { name in Text(verbatim: name).textSelection(.enabled) }
        } label: { Text(title, bundle: .module) }
        .accessibilityIdentifier(identifier)
    }
    private func heldFiles(_ files: [MediaHeldFile], title: LocalizedStringKey) -> some View {
        DisclosureGroup {
            ForEach(Array(files.enumerated()), id: \.offset) { _, file in
                VStack(alignment: .leading) {
                    Text(verbatim: file.name).textSelection(.enabled)
                    holdReason(file.reason).font(.caption).foregroundStyle(.secondary)
                }
            }
        } label: { Text(title, bundle: .module) }
        .accessibilityIdentifier("settings.media.held")
    }
    private func holdReason(_ reason: MediaHoldReason) -> Text {
        switch reason {
        case .pending: Text("Pending sync or download", bundle: .module)
        case .attachment: Text("Attachment in progress", bundle: .module)
        case .referenced: Text("Referenced by a card or template", bundle: .module)
        case .static: Text("Static media", bundle: .module)
        case .latex: Text("LaTeX media", bundle: .module)
        case .dynamic: Text("Possible dynamic reference", bundle: .module)
        case .ambiguous: Text("Ambiguous filename or ownership", bundle: .module)
        case .unsupported: Text("Unsupported file or folder", bundle: .module)
        case .changed: Text("File changed since the report", bundle: .module)
        case .gone: Text("File no longer present", bundle: .module)
        }
    }
    private func workLabel(_ work: MediaMaintenanceModel.Work) -> Text {
        switch work {
        case .scan: Text("Checking media…", bundle: .module)
        case .trash: Text("Moving files to Trash…", bundle: .module)
        case .restore: Text("Restoring media…", bundle: .module)
        case .status: Text("Checking Trash…", bundle: .module)
        }
    }
    private func failureLabel(_ failure: MediaMaintenanceModel.Failure) -> Text {
        switch failure {
        case .scan: Text("Couldn’t check media. Wait for study, editing or sync to finish, then try again.", bundle: .module)
        case .trash: Text("Some files may not have moved. Check Recoverable Trash, then check media again before retrying.", bundle: .module)
        case .restore: Text("Restore did not finish. Check Recoverable Trash and try again. Files already restored are kept.", bundle: .module)
        case .status: Text("Couldn’t read Trash. Try Check Trash again.", bundle: .module)
        case .stale: Text("This report has changed. Check Media again before moving files.", bundle: .module)
        }
    }
}

private extension MediaMaintenanceModel.Context {
    var eligibleForMediaConfirmation: Bool { generation != nil && foreground && idle }
}
