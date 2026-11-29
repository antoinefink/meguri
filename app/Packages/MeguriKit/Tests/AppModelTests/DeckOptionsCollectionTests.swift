import CoreBridge
import Darwin
import Foundation
import Testing
@testable import AppModel

extension ReviewCollectionStartupTests {
    /// Exercises the native page's production adapter, not a DTO-only fixture.
    @Test func deckOptionsProductionDraftAddsSavesReopensAndDiscards() async throws {
        let temp = try #require(realpath(FileManager.default.temporaryDirectory.path, nil))
        let root = URL(filePath: String(cString: temp)).appending(path: UUID().uuidString)
        free(temp)
        let directory = root.appending(path: "collection"), backups = root.appending(path: "backups")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        var configuration = LaunchConfiguration()
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        configuration.collectionLocation = AppModel.CollectionLocation(directory: directory, backupsDirectory: backups)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
            sync: SyncCoordinator(directory: directory, defaults: nil),
            providerDirectory: root.appending(path: "transfers"))
        do {
            await owner.start(); await owner.startEmpty()
            try #require(owner.state == .ready)
            if owner.policy != .ok { await owner.enableFsrs() }
            let target = try await CoreDeckService().addDeck(name: "Options Target")
            await owner.loadCounts()
            let model = owner.deckOptions
            model.open(deckID: target.id); await model.waitForCompletion()
            try #require(model.phase == .editing)
            let originalID = model.selectedPreset
            // Every choice traverses the production adapter, including the nonsequential values.
            let expected: [DeckOptionsPageRow: [Int32]] = [
                .newGatherPriority: [0, 5, 1, 2, 3, 4], .newSortOrder: [0, 1, 2, 3, 4],
                .newMix: [0, 1, 2], .interdayLearningMix: [0, 1, 2],
                .reviewOrder: [0, 1, 2, 3, 4, 6, 5, 7, 11, 12, 8, 9, 10],
            ]
            model.setValue(.newPerDay, 37)
            for row in DeckOptionsSection.displayOrder.rows {
                #expect(model.choices(row) == expected[row])
                for value in model.choices(row) { model.setChoice(row, value) }
            }
            await model.waitForCompletion()
            model.beginNewPreset(); model.presetName = "  Daily New  "; model.createPreset()
            await model.waitForCompletion()
            try #require(model.selectedPreset < 0)
            let staged = model.selectedPreset
            #expect(model.selected?.name == "Daily New" && model.selectedUseCount == 0)
            #expect(model.value(.newPerDay) == 20)
            model.setChoice(.newGatherPriority, 5)
            model.setChoice(.reviewOrder, 11)
            model.selectPreset(originalID)
            #expect(model.value(.newPerDay) == 37 && model.selected?.choice(.reviewOrder) == 10)
            model.selectPreset(staged)
            model.save(); await model.waitForCompletion()
            #expect(model.outcome == .saved)
            await owner.loadCounts()
            model.open(deckID: target.id); await model.waitForCompletion()
            try #require(model.phase == .editing)
            #expect(model.selectedPreset > 0 && model.selected?.name == "Daily New" && model.selectedUseCount == 1)
            #expect(model.selected?.choice(.newGatherPriority) == 5 && model.selected?.choice(.reviewOrder) == 11)
            #expect(model.presets.first { $0.id == originalID }?.newPerDay == 37)
            model.beginNewPreset(); model.presetName = "Discarded"; model.createPreset()
            await model.waitForCompletion()
            model.requestLeave(); model.discardChanges()
            model.open(deckID: target.id); await model.waitForCompletion()
            #expect(!model.presets.contains { $0.name == "Discarded" })
            #expect(model.selected?.name == "Daily New" && !model.hasChanges)
            // 2C through the core: This deck only writes the deck's own limit and leaves the preset.
            model.useScope(.thisDeck, for: .newPerDay)
            model.fieldText[.newPerDay] = "7"; model.commit(.newPerDay)
            // 3B: a section page's options save in the same step, steps read by the core.
            model.fieldText[.learnSteps] = "2m  1h"; model.commit(.learnSteps)
            model.setOn(.buryReviews, true)
            await model.waitForCompletion()
            #expect(model.fieldText[.learnSteps] == "2m 1h" && model.issues.allSatisfy { $0.severity != .error })
            model.save(); await model.waitForCompletion()
            #expect(model.outcome == .saved)
            model.open(deckID: target.id); await model.waitForCompletion()
            #expect(model.scope(.newPerDay) == .thisDeck && model.value(.newPerDay) == 7 && model.presetValue(.newPerDay) == 20)
            #expect(model.fieldText[.learnSteps] == "2m 1h" && model.isOn(.buryReviews))
            // Use Preset Value removes it again; a bad step text is an error under its row.
            model.useScope(.preset, for: .newPerDay)
            model.fieldText[.relearnSteps] = "5x"; model.commit(.relearnSteps)
            await model.waitForCompletion()
            #expect(model.issues(for: .relearnSteps).map(\.code) == [.stepMalformed] && !model.canSave)
            model.fieldText[.relearnSteps] = "10m"; model.commit(.relearnSteps)
            await model.waitForCompletion()
            model.save(); await model.waitForCompletion()
            #expect(model.outcome == .saved)
            model.open(deckID: target.id); await model.waitForCompletion()
            #expect(model.scope(.newPerDay) == .preset && model.value(.newPerDay) == 20 && !model.hasChanges)
            model.requestLeave()
            _ = await owner.close()
        } catch {
            _ = await owner.close()
            throw error
        }
    }
}
