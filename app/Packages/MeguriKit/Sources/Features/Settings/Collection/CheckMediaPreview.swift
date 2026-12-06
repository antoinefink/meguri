import AppModel
import CoreBridge
import Foundation
import SwiftUI

/// Synthetic capture/UI route: production form and model, with no Core host or files.
public enum CheckMediaPreview {
    @MainActor public static func screen(collectionPage: Bool = false) -> some View {
        Fixture(collectionPage: collectionPage)
    }
    private struct Fixture: View {
        let collectionPage: Bool
        @State private var model: MediaMaintenanceModel
        init(collectionPage: Bool) {
            self.collectionPage = collectionPage
            let model = MediaMaintenanceModel(service: SampleMedia(), clock: .fixed(Date(timeIntervalSince1970: 1_796_515_200)))
            model.update(.init(generation: 4, foreground: true, idle: true))
            _model = State(initialValue: model)
        }
        var body: some View {
            NavigationStack {
                Form {
                    if collectionPage { SettingsCollectionFilesSection(collection: nil) }
                    CheckMediaSection(model: model)
                }
                .formStyle(.grouped)
                .navigationTitle(Text(collectionPage ? "Collection" : "Check Media", bundle: .module))
                .accessibilityIdentifier("settings.media.content")
            }
            .task {
                await model.waitForOperation()
                model.scan()
            }
        }
    }
}

private actor SampleMedia: MediaMaintenanceService {
    private var trashed = false
    func inspect(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaCheckReport {
        .init(generation: generation, missing: ["missing-audio.m4a"], unused: trashed ? [] : ["unused-landscape.jpg"],
              held: [.init(name: "synthetic-pending-001.m4a", reason: .pending), .init(name: "_synthetic-static-001.woff2", reason: .static)])
    }
    func trash(report: MediaCheckReport, operation: MaintenanceOperation) async throws -> MediaTrashResult {
        trashed = true
        return .init(names: report.unused, backup: "synthetic-safety.colpkg", summary: .init(entries: 1, bytes: 48_000))
    }
    func trashStatus(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaTrashSummary {
        .init(entries: trashed ? 1 : 0, bytes: trashed ? 48_000 : 0)
    }
    func restore(generation: UInt64, operation: MaintenanceOperation) async throws -> MediaTrashSummary {
        trashed = false
        return .init(entries: 0, bytes: 0)
    }
}
