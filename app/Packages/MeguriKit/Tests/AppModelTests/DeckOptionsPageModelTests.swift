@testable import AppModel
@testable import CoreBridge
import Foundation
import Testing

/// The first version's Deck Options page (`sched/deck-options` O17,
/// `native-interface-contract` N20.9) against a scripted core draft.
@MainActor @Suite struct DeckOptionsPageModelTests {
    @Test func openShowsTheSnapshotAndTheFootersFacts() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        #expect(model.canOpen(deckID: 1) && !model.canOpen(deckID: 3))
        model.open(deckID: 1)
        #expect(model.phase == .loading && model.deckName == "Parent")
        await model.waitForCompletion()
        #expect(model.phase == .editing && model.selectedPreset == 1 && !model.hasChanges)
        #expect(model.fieldText[.newPerDay] == "20" && model.fieldText[.reviewsPerDay] == "200" && model.fieldText[.desiredRetention] == "90%")
        #expect(model.fieldText[.learnSteps] == "1m 10m" && model.fieldText[.secondsToShowQuestion] == "")
        #expect(model.scope(.newPerDay) == .preset && model.scope(.desiredRetention) == .preset && !model.presetMissing)
        // O6.1: Default is stored by 6 decks, this one included; Solo by one other deck.
        let presets = model.presets
        #expect(presets.map(model.useCount) == [6, 1])
        #expect(model.selectedUseCount == 6)
        model.selectPreset(2)
        #expect(presets.map(model.useCount) == [5, 2] && model.selectedUseCount == 2)
        #expect(model.fieldText[.newPerDay] == "10" && model.hasChanges)
        await model.waitForCompletion()
        #expect(core.session?.calls == ["select 2"])
        // A deck alone in its preset: the footer's N is 1.
        let alone = await makeOwner(stored: [1, 0])
        alone.0.deckOptions.open(deckID: 1); await alone.0.deckOptions.waitForCompletion()
        #expect(alone.0.deckOptions.selectedUseCount == 1)
        #expect(alone.0.deckOptions.deckValues.isEmpty && alone.0.deckOptions.todayValues.isEmpty)
    }

    @Test func outOfRangeValuesStayInTheDraftAndDisableSave() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.newPerDay] = "10000"; model.commit(.newPerDay)
        await model.waitForCompletion()
        #expect(model.value(.newPerDay) == 10000 && model.fieldText[.newPerDay] == "10,000")
        #expect(model.issues(for: .newPerDay).map(\.code) == [.outOfRange] && !model.canSave)
        model.fieldText[.newPerDay] = "2.5"; model.commit(.newPerDay)
        await model.waitForCompletion()
        #expect(model.issues(for: .newPerDay).map(\.code) == [.notWhole] && !model.canSave)
        model.fieldText[.desiredRetention] = "65%"; model.commit(.desiredRetention)
        await model.waitForCompletion()
        #expect(model.value(.desiredRetention) == 0.65)
        #expect(model.issues(for: .desiredRetention).map(\.code) == [.outOfRange, .retentionLow])
        // Emptied or non-numeric text changes nothing and shows the value again.
        for text in ["", "  ", "abc"] {
            model.fieldText[.reviewsPerDay] = text; model.commit(.reviewsPerDay)
            #expect(model.value(.reviewsPerDay) == 200 && model.fieldText[.reviewsPerDay] == "200")
        }
        model.fieldText[.newPerDay] = "15"; model.commit(.newPerDay)
        model.fieldText[.desiredRetention] = "85"; model.commit(.desiredRetention)
        await model.waitForCompletion()
        #expect(model.value(.desiredRetention) == 0.85 && model.fieldText[.desiredRetention] == "85%")
        #expect(model.issues.isEmpty && model.canSave)
    }

    @Test func warningsShowUnderTheirRowAndKeepSaveEnabled() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 50)
        model.setValue(.desiredRetention, 0.75)
        await model.waitForCompletion()
        #expect(model.issues(for: .reviewsPerDay).map(\.code) == [.reviewsBelowTenTimesNew])
        #expect(model.issues(for: .reviewsPerDay).first?.params["expected"] == "500")
        #expect(model.issues(for: .desiredRetention).map(\.severity) == [.warning])
        #expect(model.canSave)
    }

    @Test func saveSendsOnlyTheShownValuesAndThePresetSwitch() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 30)
        model.selectPreset(2)
        await model.waitForCompletion()
        // O15.3: a typed value that is not committed yet is saved.
        model.fieldText[.reviewsPerDay] = "300"
        model.save()
        #expect(model.phase == .saving)
        await model.waitForCompletion()
        #expect(core.session?.calls == ["set newPerDay 1 30.0", "select 2", "set reviewsPerDay 2 300.0", "save"])
        #expect(model.outcome == .saved && model.phase == .closed)
        model.acknowledgeOutcome()
        #expect(model.outcome == nil)
    }

    @Test func aValueEqualToTheStoredF32IsNoChange() async throws {
        let (owner, _) = await makeOwner(retention: Double(Float(0.9)))
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(model.fieldText[.desiredRetention] == "90%")
        model.fieldText[.desiredRetention] = "90 %"; model.commit(.desiredRetention)
        #expect(!model.hasChanges)
        model.stepRetention(by: 1)
        #expect(model.value(.desiredRetention) == 0.91 && model.hasChanges)
        model.setValue(.desiredRetention, 0.99); model.stepRetention(by: 1)
        #expect(model.value(.desiredRetention) == 0.99)
        model.stepRetention(by: -1)
        #expect(model.value(.desiredRetention) == 0.98)
    }

    @Test func untouchedTextKeepsAFinerStoredValueAndTheStepStartsFromTypedText() async throws {
        let (owner, _) = await makeOwner(retention: 0.875123)
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(model.fieldText[.desiredRetention] == "87.51%")
        // Back commits every row: the field's unchanged text is not parsed back.
        #expect(model.requestLeave() && model.phase == .closed)
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.desiredRetention] = "80%"
        model.stepRetention(by: 1)
        #expect(model.value(.desiredRetention) == 0.81)
    }

    @Test func saveCommitsATypedCorrectionOfAnError() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.desiredRetention] = "65%"; model.commit(.desiredRetention)
        await model.waitForCompletion()
        #expect(!model.canSave)
        // The correction is still in the field: Save commits and validates it first.
        model.fieldText[.desiredRetention] = "85%"
        // The errors row stays while the correction is typed, so nothing moves under the typing.
        #expect(model.canSave && model.saveBlocker == .errors)
        // The page's ⌘S, ⌘↩ and Save may run after the field committed itself
        // (focus left it): the old error still shows until validation, and
        // Save checks only after it.
        model.commit(.desiredRetention)
        #expect(model.issues(for: .desiredRetention).contains { $0.severity == .error })
        model.save(); await model.waitForCompletion()
        #expect(model.outcome == .saved)
        // A correction that still fails keeps the page, with its error.
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.desiredRetention] = "65%"; model.commit(.desiredRetention)
        await model.waitForCompletion()
        model.fieldText[.desiredRetention] = "60%"
        model.save(); await model.waitForCompletion()
        #expect(model.phase == .editing && !model.canSave && model.value(.desiredRetention) == 0.6)
    }

    @Test func aSaveWhosePageLeftEndsTheDraftWhenItFailsAndABackgroundCancelBeforeItStartsHoldsIt() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        owner.navigation.setPath([.deckOptions(DeckID(1))], for: .home)
        model.setValue(.newPerDay, 30)
        let gate = PageGate()
        core.saveGate = gate
        core.saveResult = .failure(.busy(runningOperation: "sync"))
        model.save()
        try #require(model.phase == .saving)
        await gate.entered()
        owner.navigation.setPath([], for: .home)
        #expect(model.phase == .saving)
        gate.release(); await model.waitForCompletion()
        #expect(model.phase == .closed && model.outcome == .left)
        // Background before the save starts: nothing is saved, the draft stays.
        core.saveResult = .success(11); core.saveGate = nil
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 31)
        model.save()
        await model.cancelAndDrain()
        #expect(model.phase == .editing && model.outcome == nil && model.hasChanges)
    }

    @Test func aChangeWhileTheSnapshotLoadsReadsItAgain() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1)
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        await model.waitForCompletion(); await model.waitForCompletion()
        #expect(core.opens == 2 && model.phase == .editing)
    }

    @Test func textTypedWhileASwitchWaitsCancelsIt() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.newPerDay] = "21"
        model.selectPreset(2)
        model.fieldText[.newPerDay] = "22"
        await model.waitForCompletion(); await Task.yield(); await model.waitForCompletion()
        #expect(model.selectedPreset == 1 && model.fieldText[.newPerDay] == "22")
    }

    @Test func aTypedErrorIsCheckedBeforeAnotherPresetIsChosen() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.newPerDay] = "10000"
        model.selectPreset(2)
        model.selectPreset(2)
        #expect(model.selectedPreset == 1 && model.selectingPreset && !model.canSwitchPreset)
        model.beginNewPreset()
        #expect(!model.namingPreset)
        await model.waitForCompletion(); await Task.yield(); await model.waitForCompletion()
        #expect(model.selectedPreset == 1 && model.issues(for: .newPerDay).map(\.code) == [.outOfRange])
        #expect(model.fieldText[.newPerDay] == "10,000" && !model.selectingPreset)
        #expect(core.session?.calls == ["set newPerDay 1 10000.0"])
    }

    @Test func aFocusLossCommitIsValidatedBeforeSwitchingPresets() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        let gate = PageGate(); core.issuesGate = gate
        model.fieldText[.newPerDay] = "10000"
        model.commit(.newPerDay)
        await gate.entered()
        #expect(model.issues.isEmpty && !model.canSwitchPreset)
        model.beginNewPreset()
        #expect(!model.namingPreset)
        model.selectPreset(2)
        #expect(model.selectedPreset == 1 && model.selectingPreset)
        gate.release(); await model.waitForCompletion()
        #expect(model.selectedPreset == 1 && !model.selectingPreset && !model.canSwitchPreset)
        #expect(model.fieldText[.newPerDay] == "10,000")
        #expect(model.issues(for: .newPerDay).map(\.code) == [.outOfRange])
        #expect(core.session?.calls == ["set newPerDay 1 10000.0"])

        // Once a correction is validated, an ordinary switch is immediate.
        model.fieldText[.newPerDay] = "21"; model.commit(.newPerDay)
        await model.waitForCompletion()
        #expect(model.canSwitchPreset)
        model.selectPreset(2)
        #expect(model.selectedPreset == 2 && !model.selectingPreset)
        await model.waitForCompletion()
    }

    @Test func leavingAsksOnlyWhenTheDraftDiffers() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(model.requestLeave())
        #expect(model.outcome == .left && model.phase == .closed && core.session?.calls == [])
        model.acknowledgeOutcome()
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.newPerDay] = "21"
        #expect(!model.requestLeave())
        #expect(model.confirmingDiscard && model.value(.newPerDay) == 21)
        model.keepEditing()
        #expect(!model.confirmingDiscard && model.phase == .editing && model.outcome == nil)
        #expect(!model.requestLeave())
        model.discardChanges()
        #expect(model.outcome == .left && model.phase == .closed)
        await model.waitForCompletion()
        #expect(core.session?.calls.contains("save") == false)
    }

    @Test func changesElsewhereReloadACleanDraftAndKeepAChangedOne() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(core.opens == 1)
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        await model.waitForCompletion()
        #expect(core.opens == 2 && model.phase == .editing && !model.changedElsewhere)
        // Unrelated rows (cards answered) leave the draft alone.
        model.changesCommitted(Self.changes(decks: []), generation: 11)
        #expect(core.opens == 2)
        model.setValue(.newPerDay, 25)
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        #expect(model.changedElsewhere && model.value(.newPerDay) == 25 && core.opens == 2)
        // 4A: the row asks; Save waits for Reload or Keep Editing and changes nothing meanwhile.
        #expect(!model.canSave && model.saveBlocker == nil)
        model.save(); await model.waitForCompletion()
        #expect(core.opens == 2 && model.changedElsewhere && model.hasChanges && core.session?.calls.contains("save") == false)
        // Reload reads the options anew; the draft goes.
        model.reload(); await model.waitForCompletion()
        #expect(core.opens == 3 && !model.changedElsewhere && !model.hasChanges)
        // Keep Editing keeps the draft over the change, and Save then writes it.
        model.setValue(.newPerDay, 27)
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        model.keepDraftOverChange(); await model.waitForCompletion()
        // The edit moves to a fresh core draft, which the save checks from.
        #expect(!model.changedElsewhere && model.canSave && model.value(.newPerDay) == 27 && core.opens == 4)
        #expect(core.session?.calls == ["set newPerDay 1 27.0"])
        model.save(); await model.waitForCompletion()
        #expect(model.outcome == .saved && core.opens == 4)
        // A stale save keeps the draft until the user explicitly reloads.
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 26)
        core.saveResult = .failure(.stale(table: .deckConfig, key: "1"))
        model.save(); await model.waitForCompletion()
        #expect(core.opens == 5 && model.phase == .editing && model.changedElsewhere && !model.draftOutOfStep)
        #expect(model.saveFailure == nil && model.outcome == nil && model.hasChanges && model.value(.newPerDay) == 26)
        #expect(!model.canSave && model.saveBlocker == nil && model.canReload)
        model.reload(); await model.waitForCompletion()
        #expect(core.opens == 6 && !model.changedElsewhere && !model.hasChanges && model.value(.newPerDay) == 20)
    }

    @Test func aStaleSaveKeepsBothTypedDeckLimitsUntilAnExplicitSaveOfAFreshDraft() async throws {
        let (owner, core) = await makeOwner(deckValues: [.desiredRetention: 0.85])
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        let presets = model.presets
        let globals = model.globals
        let first = try #require(core.session)
        model.useScope(.thisDeck, for: .newPerDay)
        model.useScope(.thisDeck, for: .reviewsPerDay)
        await model.waitForCompletion()
        // Both numbers are still pending in the fields when Save commits them.
        model.fieldText[.newPerDay] = "0"
        model.fieldText[.reviewsPerDay] = "300"
        #expect(model.value(.newPerDay) == 20 && model.value(.reviewsPerDay) == 200 && model.canSave)
        core.saveResult = .failure(.stale(table: .deckConfig, key: "1"))
        model.save(); await model.waitForCompletion()
        #expect(core.opens == 1 && core.session === first && model.phase == .editing)
        #expect(model.changedElsewhere && !model.draftOutOfStep && model.hasChanges && !model.canSave)
        #expect(model.saveFailure == nil && model.saveBlocker == nil && model.outcome == nil && model.canReload)
        #expect(model.scope(.newPerDay) == .thisDeck && model.scope(.reviewsPerDay) == .thisDeck)
        #expect(model.deckValues == [.newPerDay: 0, .reviewsPerDay: 300, .desiredRetention: 0.85])
        #expect(model.fieldText[.newPerDay] == "0" && model.fieldText[.reviewsPerDay] == "300")
        #expect(model.presets == presets && model.selectedPreset == 1 && model.globals == globals && model.todayValues.isEmpty)
        #expect(first.calls == ["set newLimit deck 20.0", "set reviewLimit deck 200.0",
            "set newLimit deck 0.0", "set reviewLimit deck 300.0", "save"])
        #expect(first.savedPresets == nil && first.savedDeckValues == nil)

        // Even when a save would now succeed, the changed-elsewhere row guards it.
        core.saveResult = .success(11)
        let calls = first.calls, text = model.fieldText
        model.save(); await model.waitForCompletion()
        #expect(core.opens == 1 && core.session === first && first.calls == calls)
        #expect(model.changedElsewhere && !model.canSave && model.hasChanges && model.fieldText == text)
        #expect(model.deckValues == [.newPerDay: 0, .reviewsPerDay: 300, .desiredRetention: 0.85])

        // Keep Editing reapplies only our two limits; untouched retention uses the fresh read.
        core.nextDeckValues = [.newPerDay: 7, .reviewsPerDay: 450, .desiredRetention: 0.87]
        model.keepDraftOverChange(); await model.waitForCompletion()
        let fresh = try #require(core.session)
        #expect(fresh !== first && core.opens == 2 && model.phase == .editing)
        #expect(!model.changedElsewhere && !model.draftOutOfStep && model.canSave && model.hasChanges)
        #expect(model.scope(.newPerDay) == .thisDeck && model.scope(.reviewsPerDay) == .thisDeck)
        #expect(model.deckValues == [.newPerDay: 0, .reviewsPerDay: 300, .desiredRetention: 0.87])
        #expect(model.fieldText[.newPerDay] == "0" && model.fieldText[.reviewsPerDay] == "300")
        #expect(model.presets == presets && model.selectedPreset == 1 && model.globals == globals && model.todayValues.isEmpty)
        #expect(fresh.calls == ["set newLimit deck 0.0", "set reviewLimit deck 300.0"])
        #expect(fresh.savedPresets == nil && fresh.savedDeckValues == nil && first.calls == calls)

        model.save(); await model.waitForCompletion()
        #expect(model.phase == .closed && model.outcome == .saved && core.opens == 2)
        #expect(fresh.calls == ["set newLimit deck 0.0", "set reviewLimit deck 300.0", "save"])
        #expect(fresh.savedPresets == presets.sorted { $0.id < $1.id } && fresh.savedSelection == 1)
        #expect(fresh.savedDeckValues == [.newLimit: 0, .reviewLimit: 300, .deckDesiredRetention: 0.87])
        #expect(first.calls == calls && first.savedPresets == nil && first.savedDeckValues == nil)
    }

    @Test(arguments: ["1", "2"])
    func aPresetRemovedBeforeSaveKeepsTheDraftWithReloadOnly(key: String) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        let first = try #require(core.session)
        model.setValue(.newPerDay, 31); await model.waitForCompletion()
        let presets = model.presets, text = model.fieldText
        core.saveResult = .failure(.notFound(table: .deckConfig, key: key))
        model.save(); await model.waitForCompletion()
        #expect(core.opens == 1 && core.session === first && model.phase == .editing)
        #expect(model.changedElsewhere && model.draftOutOfStep && model.hasChanges && !model.canSave)
        #expect(model.saveFailure == nil && model.saveBlocker == nil && model.outcome == nil && model.canReload)
        #expect(model.presets == presets && model.selectedPreset == 1 && model.fieldText == text)
        #expect(first.calls == ["set newPerDay 1 31.0", "save"] && first.savedPresets == nil)
        model.keepDraftOverChange(); await model.waitForCompletion()
        #expect(core.opens == 1 && model.changedElsewhere && model.draftOutOfStep && model.presets == presets)
        model.reload(); await model.waitForCompletion()
        #expect(core.opens == 2 && !model.changedElsewhere && !model.draftOutOfStep && !model.hasChanges)
    }

    @Test func aGuardedSaveLeavesConflictedPendingTextUncommitted() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        let first = try #require(core.session)
        model.fieldText[.newPerDay] = "31"
        model.fieldText[.learnSteps] = "2m   1h"
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        let presets = model.presets, text = model.fieldText, calls = first.calls
        model.save(); await model.waitForCompletion()
        #expect(core.opens == 1 && core.session === first && first.calls == calls && first.savedPresets == nil)
        #expect(model.phase == .editing && model.changedElsewhere && !model.draftOutOfStep && model.hasChanges && !model.canSave)
        #expect(model.presets == presets && model.fieldText == text && model.value(.newPerDay) == 20)
    }

    @Test(arguments: [BridgeError.notFound(table: .decks, key: "1"),
                      .staleGeneration(planned: 11, current: 12), .busy(runningOperation: "sync"), .cancelled])
    func otherSaveRefusalsKeepTheirOwnBehavior(refusal: BridgeError) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        let first = try #require(core.session)
        model.setValue(.newPerDay, 31)
        core.saveResult = .failure(refusal)
        model.save(); await model.waitForCompletion()
        // A not-found refusal schedules a replacement read of the deck.
        await model.waitForCompletion()
        #expect(!model.changedElsewhere && !model.draftOutOfStep && first.savedPresets == nil)
        #expect(first.calls == ["set newPerDay 1 31.0", "save"])
        switch refusal {
        case .notFound:
            #expect(core.opens == 2 && model.phase == .editing && model.outcome == nil && model.saveFailure == .failed)
            #expect(!model.hasChanges && model.value(.newPerDay) == 20)
        case .staleGeneration:
            #expect(core.opens == 1 && model.phase == .closed && model.outcome == .ended)
        case .busy, .cancelled:
            #expect(core.opens == 1 && core.session === first && model.phase == .editing && model.outcome == nil)
            #expect(model.hasChanges && model.canSave && model.value(.newPerDay) == 31)
            #expect(model.saveFailure == (refusal == .cancelled ? nil : .busy))
        default: Issue.record("Unexpected save refusal fixture")
        }
    }

    @Test func thePageEndsWhenItLeavesItsStackAndAReopenKeepsAnOpenDraft() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        owner.navigation.setPath([.deckOptions(DeckID(1))], for: .home)
        let original = try #require(model.value(.newPerDay))
        model.setValue(.newPerDay, 25)
        // The same deck again, or another deck, never replaces a changed draft.
        #expect(!model.canOpen(deckID: 1) && !model.canOpen(deckID: 2))
        // Text typed but not committed counts as a change (O15.3).
        model.setValue(.newPerDay, original)
        #expect(!model.hasChanges)
        model.fieldText[.newPerDay] = "40"
        #expect(model.hasChanges)
        // Back (the page leaves its stack) ends the draft in any phase.
        owner.navigation.setPath([], for: .home)
        #expect(model.phase == .closed && model.outcome == .left && core.opens == 1)
    }

    @Test func aDraftThatEndsWhileAnotherSectionShowsLeavesNoPageBehind() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        owner.navigation.setPath([.deckOptions(DeckID(1))], for: .home)
        owner.navigation.show(.settings)
        model.discardChanges()
        #expect(model.phase == .closed && owner.navigation.path(.home).isEmpty)
        // A generation that ends while Settings shows ends the draft the same way.
        model.open(deckID: 1); await model.waitForCompletion()
        owner.navigation.setPath([.deckOptions(DeckID(1))], for: .home)
        owner.receiveLifecycle(.ready(generation: 12))
        #expect(model.phase == .closed && owner.navigation.path(.home).isEmpty)
    }

    @Test func refusedSavesKeepThePageWithItsIssues() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 40)
        let issue = OptionIssue(field: .newPerDay, preset: 1, code: .outOfRange, severity: .error, params: [:])
        core.saveResult = .failure(.deckOptionsInvalid([issue]))
        model.save(); await model.waitForCompletion()
        #expect(model.phase == .editing && model.issues(for: .newPerDay).map(\.code) == [.outOfRange] && !model.canSave)
        model.setValue(.newPerDay, 41); await model.waitForCompletion()
        core.saveResult = .failure(.busy(runningOperation: "sync"))
        model.save(); await model.waitForCompletion()
        #expect(model.phase == .editing && model.saveFailure == .busy && model.value(.newPerDay) == 41)
    }

    @Test func aRunningSaveReservesTheCollectionAndAGenerationChangeEndsThePage() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 30)
        let gate = PageGate()
        core.saveGate = gate
        model.save()
        // The save was admitted, and a save that ends before the gate fails the test.
        try #require(model.phase == .saving)
        Task { await model.waitForCompletion(); gate.abandon() }
        await gate.entered()
        try #require(!gate.abandoned, "the save reached the core")
        #expect(model.phase == .saving && !owner.canStudy && !owner.deckActions.canPresent(.create))
        #expect(!model.requestLeave() && !model.canOpen(deckID: 2))
        gate.release(); await model.waitForCompletion()
        #expect(model.outcome == .saved)
        model.acknowledgeOutcome()
        model.open(deckID: 1); await model.waitForCompletion()
        owner.receiveLifecycle(.ready(generation: 12))
        #expect(model.phase == .closed && model.outcome == .ended)
    }

    @Test func readFailuresShowTheUnavailableState() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        core.openFailure = .notFound(table: .decks, key: "1")
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(model.phase == .unavailable(.notFound))
        core.openFailure = .internal("storage")
        model.reload(); await model.waitForCompletion()
        #expect(model.phase == .unavailable(.failed))
        core.openFailure = nil
        model.reload(); await model.waitForCompletion()
        #expect(model.phase == .editing)
    }

    @Test func displayOrderEditsStayWithEachPresetAndSaveInSequence() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(model.selected?.choice(.reviewOrder) == 11)
        #expect(model.choices(.newGatherPriority) == [0, 5, 1, 2, 3, 4])
        model.setChoice(.reviewOrder, 12)
        model.setChoice(.newGatherPriority, 5)
        model.selectPreset(2)
        model.setChoice(.newSortOrder, 4)
        model.selectPreset(1)
        #expect(model.selected?.choice(.reviewOrder) == 12)
        model.setChoice(.reviewOrder, 999) // Only the core's choices are offered.
        model.save(); model.save()
        model.setChoice(.newMix, 2); model.selectPreset(2)
        await model.waitForCompletion()
        #expect(core.session?.calls == ["set reviewOrder 1 12.0", "set newGatherPriority 1 5.0",
            "select 2", "set newSortOrder 2 4.0", "select 1", "save"])
        #expect(model.outcome == .saved)
    }

    @Test(arguments: [false, true])
    func newPresetOwnsMainWindowAdmissionUntilCancelled(interactively: Bool) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions, history = owner.collectionUndo
        let undo = PresetAdmissionUndo()
        history.service = undo
        await history.waitForRefresh(); await history.refreshNow()
        model.open(deckID: 1); await model.waitForCompletion()
        owner.navigation.setPath([.deckOptions(DeckID(1))], for: .home)
        // A previous Settings presentation must not host this main-window form.
        owner.navigation.sheetHost = .settings
        #expect(history.canUndo && history.canRedo && owner.deckOptionsAllowed)
        model.beginNewPreset(); model.presetName = "Temporary"
        #expect(owner.navigation.sheet == .newDeckOptionsPreset && owner.navigation.sheetHost == .main)
        #expect(model.namingPreset && model.canCreatePreset)
        #expect(!history.canUndo && !history.canRedo && !owner.deckOptionsAllowed)
        #expect(!owner.deckSearchAvailable(layout: .sidebar) && !owner.deckActions.canPresent(.create))
        history.undo(); history.redo()
        await history.waitForCompletion()
        #expect(await undo.writes == 0)
        #expect(!model.requestLeave() && !model.canOpen(deckID: 2))
        if interactively { owner.navigation.dismissSheet() } else { model.cancelNewPreset() }
        #expect(owner.navigation.sheet == nil && !model.namingPreset && !model.canCreatePreset)
        #expect(history.canUndo && history.canRedo && owner.deckOptionsAllowed)
        #expect(owner.deckSearchAvailable(layout: .sidebar) && owner.deckActions.canPresent(.create))
        #expect(!model.hasChanges && core.session?.calls.isEmpty == true)
        model.beginNewPreset()
        #expect(model.namingPreset && model.presetName.isEmpty && !model.canCreatePreset)
        model.cancelNewPreset()
        // An unchanged page may open another deck after either dismissal path.
        model.open(deckID: 2); await model.waitForCompletion()
        #expect(model.deckID == 2 && model.phase == .editing && owner.navigation.sheet == nil)
    }

    @Test(arguments: [false, true])
    func newPresetCannotReplaceAnotherHostsSheet(settings: Bool) async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        let host: AppNavigation.SheetHost = settings ? .settings : .main
        model.open(deckID: 1); await model.waitForCompletion()
        for route in [SheetRoute.collectionExport, .noteTypeSave, .add(deck: nil), .deckName(.create)] {
            owner.navigation.present(route); owner.navigation.sheetHost = host
            model.beginNewPreset()
            #expect(owner.navigation.sheet == route && owner.navigation.sheetHost == host)
            #expect(!model.namingPreset && !model.canCreatePreset)
            model.cancelNewPreset()
            #expect(owner.navigation.sheet == route)
            owner.navigation.dismissSheet()
        }
    }

    @Test func endingTheDraftReleasesOnlyItsOwnSheet() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        owner.navigation.setPath([.deckOptions(DeckID(1))], for: .home)
        model.beginNewPreset()
        owner.navigation.collectionReplaced()
        #expect(model.phase == .closed && !model.namingPreset && owner.navigation.sheet == nil)
        model.open(deckID: 1); await model.waitForCompletion()
        model.beginNewPreset()
        owner.navigation.present(.collectionExport)
        model.invalidate()
        #expect(model.phase == .closed && owner.navigation.sheet == .collectionExport)
    }

    @Test func newPresetValidatesNameSelectsCanonicalDraftAndKeepsPriorEdits() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 31)
        model.setChoice(.reviewOrder, 12)
        await model.waitForCompletion()
        model.beginNewPreset()
        model.presetName = " \n "
        #expect(!model.canCreatePreset && !model.canSave)
        model.createPreset()
        model.presetName = "  Default  "
        model.createPreset(); model.createPreset()
        // Nothing can switch or save while the canonical Add is in flight.
        model.selectPreset(2); model.save(); model.setValue(.newPerDay, 55)
        await model.waitForCompletion()
        #expect(owner.navigation.sheet == nil && !model.namingPreset && owner.deckOptionsAllowed)
        #expect(model.selectedPreset == -1 && model.selected?.name == "Default1894701600")
        #expect(model.selectedUseCount == 0 && model.value(.newPerDay) == 20)
        #expect(model.selected?.choice(.reviewOrder) == 0)
        model.setChoice(.reviewOrder, 6)
        model.selectPreset(1)
        #expect(model.value(.newPerDay) == 31 && model.selected?.choice(.reviewOrder) == 12)
        #expect(model.selectedUseCount == 6)
        model.selectPreset(-1)
        #expect(model.selectedUseCount == 0 && model.selected?.choice(.reviewOrder) == 6)
        model.save(); await model.waitForCompletion()
        #expect(core.session?.calls == ["set newPerDay 1 31.0", "set reviewOrder 1 12.0", "add Default",
            "set reviewOrder -1 6.0", "select 1", "select -1", "save"])
        #expect(model.outcome == .saved)
    }

    @Test func cancellingNameEntryAndDiscardingAStagedPresetNeverSaves() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.beginNewPreset(); model.presetName = "Abandoned"; model.cancelNewPreset()
        #expect(!model.hasChanges && !model.namingPreset && core.session?.calls.isEmpty == true)
        model.beginNewPreset(); model.presetName = "Staged"; model.createPreset()
        await model.waitForCompletion()
        #expect(model.hasChanges && !model.requestLeave())
        model.keepEditing()
        #expect(model.selectedPreset < 0)
        model.requestLeave(); model.discardChanges()
        await model.waitForCompletion()
        #expect(core.session?.calls == ["add Staged"] && model.outcome == .left)
    }

    @Test(arguments: [false, true])
    func rejectedAddKeepsEarlierEditsForCancelOrRetry(retry: Bool) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 31); model.setChoice(.reviewOrder, 12)
        await model.waitForCompletion()
        let draft = model.presets
        model.beginNewPreset(); model.presetName = "Temporary"
        core.addFailure = .busy(runningOperation: "sync")
        model.createPreset(); await model.waitForCompletion()
        #expect(model.presetCreationFailed && model.canCreatePreset && model.namingPreset)
        #expect(!model.changedElsewhere && model.presets == draft && model.selectedPreset == 1)
        #expect(core.session?.snapshot == core.snapshot)
        if retry {
            model.presetName = "Retry"
            model.createPreset(); model.createPreset()
            await model.waitForCompletion()
            #expect(!model.namingPreset && !model.presetCreationFailed && model.selectedPreset == -1)
        } else {
            model.cancelNewPreset()
            #expect(model.selectedPreset == 1 && model.value(.newPerDay) == 31)
        }
        #expect(model.canSave)
        model.save(); await model.waitForCompletion()
        let saved = try #require(core.session?.savedPresets)
        #expect(saved.first { $0.id == 1 }?.newPerDay == 31)
        #expect(saved.first { $0.id == 1 }?.choice(.reviewOrder) == 12)
        #expect(saved.filter { $0.id < 0 }.count == (retry ? 1 : 0))
        #expect(core.session?.savedSelection == (retry ? -1 : 1))
        #expect(core.opens == 1 && model.outcome == .saved)
        #expect(core.session?.calls.filter { $0.hasPrefix("add ") }.count == (retry ? 2 : 1))
    }

    @Test(arguments: [false, true])
    func addedPresetSurvivesValidationReadFailureAndSaveRetriesWithoutDuplicate(numeric: Bool) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 31); model.setChoice(.reviewOrder, 12)
        await model.waitForCompletion()
        model.beginNewPreset(); model.presetName = "Default"
        let gate = PageGate(); core.issuesGate = gate
        core.issuesFailure = .cancelled
        model.createPreset()
        await gate.entered()
        #expect(model.selectedPreset == -1 && model.selected?.name == "Default1894701600")
        #expect(model.presets == core.session?.snapshot.presets && model.addingPreset)
        model.createPreset()
        gate.release(); await model.waitForCompletion()
        #expect(model.presetValidationFailed && !model.changedElsewhere && !model.namingPreset)
        #expect(model.canSave && !model.canSwitchPreset && model.selectedUseCount == 0)
        model.createPreset(); model.beginNewPreset(); model.selectPreset(1)
        #expect(model.selectedPreset == -1 && !model.namingPreset)
        core.issuesFailure = .cancelled
        if numeric { model.setValue(.newPerDay, 42) }
        else { model.setChoice(.reviewOrder, 6) }
        await model.waitForCompletion()
        #expect(model.presetValidationFailed && !model.changedElsewhere && model.canSave && !model.canSwitchPreset)
        let staged = try #require(model.selected)
        #expect(staged.id == -1 && staged.name == "Default1894701600")
        #expect(staged.newPerDay == (numeric ? 42 : 20) && staged.choice(.reviewOrder) == (numeric ? 0 : 6))
        core.saveResult = .failure(.sessionActive)
        model.save(); await model.waitForCompletion()
        #expect(model.phase == .editing && model.saveFailure == .busy && model.canSave)
        #expect(core.session?.savedPresets == nil && model.presets.count == 3)
        core.saveResult = .success(11)
        model.save(); await model.waitForCompletion()
        let saved = try #require(core.session?.savedPresets)
        #expect(saved.filter { $0.id < 0 }.count == 1 && core.session?.savedSelection == -1)
        #expect(saved.first { $0.id == -1 } == staged)
        #expect(saved.first { $0.id == 1 }?.newPerDay == 31)
        #expect(saved.first { $0.id == 1 }?.choice(.reviewOrder) == 12)
        #expect(core.session?.calls == ["set newPerDay 1 31.0", "set reviewOrder 1 12.0", "add Default",
            numeric ? "set newPerDay -1 42.0" : "set reviewOrder -1 6.0", "save", "save"])
        #expect(core.opens == 1 && model.outcome == .saved)
    }

    @Test(arguments: [false, true])
    func validationErrorsAfterAddStillBlockWritesAndKeepTheStagedPreset(duringSave: Bool) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 31); await model.waitForCompletion()
        model.beginNewPreset(); model.presetName = "Staged"
        let invalid = BridgeError.deckOptionsInvalid([
            .init(field: .newPerDay, preset: -1, code: .outOfRange, severity: .error, params: [:]),
        ])
        core.issuesFailure = duringSave ? .cancelled : invalid
        model.createPreset(); await model.waitForCompletion()
        if duringSave {
            #expect(model.presetValidationFailed && model.canSave)
            core.saveResult = .failure(invalid)
            model.save(); await model.waitForCompletion()
        }
        #expect(!model.presetValidationFailed && !model.canSave && model.hasErrors)
        #expect(model.selectedPreset == -1 && model.presets.first { $0.id == 1 }?.newPerDay == 31)
        model.save(); await model.waitForCompletion()
        #expect(core.session?.calls.filter { $0 == "save" }.count == (duringSave ? 1 : 0))
        #expect(core.session?.savedPresets == nil && !model.changedElsewhere)
        model.setValue(.newPerDay, 21); await model.waitForCompletion()
        core.saveResult = .success(11)
        model.save(); await model.waitForCompletion()
        #expect(model.outcome == .saved && core.opens == 1)
        #expect(core.session?.savedPresets?.filter { $0.id < 0 }.count == 1)
        #expect(core.session?.calls.filter { $0 == "add Staged" }.count == 1)
    }

    @Test(arguments: [false, true])
    func cachedErrorsAfterNumericValidationFailureLetSaveValidateTheStagedPreset(corrected: Bool) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.beginNewPreset(); model.presetName = "Staged"; model.createPreset()
        await model.waitForCompletion()
        let staged = try #require(model.selected)
        #expect(staged.id == -1 && staged.name == "Staged")
        model.fieldText[.newPerDay] = "10000"; model.commit(.newPerDay)
        await model.waitForCompletion()
        #expect(model.issues(for: .newPerDay).map(\.code) == [.outOfRange])
        #expect(!model.canSave && !model.presetValidationFailed)
        let cached = model.issues
        core.issuesFailure = .cancelled
        model.fieldText[.newPerDay] = corrected ? "21" : "10001"; model.commit(.newPerDay)
        await model.waitForCompletion()
        #expect(model.value(.newPerDay) == (corrected ? 21 : 10001))
        #expect(model.issues == cached && model.presetValidationFailed && model.canSave)
        #expect(!model.canSwitchPreset && !model.changedElsewhere)
        if !corrected {
            core.saveResult = .failure(.deckOptionsInvalid([
                .init(field: .newPerDay, preset: staged.id, code: .outOfRange, severity: .error, params: [:]),
            ]))
        }
        model.save(); await model.waitForCompletion()
        if !corrected {
            #expect(model.phase == .editing && model.outcome == nil && model.saveFailure == nil)
            #expect(model.hasErrors && !model.presetValidationFailed && !model.canSave)
            #expect(model.issues(for: .newPerDay).map(\.code) == [.outOfRange])
            #expect(core.session?.savedPresets == nil && model.selectedPreset == staged.id && model.presets.count == 3)
            model.save(); await model.waitForCompletion()
            #expect(core.session?.calls.filter { $0 == "save" }.count == 1)
            model.fieldText[.newPerDay] = "21"; model.commit(.newPerDay)
            await model.waitForCompletion()
            #expect(!model.hasErrors && model.canSave)
            core.saveResult = .success(11)
            model.save(); await model.waitForCompletion()
        }
        let saved = try #require(core.session?.savedPresets)
        var expected = staged; expected.values[.newPerDay] = .number(21)
        #expect(saved.first { $0.id == staged.id } == expected)
        #expect(saved.count == 3 && saved.filter { $0.id < 0 }.count == 1 && core.session?.savedSelection == staged.id)
        #expect(core.session?.calls.filter { $0 == "add Staged" }.count == 1)
        #expect(core.session?.calls.filter { $0 == "save" }.count == (corrected ? 1 : 2))
        #expect(core.opens == 1 && model.phase == .closed && model.outcome == .saved)
    }

    @Test(arguments: [false, true])
    func presetFailuresKeepStaleDraftProtection(afterAdd: Bool) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 31); await model.waitForCompletion()
        model.beginNewPreset(); model.presetName = "Stale"
        let failure = BridgeError.stale(table: .deckConfig, key: "1")
        if afterAdd { core.issuesFailure = failure } else { core.addFailure = failure }
        model.createPreset(); await model.waitForCompletion()
        #expect(model.changedElsewhere && !model.canCreatePreset)
        let session = try #require(core.session)
        model.cancelNewPreset()
        // The row explains; Save writes nothing until Reload or Keep Editing.
        model.save(); await model.waitForCompletion()
        #expect(core.opens == 1 && model.changedElsewhere && !model.canSave)
        #expect(session.savedPresets == nil && !session.calls.contains("save"))
        model.reload(); await model.waitForCompletion()
        #expect(core.opens == 2 && !model.hasChanges && !model.changedElsewhere)
    }

    @Test(arguments: [false, true])
    func presetFailuresEndAStaleGeneration(afterAdd: Bool) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.beginNewPreset(); model.presetName = "Stale"
        let failure = BridgeError.staleGeneration(planned: 11, current: 12)
        if afterAdd { core.issuesFailure = failure } else { core.addFailure = failure }
        model.createPreset(); await model.waitForCompletion()
        #expect(model.outcome == .ended && model.phase == .closed && model.presets.isEmpty)
        #expect(!model.namingPreset && !model.addingPreset && !model.presetValidationFailed)
    }

    @Test(arguments: ["31", "10000"])
    func newPresetWaitsForTypedNumericValidationOnTheFirstClick(text: String) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        let gate = PageGate(); core.issuesGate = gate
        model.fieldText[.newPerDay] = text
        model.beginNewPreset()
        await gate.entered()
        #expect(model.selectingPreset && !model.namingPreset && !model.canSwitchPreset)
        model.createPreset()
        gate.release(); await model.waitForCompletion()
        #expect(!model.selectingPreset && model.namingPreset == (text == "31"))
        #expect(model.value(.newPerDay) == Double(text) && model.selectedPreset == 1)
        #expect(core.session?.calls == ["set newPerDay 1 \(Double(text)!)"])
        model.cancelNewPreset()
    }

    @Test(arguments: [false, true])
    func pendingNewPresetDoesNotOpenAfterNewerInputOrGeneration(generationEnds: Bool) async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        let gate = PageGate(); core.issuesGate = gate
        model.fieldText[.newPerDay] = "31"; model.beginNewPreset()
        await gate.entered()
        if generationEnds { owner.receiveLifecycle(.ready(generation: 12)) }
        else { model.fieldText[.newPerDay] = "32" }
        gate.release(); await model.waitForCompletion()
        #expect(!model.namingPreset && !model.selectingPreset)
        if generationEnds { #expect(model.phase == .closed && model.outcome == .ended) }
        else { #expect(model.fieldText[.newPerDay] == "32" && model.phase == .editing) }
    }

    @Test func anAddInFlightCannotReplaceANewerGeneration() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        let gate = PageGate(); core.addGate = gate
        model.beginNewPreset(); model.presetName = "Held"; model.createPreset()
        await gate.entered()
        #expect(model.addingPreset && !model.canSave && !model.canSwitchPreset)
        #expect(owner.navigation.sheet == .newDeckOptionsPreset && !owner.deckOptionsAllowed)
        model.cancelNewPreset(); model.reload(); model.save()
        #expect(model.namingPreset && core.opens == 1)
        owner.receiveLifecycle(.ready(generation: 12))
        #expect(owner.navigation.sheet == nil && !model.namingPreset)
        gate.release(); await model.waitForCompletion()
        #expect(model.phase == .closed && model.presets.isEmpty && model.outcome == .ended)
        #expect(core.session?.calls == ["add Held"])
    }

    // MARK: 2C: the rows a deck can override

    @Test func aScopeRoundTripFromPresetToThisDeckAndBackChangesNothing() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(model.scope(.newPerDay) == .preset && model.value(.newPerDay) == 20 && model.canEdit(.newPerDay))
        model.useScope(.thisDeck, for: .newPerDay)
        #expect(model.scope(.newPerDay) == .thisDeck && model.value(.newPerDay) == 20 && model.hasChanges)
        // The number now edits the deck's own value; the shared preset stays.
        model.fieldText[.newPerDay] = "25"; model.commit(.newPerDay)
        #expect(model.value(.newPerDay) == 25 && model.presetValue(.newPerDay) == 20)
        model.useScope(.preset, for: .newPerDay)
        #expect(model.scope(.newPerDay) == .preset && model.value(.newPerDay) == 20 && !model.hasChanges)
        // This deck only again offers the deck's value from before.
        model.useScope(.thisDeck, for: .newPerDay)
        #expect(model.value(.newPerDay) == 25)
        model.useScope(.preset, for: .newPerDay)
        // Editing on Preset value changes the shared preset, as before.
        model.useScope(.thisDeck, for: .desiredRetention); model.step(.desiredRetention, by: 1)
        #expect(model.value(.desiredRetention) == 0.91 && model.presetValue(.desiredRetention) == 0.9)
        model.useScope(.preset, for: .desiredRetention)
        await model.waitForCompletion()
        #expect(!model.hasChanges)
        #expect(core.session?.calls == ["set newLimit deck 20.0", "set newLimit deck 25.0", "set newLimit deck none",
            "set newLimit deck 25.0", "set newLimit deck none", "set deckDesiredRetention deck 0.9",
            "set deckDesiredRetention deck 0.91", "set deckDesiredRetention deck none"])
    }

    @Test func anActiveTodayOnlyLimitIsShownReadOnlyAndKeptUnlessAMenuItemIsChosen() async throws {
        let (owner, core) = await makeOwner(deckValues: [.newPerDay: 5, .desiredRetention: 0.85], todayValues: [.newPerDay: 50])
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(model.scope(.newPerDay) == .todayOnly && model.value(.newPerDay) == 50 && !model.canEdit(.newPerDay))
        #expect(model.fieldText[.newPerDay] == "50" && model.scope(.desiredRetention) == .thisDeck)
        #expect(model.value(.desiredRetention) == 0.85 && model.presetValue(.desiredRetention) == 0.9)
        // The shown limit cannot be edited; an unrelated edit leaves it as it is.
        model.fieldText[.newPerDay] = "60"; model.commit(.newPerDay)
        #expect(model.value(.newPerDay) == 50 && model.fieldText[.newPerDay] == "50" && !model.hasChanges)
        model.setValue(.reviewsPerDay, 300)
        model.save(); await model.waitForCompletion()
        #expect(core.session?.calls == ["set reviewsPerDay 1 300.0", "save"])
        // This deck only ends the Today-only limit and shows the deck's own value.
        model.open(deckID: 1); await model.waitForCompletion()
        model.useScope(.thisDeck, for: .newPerDay)
        #expect(model.scope(.newPerDay) == .thisDeck && model.value(.newPerDay) == 5 && model.canEdit(.newPerDay))
        await model.waitForCompletion()
        #expect(core.session?.calls == ["set newLimit deck 5.0", "set newLimitToday deck none"])
        // Use Preset Value from Today only ends both.
        model.requestLeave(); model.discardChanges()
        model.open(deckID: 1); await model.waitForCompletion()
        model.useScope(.preset, for: .newPerDay)
        #expect(model.value(.newPerDay) == 20 && model.todayValues.isEmpty && model.deckValues[.newPerDay] == nil)
        await model.waitForCompletion()
        #expect(core.session?.calls == ["set newLimit deck none", "set newLimitToday deck none"])
    }

    @Test func warningsAndDeckValueIssuesShowUnderTheScopedRow() async throws {
        let (owner, _) = await makeOwner(deckValues: [.newPerDay: 50])
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        // The warning compares the values the rows show: the deck's own 50.
        #expect(model.issues(for: .reviewsPerDay).map(\.code) == [.reviewsBelowTenTimesNew])
        model.fieldText[.newPerDay] = "10000"; model.commit(.newPerDay)
        await model.waitForCompletion()
        #expect(model.issues(for: .newPerDay).map(\.code) == [.outOfRange] && !model.canSave)
        #expect(model.saveBlocker == .errors && model.presetValue(.newPerDay) == 20)
    }

    // MARK: 3B: the section pages

    @Test func sectionOptionsEditTheSelectedPresetOrTheGlobalsAndSaveInOneStep() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setChoice(.leechAction, 0)
        model.setOn(.buryNew, true)
        model.setOn(.loadBalancer, false)
        model.fieldText[.maximumInterval] = "365"; model.commit(.maximumInterval)
        model.fieldText[.secondsToShowAnswer] = "2.5"; model.commit(.secondsToShowAnswer)
        model.fieldText[.historicalRetention] = "85%"; model.commit(.historicalRetention)
        model.setValue(.newPerDay, 30)
        #expect(model.isOn(.buryNew) && !model.isOn(.loadBalancer) && model.choice(.leechAction) == 0)
        #expect(model.fieldText[.secondsToShowAnswer] == "2.5" && model.value(.maximumInterval) == 365)
        // An emptied Auto Advance time is 0, which shows as Off.
        model.fieldText[.secondsToShowAnswer] = ""; model.commit(.secondsToShowAnswer)
        #expect(model.value(.secondsToShowAnswer) == 0 && model.fieldText[.secondsToShowAnswer] == "")
        model.save(); await model.waitForCompletion()
        #expect(core.session?.calls == ["set leechAction 1 0.0", "set buryNew 1 true", "set loadBalancer deck false",
            "set maximumInterval 1 365.0", "set secondsToShowAnswer 1 2.5", "set historicalRetention 1 0.85",
            "set newPerDay 1 30.0", "set secondsToShowAnswer 1 0.0", "save"])
        #expect(model.outcome == .saved)
    }

    @Test func pickingADisplayOrderAloneEnablesSave() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(!model.canSave)
        model.setChoice(.reviewOrder, 12)
        #expect(model.hasChanges && model.canSave && model.saveBlocker == nil)
        model.setChoice(.reviewOrder, 11)
        #expect(!model.hasChanges && !model.canSave)
    }

    @Test func stepsAreReadByTheCoreAndAnErrorMarksItsSectionAndBlocksSave() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.learnSteps] = "1m  5x"; model.commit(.learnSteps)
        await model.waitForCompletion()
        #expect(model.issues(for: .learnSteps).map(\.code) == [.stepMalformed])
        #expect(model.issues(for: .learnSteps).first?.params["token"] == "5x")
        #expect(model.hasError(in: .newCards) && !model.hasError(in: .lapses))
        #expect(!model.canSave && model.saveBlocker == .errors && !model.canSwitchPreset)
        // A valid text shows O5.2's text once the core reads it.
        model.fieldText[.learnSteps] = "2m  1h"; model.commit(.learnSteps)
        await model.waitForCompletion()
        #expect(model.fieldText[.learnSteps] == "2m 1h" && model.issues.isEmpty && model.canSave)
        #expect(model.selected?.values[.learnSteps] == .steps([2, 60]) && !model.hasError(in: .newCards))
        // Text that reads back to the stored steps is no change.
        model.fieldText[.learnSteps] = "1m   10m"; model.commit(.learnSteps)
        await model.waitForCompletion()
        #expect(model.fieldText[.learnSteps] == "1m 10m" && !model.hasChanges)
        #expect(core.session?.calls == ["steps learnSteps 1 1m  5x", "steps learnSteps 1 2m  1h", "steps learnSteps 1 1m   10m"])
    }

    @Test func numericIssuesShowUnderEverySectionField() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.minimumLapseInterval] = "0"; model.commit(.minimumLapseInterval)
        model.fieldText[.historicalRetention] = "50%"; model.commit(.historicalRetention)
        await model.waitForCompletion()
        #expect(model.issues(for: .minimumLapseInterval).map(\.code) == [.outOfRange])
        #expect(model.issues(for: .historicalRetention).map(\.code) == [.outOfRange])
        #expect(model.hasError(in: .lapses) && model.hasError(in: .advanced) && !model.hasError(in: .newCards))
        #expect(model.saveBlocker == .errors)
    }

    @Test func theIgnoreDateToggleStartsAtTodayAndReadsItsCount() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        #expect(!model.ignoreEnabled && model.ignoreCount == nil)
        model.setIgnoreEnabled(true)
        #expect(model.ignoreDateText == "2030-01-15" && model.ignoreDate == DateComponents(year: 2030, month: 1, day: 15))
        await model.waitForCompletion(); await Task.yield(); await model.waitForCompletion()
        model.setIgnoreDate(DateComponents(year: 2029, month: 6, day: 1))
        await model.waitForCompletion(); await Task.yield(); await model.waitForCompletion()
        #expect(model.ignoreDateText == "2029-06-01" && model.ignoreCount == DeckOptionsIgnoreCount(included: 7, total: 10, warning: false))
        model.setIgnoreEnabled(false)
        #expect(model.ignoreDateText.isEmpty && !model.hasChanges)
        await model.waitForCompletion()
        #expect(core.session?.calls.filter { $0.hasPrefix("count") } == ["count 1 2030-01-15", "count 1 2029-06-01"])
    }

    // MARK: Bug fixes

    @Test func aPickWhileACleanDraftReloadsIsAppliedToTheNewDraft() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        #expect(model.phase == .loading)
        // A menu that was open when the reload started delivers its pick.
        model.setChoice(.reviewOrder, 12)
        model.setChoice(.newMix, 7) // not a choice the core offers: the row says so
        await model.waitForCompletion(); await model.waitForCompletion()
        #expect(core.opens == 2 && model.phase == .editing && model.choice(.reviewOrder) == 12 && model.canSave == false)
        #expect(model.changedElsewhere)
        model.keepDraftOverChange(); await model.waitForCompletion()
        #expect(model.canSave && core.opens == 3 && core.session?.calls == ["set reviewOrder 1 12.0"])
    }

    @Test func aRefusalForAnOptionThePageDoesNotShowSaysNothingWasSaved() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 40)
        let hidden = OptionIssue(field: .capAnswerTimeToSecs, preset: 1, code: .outOfRange, severity: .error, params: [:])
        core.saveResult = .failure(.deckOptionsInvalid([hidden]))
        model.save(); await model.waitForCompletion()
        // The refusal explains itself; the warning the draft had stays under its row.
        #expect(model.phase == .editing && model.saveFailure == .invalid)
        #expect(model.issues.map(\.code) == [.reviewsBelowTenTimesNew])
    }

    @Test func keepEditingMovesThePagesOwnEditsToAFreshDraft() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 27)
        model.useScope(.thisDeck, for: .reviewsPerDay)
        model.setChoice(.leechAction, 0)
        model.selectPreset(2)
        await model.waitForCompletion()
        let first = try #require(core.session)
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        #expect(model.changedElsewhere && !model.canSave)
        model.keepDraftOverChange()
        await model.waitForCompletion()
        // A fresh core draft holds the page's own edits only, in its order.
        let fresh = try #require(core.session)
        #expect(fresh !== first && core.opens == 2)
        #expect(Set(fresh.calls.prefix(2)) == ["set newPerDay 1 27.0", "set leechAction 1 0.0"])
        #expect(fresh.calls.dropFirst(2) == ["set reviewLimit deck 200.0", "select 2"])
        #expect(!model.changedElsewhere && model.canSave && model.selectedPreset == 2 && model.hasChanges)
        model.selectPreset(1)
        #expect(model.value(.newPerDay) == 27 && model.scope(.reviewsPerDay) == .thisDeck)
        model.save(); await model.waitForCompletion()
        #expect(model.outcome == .saved && fresh.calls.last == "save" && !first.calls.contains("save"))
    }

    @Test func aDayChangeReadsAShownTodayOnlyLimitAgain() async throws {
        let (owner, core) = await makeOwner(todayValues: [.newPerDay: 50])
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        core.nextTodayValues = [:]
        model.dayChanged(); await model.waitForCompletion()
        #expect(core.opens == 2 && model.scope(.newPerDay) == .preset && model.value(.newPerDay) == 20)
        // A changed draft that shows a Today-only limit asks, and its scope waits.
        core.nextTodayValues = [.newPerDay: 50]
        model.reload(); await model.waitForCompletion()
        model.setValue(.reviewsPerDay, 300)
        model.dayChanged()
        #expect(model.changedElsewhere && core.opens == 3)
        model.useScope(.thisDeck, for: .newPerDay)
        #expect(model.scope(.newPerDay) == .todayOnly)
        // A day change during a read is read again once it lands.
        model.reload(); model.dayChanged(); await model.waitForCompletion(); await model.waitForCompletion()
        #expect(core.opens == 5)
    }

    @Test func aScopePickDeferredAcrossADayChangeMeetsTheDraftReadAfterIt() async throws {
        let (owner, core) = await makeOwner(todayValues: [.newPerDay: 50])
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        // An open scope menu delivers This deck only, then the day changes during the read.
        model.useScope(.thisDeck, for: .newPerDay)
        model.dayChanged()
        core.nextTodayValues = [:]
        await model.waitForCompletion(); await model.waitForCompletion(); await model.waitForCompletion()
        // The pick met the draft read after the day change: the ended 50 never became the deck's limit.
        #expect(core.opens >= 3 && model.deckValues[.newPerDay] == nil && model.todayValues.isEmpty)
        #expect(model.changedElsewhere && model.value(.newPerDay) == 20)
    }

    @Test func aCanonicalStepsTextDoesNotCancelAWaitingPresetSwitch() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.fieldText[.learnSteps] = "2m   1h"
        model.selectPreset(2)
        #expect(model.selectingPreset)
        await model.waitForCompletion(); await Task.yield(); await model.waitForCompletion()
        #expect(model.selectedPreset == 2 && !model.selectingPreset)
    }

    @Test func aRefusedEditOffersOnlyReloadAndUnrelatedConfigKeysChangeNothing() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        // A note added elsewhere moves nextPos: not a scheduling key of this page.
        model.changesCommitted(Self.changes(decks: [], configKeys: ["nextPos", "curDeck"]), generation: 11)
        #expect(core.opens == 1 && model.phase == .editing)
        model.changesCommitted(Self.changes(decks: [], configKeys: ["loadBalancerEnabled"]), generation: 11)
        await model.waitForCompletion()
        #expect(core.opens == 2)
        // The core refuses an edit: the draft is out of step, and Keep Editing cannot keep it.
        core.session?.setFailure = .stale(table: .deckConfig, key: "1")
        model.setValue(.newPerDay, 30); await model.waitForCompletion()
        #expect(model.changedElsewhere && model.draftOutOfStep && !model.canSave)
        model.keepDraftOverChange()
        #expect(model.changedElsewhere && !model.canSave)
        model.reload(); await model.waitForCompletion()
        #expect(!model.changedElsewhere && !model.draftOutOfStep && !model.hasChanges && core.opens == 3)
    }

    @Test func aCleanDraftChangedWhileTheCollectionIsBusyIsReadAgainOnceItIsFree() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        owner.navigation.present(.collectionExport)
        #expect(!owner.deckOptionsAllowed && !model.canReload)
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        // No row on a clean draft: the read waits for the collection.
        #expect(!model.changedElsewhere && core.opens == 1 && !model.pendingReloadAdmitted)
        owner.navigation.dismissSheet()
        #expect(model.pendingReloadAdmitted)
        model.reloadIfPending(); await model.waitForCompletion()
        #expect(core.opens == 2 && !model.pendingReloadAdmitted && model.phase == .editing)
    }

    @Test func aDeferredPickMadeOnAnotherPresetOrScopeShowsTheRow() async throws {
        let (owner, core) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.changesCommitted(Self.changes(decks: [1]), generation: 11)
        // The new draft has a This-deck limit: a Preset-value pick no longer applies to it.
        core.nextDeckValues = [.newPerDay: 5]
        model.setValue(.newPerDay, 30)
        await model.waitForCompletion(); await model.waitForCompletion()
        #expect(model.changedElsewhere && model.value(.newPerDay) == 5 && model.presetValue(.newPerDay) == 20)
    }

    @Test func aFailedResumeEndsResumingAndSaveComesBack() async throws {
        let (owner, _) = await makeOwner()
        let model = owner.deckOptions
        model.open(deckID: 1); await model.waitForCompletion()
        model.setValue(.newPerDay, 30); await model.waitForCompletion()
        owner.setForeground(false)
        #expect(!model.canSave && model.saveBlocker == .collection)
        owner.setForeground(true)
        #expect(owner.resuming)
        // No collection is open here, so the resume throws: `resuming` ends anyway.
        await owner.waitForLifecycle()
        #expect(owner.error != nil, "the resume threw")
        #expect(!owner.resuming && model.canSave && model.saveBlocker == nil)
    }

    @Test func popDeckOptionsRemovesItsSectionAndChoicePages() {
        let navigation = AppNavigation()
        let deck = DeckID(1)
        navigation.setPath([.deckPage(deck), .deckOptions(deck), .deckOptionsSection(deck, .displayOrder),
                            .deckOptionsChoice(deck, .reviewOrder)], for: .home)
        navigation.popDeckOptions(deck)
        #expect(navigation.path(.home) == [.deckPage(deck)])
    }

    // MARK: Fixtures

    private static func changes(decks: [Int64], configKeys: [String] = []) -> ChangeSet {
        ChangeSet(wholeCollection: false, source: .userUndoable, cards: [], notes: [], notetypes: [],
            decks: decks.map { .init(id: $0, change: .updated) }, deckConfigs: [],
            configKeys: configKeys.map { .init(name: $0, change: .updated) }, tags: [],
            revlogAdded: [], revlogRemoved: [], mediaAdded: [], mediaRemoved: [], skippedIncomingCards: [],
            skippedIncomingNotes: [], skippedIncomingDecks: [], collectionRow: false)
    }

    private func makeOwner(stored: [UInt64] = [6, 1], retention: Double = 0.9,
                           deckValues: [DeckOptionsPageRow: Double] = [:],
                           todayValues: [DeckOptionsPageRow: Double] = [:]) async -> (ReviewCollection, FakePageCore) {
        var configuration = LaunchConfiguration()
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation())
        let counts = ReviewCounts(new: 0, learning: 0, review: 0)
        let parent = CountedDeckNode(id: 1, name: "Parent", filtered: false, studyCollapsed: true,
            browserCollapsed: true, counts: counts, children: [])
        let other = CountedDeckNode(id: 2, name: "Other", filtered: false, studyCollapsed: true,
            browserCollapsed: true, counts: counts, children: [])
        let filtered = CountedDeckNode(id: 3, name: "Filtered", filtered: true, studyCollapsed: true,
            browserCollapsed: true, counts: counts, children: [])
        owner.loadDeckTree = { CountedDeckTree(generation: 11, nextChangeAt: Int64.max, nodes: [parent, other, filtered]) }
        owner.receiveLifecycle(.ready(generation: 11)); await owner.loadCounts()
        let snapshot = DeckOptionsPageSnapshot(deckID: 1, deckName: "Parent", assignedPreset: 1, openingPreset: 1,
            presets: [
                .init(id: 1, name: "Default", storedUseCount: stored[0], newPerDay: 20, reviewsPerDay: 200, desiredRetention: retention,
                    displayOrder: [.newGatherPriority: 3, .newSortOrder: 2, .newMix: 1, .interdayLearningMix: 2, .reviewOrder: 11],
                    values: pageSectionValues, stepsText: [.learnSteps: "1m 10m", .relearnSteps: "10m"]),
                .init(id: 2, name: "Solo", storedUseCount: stored[1], newPerDay: 10, reviewsPerDay: 100, desiredRetention: 0.85,
                    displayOrder: [.newGatherPriority: 4, .newSortOrder: 1, .newMix: 2, .interdayLearningMix: 1, .reviewOrder: 6],
                    values: pageSectionValues, stepsText: [.learnSteps: "1m 10m", .relearnSteps: "10m"]),
            ],
            globals: [.newCardsIgnoreReviewLimit: .boolean(false), .applyAllParentLimits: .boolean(false), .loadBalancerEnabled: .boolean(true)],
            deckValues: deckValues, todayValues: todayValues,
            ranges: pageRanges, choices: pageChoices, todayDate: "2030-01-15")
        let core = FakePageCore(snapshot: snapshot)
        owner.deckOptions.locale = Locale(identifier: "en_US")
        owner.deckOptions.openSession = { [core] _ in try core.open() }
        return (owner, core)
    }
}

