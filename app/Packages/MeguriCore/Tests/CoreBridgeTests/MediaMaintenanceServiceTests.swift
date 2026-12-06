import Testing
@testable import CoreBridge

extension EventTests {
    @Test func localMediaJobsMapReportsRejectStaleEvidenceAndExposeTrash() async throws {
        try await withBridgeCollection {
            guard case .ready(let generation) = try await CoreCollectionService().lifecycle() else {
                Issue.record("Expected ready synthetic collection"); return
            }
            let service = CoreMediaMaintenanceService()
            _ = try await CoreMediaService().addMedia(name: "pending-media.txt", bytes: [1, 2, 3])
            let first = try await service.inspect(generation: generation, operation: MaintenanceOperation())
            #expect(first.generation == generation)
            #expect(first.unused.isEmpty)
            #expect(first.held.contains { $0.name == "pending-media.txt" && ($0.reason == .pending || $0.reason == .attachment) })
            #expect(first.evidence != nil)
            let next = try await service.inspect(generation: generation, operation: MaintenanceOperation())
            #expect(first.id != next.id)
            do {
                _ = try await service.trash(report: first, operation: MaintenanceOperation())
                Issue.record("A superseded report must not authorize a move")
            } catch { #expect(error is BridgeError) }
            let moved = try await service.trash(report: next, operation: MaintenanceOperation())
            #expect(moved.names.isEmpty)
            #expect(moved.backup == nil)
            #expect(moved.failure == nil)
            let summary = try await service.trashStatus(generation: generation, operation: MaintenanceOperation())
            #expect(summary.entries == 0)
            let restored = try await service.restore(generation: generation, operation: MaintenanceOperation())
            #expect(restored.entries == 0)
            do {
                _ = try await service.restore(generation: generation + 1, operation: MaintenanceOperation())
                Issue.record("A stale generation must not restore a replacement collection")
            } catch { #expect(error is BridgeError) }
        }
    }
}

@Suite struct MediaMaintenanceValueTests {
    @Test func valueOnlyReportsCannotAuthorizeProductionMoves() async {
        let report = MediaCheckReport(generation: 17, missing: [], unused: ["synthetic.jpg"])
        do {
            _ = try await CoreMediaMaintenanceService().trash(report: report, operation: MaintenanceOperation())
            Issue.record("Synthetic values cannot construct native report authority")
        } catch { #expect(error as? BridgeError == .invalidArgument("Check media again before moving files")) }
    }
    @Test func cancelledOperationDoesNotStartInspection() async {
        let operation = MaintenanceOperation()
        await operation.cancel()
        do {
            _ = try await CoreMediaMaintenanceService().inspect(generation: 17, operation: operation)
            Issue.record("A cancelled operation cannot start a scan")
        } catch { #expect(error as? BridgeError == .cancelled) }
    }
}
