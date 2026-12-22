import CoreBridge
import Foundation
import Testing
@testable import AppModel

/// N15.3: the sheet's page, its steps and its words.
@MainActor struct MeguriCollectionChoiceTests {
    private typealias Choice = MeguriCollectionChoice
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    @Test func thePageFollowsTheQuestionThenTheTransfer() {
        #expect(Choice.phase(asks: false, works: true, keeps: nil, stage: nil, ready: false) == .reading)
        #expect(Choice.phase(asks: true, works: false, keeps: nil, stage: .preview, ready: false) == .choosing)
        #expect(Choice.phase(asks: true, works: true, keeps: .keepDevice, stage: .preview, ready: false) == .transferring)
        // The collection is in place before its media is.
        for stage in [MeguriSetupStage.media, .mediaPaused, .mediaStopped] {
            #expect(Choice.phase(asks: false, works: true, keeps: .keepServer, stage: stage, ready: false) == .done)
        }
        #expect(Choice.phase(asks: false, works: false, keeps: .keepServer, stage: nil, ready: true) == .done)
        // A failure ends with neither a question nor a kept collection.
        #expect(Choice.phase(asks: false, works: false, keeps: .keepDevice, stage: nil, ready: false) == .stopped)
        #expect(Choice.phase(asks: false, works: false, keeps: nil, stage: nil, ready: true) == .settled)
        #expect(Choice.phase(asks: false, works: false, keeps: nil, stage: .failed, ready: true) == .stopped)
        // The binding from before the transfer is not its end.
        #expect(Choice.phase(asks: false, works: true, keeps: .keepServer, stage: nil, ready: true) == .transferring)
    }
    @Test func aStepNeverGoesBackWhenAPhaseNameRepeats() {
        #expect(Choice.step(keeps: .keepDevice, phase: .checking, seen: [.checking]) == 0)
        #expect(Choice.step(keeps: .keepDevice, phase: .uploading, seen: [.checking, .uploading]) == 1)
        #expect(Choice.step(keeps: .keepDevice, phase: .checking, seen: [.uploading, .checking]) == 2)
        #expect(Choice.step(keeps: .keepDevice, phase: .finalizingCollection, seen: [.uploading, .finalizingCollection]) == 2)
        // A refused answer reads both sides again: it replaced nothing.
        #expect(Choice.step(keeps: .keepDevice, phase: .finalizingCollection, seen: [.checking, .finalizingCollection]) == 0)
        #expect(Choice.step(keeps: .keepServer, phase: .finalizingCollection, seen: [.finalizingCollection]) == 0)
        #expect(Choice.step(keeps: .keepServer, phase: .backup, seen: [.backup]) == 0)
        #expect(Choice.step(keeps: .keepServer, phase: .checking, seen: [.backup, .downloading, .checking]) == 1)
        #expect(Choice.step(keeps: .keepServer, phase: .committing, seen: [.downloading, .replacing, .committing]) == 2)
    }
    @Test func listsAndLossesUseTheSameWords() {
        let device = MeguriSetupDifference(reviews: 412, firstReviewMs: 1_799_000_000_000,
            notesAdded: .init(notes: 26, decks: [.init(name: "Japanese", notes: 26)]), cardsChanged: 3)
        let server = MeguriSetupDifference(notesEdited: .init(notes: 1, decks: [.init(name: "Spanish", notes: 1)]))
        let value = MeguriSetupComparison(device: device, server: server)
        let rows = MeguriChoiceText.rows(device, now: now)
        #expect(rows.map(\.title) == ["412 reviews", "26 notes", "3 changed cards"])
        #expect(rows[1].detail == "Japanese")
        #expect(MeguriChoiceText.loss(.device, value, now: now).hasPrefix("You lose 412 reviews, 26 notes, and 3 changed cards from this "))
        #expect(MeguriChoiceText.loss(.server, value, now: now) == "You lose 1 edited note from the server.")
        let decks = MeguriSetupDifference(notesEdited: .init(notes: 9, decks: [.init(name: "Spanish", notes: 4), .init(name: "German", notes: 1)], otherDecks: 2))
        #expect(MeguriChoiceText.rows(decks, now: now).first?.detail == "Spanish 4 · German 1 · 2 more decks")
    }
    @Test func nothingIsLostIsSaidOnlyWhenItIsTrue() {
        let same = MeguriSetupComparison(device: .init(), server: .init())
        #expect(MeguriChoiceText.loss(.server, same, now: now) == "Nothing is lost.")
        let settings = MeguriSetupComparison(device: .init(), server: .init(), settingsDiffer: true)
        #expect(MeguriChoiceText.loss(.server, settings, now: now) == "Only settings and tags can change.")
        #expect(MeguriChoiceText.summary(settings) != MeguriChoiceText.summary(same))
        // Every difference has a row, so a side that loses something always says so.
        let named = MeguriSetupDifference.Named(count: 1, first: "A")
        for value in [MeguriSetupDifference(cardsAdded: 1), .init(cardsChanged: 1), .init(decks: named), .init(noteTypes: named), .init(presets: named)] {
            #expect(!value.isEmpty && !MeguriChoiceText.rows(value, now: now).isEmpty)
        }
    }
    @Test func onlyARowThatCanRunAChoiceKeepsACollection() {
        #expect(SyncCoordinator.meguriSetupKeeps(.ask, .keepDevice) == .keepDevice)
        #expect(SyncCoordinator.meguriSetupKeeps(.uploadToEmptyServer, .noQuestion) == .keepDevice)
        #expect(SyncCoordinator.meguriSetupKeeps(.ask, .noQuestion) == nil)
    }
}