/// Available history in both directions, recording any write admitted by the modal guard.
private actor PresetAdmissionUndo: UndoService {
    private(set) var writes = 0
    func peekUndo(scope: ReviewUndoScope) throws(BridgeError) -> ReviewUndoStatus {
        .available(step: ReviewStepInfo(id: 1, name: "Deck Options", kind: .other, session: nil, longWrite: nil))
    }
    func peekRedo(scope: ReviewUndoScope) throws(BridgeError) -> ReviewUndoStatus { try peekUndo(scope: scope) }
    func startUndo(scope: ReviewUndoScope) throws(BridgeError) -> CoreUndoStart {
        writes += 1
        throw .cancelled
    }
    func startRedo(scope: ReviewUndoScope) throws(BridgeError) -> CoreUndoStart {
        writes += 1
        throw .cancelled
    }
}

@MainActor
final class FakePageCore {
    let snapshot: DeckOptionsPageSnapshot
    var opens = 0
    var openFailure: BridgeError?
    var saveResult: Result<UInt64, BridgeError> = .success(11)
    var saveGate: PageGate?
    var addGate: PageGate?
    var issuesGate: PageGate?
    var addFailure: BridgeError?
    var issuesFailure: BridgeError?
    /// The deck's This-deck values and active Today-only limits the next opened session reads.
    var nextDeckValues: [DeckOptionsPageRow: Double]?
    var nextTodayValues: [DeckOptionsPageRow: Double]?
    private(set) var session: FakePageSession?
    init(snapshot: DeckOptionsPageSnapshot) { self.snapshot = snapshot }
    func open() throws -> FakePageSession {
        opens += 1
        if let openFailure { throw openFailure }
        let value = FakePageSession(core: self, deckValues: nextDeckValues, todayValues: nextTodayValues)
        session = value
        return value
    }
}

/// A scripted core draft: it records every edit and validates the way O4 does for what the tests use.
@MainActor
final class FakePageSession: DeckOptionsPageSession {
    private(set) var snapshot: DeckOptionsPageSnapshot
    private unowned let core: FakePageCore
    private(set) var calls: [String] = []
    private(set) var savedPresets: [DeckOptionsPagePreset]?
    private(set) var savedSelection: Int64?
    private(set) var savedDeckValues: [OptionField: Double]?
    private var values: [Int64: DeckOptionsPagePreset]
    private var deck: [OptionField: Double] = [:]
    private var selected: Int64
    var setFailure: BridgeError?
    init(core: FakePageCore, deckValues: [DeckOptionsPageRow: Double]? = nil, todayValues: [DeckOptionsPageRow: Double]? = nil) {
        self.core = core
        let base = core.snapshot
        snapshot = DeckOptionsPageSnapshot(deckID: base.deckID, deckName: base.deckName,
            assignedPreset: base.assignedPreset, openingPreset: base.openingPreset, presets: base.presets, globals: base.globals,
            deckValues: deckValues ?? base.deckValues, todayValues: todayValues ?? base.todayValues, ranges: base.ranges,
            choices: base.choices, todayDate: base.todayDate)
        values = Dictionary(uniqueKeysWithValues: snapshot.presets.map { ($0.id, $0) })
        selected = snapshot.openingPreset
        for (row, value) in snapshot.deckValues { deck[row.deckField!] = value }
        for (row, value) in snapshot.todayValues { deck[row.todayField!] = value }
    }
    private static func name(_ field: OptionField) -> String {
        DeckOptionsPageRow.allCases.first { $0.field == field }?.rawValue ?? String(describing: field)
    }
    func select(_ preset: Int64) async throws { calls.append("select \(preset)"); selected = preset }
    func set(_ field: OptionField, preset: Int64?, value: OptionValue) async throws {
        let shown: String
        switch value {
        case .number(let v): shown = "\(v)"
        case .boolean(let b): shown = "\(b)"
        case .text(let t): shown = t
        case .steps(let m): shown = "\(m)"
        case .none: shown = "none"
        }
        calls.append("set \(Self.name(field)) \(preset.map(String.init) ?? "deck") \(shown)")
        if let failure = setFailure { setFailure = nil; throw failure }
        if let preset { values[preset]?.values[field] = value }
        else if case .number(let v) = value { deck[field] = v }
        else if case .none = value { deck[field] = nil }
    }
    func setSteps(_ field: OptionField, preset: Int64, text: String) async throws -> (minutes: [Float], text: String)? {
        calls.append("steps \(Self.name(field)) \(preset) \(text)")
        let tokens = text.split(whereSeparator: \.isWhitespace).map(String.init)
        var minutes: [Float] = []
        for token in tokens {
            let unit = token.last.flatMap { "smhd".contains($0) ? $0 : nil }
            guard let number = Float(unit == nil ? token : String(token.dropLast())), number > 0 else {
                values[preset]?.values[field] = .text(text); return nil
            }
            minutes.append(number * ["s": 1 / 60, "m": 1, "h": 60, "d": 1440][unit ?? "m"]!)
        }
        values[preset]?.values[field] = .steps(minutes)
        return (minutes, tokens.joined(separator: " "))
    }
    func addPreset(name: String) async throws -> DeckOptionsPageSnapshot {
        calls.append("add \(name)")
        if let gate = core.addGate { await gate.hold() }
        if let failure = core.addFailure { core.addFailure = nil; throw failure }
        let id = min(values.keys.min() ?? 0, 0) - 1
        let canonical = values.values.contains { $0.name == name } ? name + "1894701600" : name
        values[id] = DeckOptionsPagePreset(id: id, name: canonical, storedUseCount: 0,
            newPerDay: 20, reviewsPerDay: 200, desiredRetention: 0.9,
            displayOrder: Dictionary(uniqueKeysWithValues: DeckOptionsSection.displayOrder.rows.map { ($0, Int32(0)) }),
            values: pageSectionValues, stepsText: [.learnSteps: "1m 10m", .relearnSteps: "10m"])
        selected = id
        snapshot = DeckOptionsPageSnapshot(deckID: snapshot.deckID, deckName: snapshot.deckName,
            assignedPreset: snapshot.assignedPreset, openingPreset: id,
            presets: values.values.sorted { $0.name < $1.name }, globals: snapshot.globals,
            deckValues: snapshot.deckValues, todayValues: snapshot.todayValues, ranges: snapshot.ranges,
            choices: snapshot.choices, todayDate: snapshot.todayDate)
        return snapshot
    }
    func issues() async throws -> [DeckOptionsPageIssue] {
        if let gate = core.issuesGate { core.issuesGate = nil; await gate.hold() }
        if let failure = core.issuesFailure { core.issuesFailure = nil; throw failure }
        var issues: [DeckOptionsPageIssue] = []
        for preset in values.values.sorted(by: { $0.id < $1.id }) {
            for row in DeckOptionsPageRow.allCases {
                if case .text(let text)? = preset.values[row.field], row.kind == .steps {
                    let bad = text.split(whereSeparator: \.isWhitespace).first { !Self.isStep(String($0)) }
                    issues.append(.init(row: row, preset: preset.id, code: .stepMalformed, severity: .error,
                                        params: ["token": bad.map(String.init) ?? ""]))
                }
                guard let value = preset.number(row), let range = snapshot.ranges[row] else { continue }
                if !range.contains(value) {
                    issues.append(.init(row: row, preset: preset.id, code: .outOfRange, severity: .error))
                } else if row.kind == .integer, value.rounded() != value {
                    issues.append(.init(row: row, preset: preset.id, code: .notWhole, severity: .error))
                }
            }
        }
        for row in DeckOptionsPageRow.scoped {
            if let field = row.deckField, let value = deck[field], !snapshot.ranges[row]!.contains(value),
               snapshot.deckValues[row] != value {
                issues.append(.init(row: row, preset: nil, code: .outOfRange, severity: .error))
            }
        }
        if let preset = values[selected] {
            // The values the rows show (O4.3, O14.6), deck values included.
            func shown(_ row: DeckOptionsPageRow) -> Double {
                row.todayField.flatMap { deck[$0] } ?? row.deckField.flatMap { deck[$0] } ?? preset.number(row) ?? 0
            }
            let expected = min(9999, 10 * shown(.newPerDay))
            if shown(.reviewsPerDay) < expected {
                issues.append(.init(row: .reviewsPerDay, preset: nil, code: .reviewsBelowTenTimesNew,
                    severity: .warning, params: ["expected": String(Int(expected))]))
            }
            if shown(.desiredRetention) < 0.8 {
                issues.append(.init(row: .desiredRetention, preset: nil, code: .retentionLow,
                    severity: shown(.desiredRetention) < 0.7 ? .strongWarning : .warning))
            }
        }
        return issues
    }
    /// O5.1, as far as these tests need it: digits and an optional unit letter.
    private static func isStep(_ token: String) -> Bool {
        var digits = token
        if let last = digits.last, "smhd".contains(last) { digits.removeLast() }
        return !digits.isEmpty && digits.allSatisfy(\.isNumber)
    }
    func ignoreCount(preset: Int64, date: String) async throws -> DeckOptionsIgnoreCount {
        calls.append("count \(preset) \(date)")
        return DeckOptionsIgnoreCount(included: 7, total: 10, warning: false)
    }
    func save() async throws -> UInt64 {
        calls.append("save")
        if let gate = core.saveGate { await gate.hold() }
        let generation = try core.saveResult.get()
        savedPresets = values.values.sorted { $0.id < $1.id }; savedSelection = selected
        savedDeckValues = deck
        return generation
    }
    func cancel() async {}
}

@MainActor
final class PageGate {
    private var didEnter = false
    private var entry: CheckedContinuation<Void, Never>?
    private var continuation: CheckedContinuation<Void, Never>?
    private(set) var abandoned = false
    func entered() async {
        if didEnter || abandoned { return }
        await withCheckedContinuation { entry = $0 }
    }
    /// The save ended without reaching the gate: the wait ends, so the test fails instead of hanging.
    func abandon() { if !didEnter { abandoned = true; entry?.resume(); entry = nil } }
    func hold() async {
        await withCheckedContinuation {
            continuation = $0; didEnter = true; entry?.resume(); entry = nil
        }
    }
    func release() { continuation?.resume(); continuation = nil }
}

private let pageChoices: [DeckOptionsPageRow: [Int32]] = [
    .newGatherPriority: [0, 5, 1, 2, 3, 4], .newSortOrder: [0, 1, 2, 3, 4],
    .newMix: [0, 1, 2], .interdayLearningMix: [0, 1, 2],
    .reviewOrder: [0, 1, 2, 3, 4, 6, 5, 7, 11, 12, 8, 9, 10],
    .insertOrder: [0, 1], .leechAction: [0, 1], .questionAction: [0, 1], .answerAction: [0, 1, 2, 3, 4],
]

private let pageRanges: [DeckOptionsPageRow: ClosedRange<Double>] = [
    .newPerDay: 0...9999, .reviewsPerDay: 0...9999, .desiredRetention: 0.7...0.99,
    .minimumLapseInterval: 1...9999, .leechThreshold: 1...9999, .maximumInterval: 1...36500,
    .historicalRetention: 0.7...0.97, .secondsToShowQuestion: 0...9999, .secondsToShowAnswer: 0...9999,
]

/// O3's defaults for the section pages' options.
private let pageSectionValues: [OptionField: OptionValue] = [
    .learnSteps: .steps([1, 10]), .relearnSteps: .steps([10]), .newCardInsertOrder: .number(0),
    .minimumLapseInterval: .number(1), .leechThreshold: .number(8), .leechAction: .number(1),
    .buryNew: .boolean(false), .buryReviews: .boolean(false), .buryInterdayLearning: .boolean(false),
    .disableAutoplay: .boolean(false), .skipQuestionWhenReplayingAnswer: .boolean(false),
    .secondsToShowQuestion: .number(0), .secondsToShowAnswer: .number(0), .waitForAudio: .boolean(true),
    .questionAction: .number(0), .answerAction: .number(0), .maximumReviewInterval: .number(36500),
    .historicalRetention: .number(0.9), .ignoreRevlogsBeforeDate: .text(""),
]
