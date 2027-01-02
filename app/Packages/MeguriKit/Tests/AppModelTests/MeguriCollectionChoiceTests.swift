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
    @Test func emptyOnlyListsAppearOnlyWhenContainmentIsKnown() {
        let empty = MeguriSetupDifference()
        let notes = MeguriSetupDifference(notesAdded: .init(notes: 1))
        for versions in [MeguriSetupVersions(), .init(notes: .init(notes: 1))] {
            for settings in [false, true] {
                let value = MeguriSetupComparison(device: empty, server: notes, versions: versions, settingsDiffer: settings)
                #expect(MeguriChoiceText.showsOnly(.device, value) == (versions.isEmpty && !settings))
                #expect(MeguriChoiceText.showsOnly(.server, value))
                let reversed = MeguriSetupComparison(device: notes, server: empty, versions: versions, settingsDiffer: settings)
                #expect(MeguriChoiceText.showsOnly(.device, reversed))
                #expect(MeguriChoiceText.showsOnly(.server, reversed) == (versions.isEmpty && !settings))
                let bothEmpty = MeguriSetupComparison(device: empty, server: empty, versions: versions, settingsDiffer: settings)
                for side in [MeguriChoiceText.Side.device, .server] {
                    #expect(MeguriChoiceText.showsOnly(side, bothEmpty) == (versions.isEmpty && !settings))
                }
            }
        }
    }
    @Test func schemaChangeVersionsAreListedOnceWithNeutralCounts() {
        let versions = MeguriSetupVersions(notes: .init(notes: 27, decks: [.init(name: "Japanese", notes: 27)]),
            noteTypes: .init(count: 1, first: "Country"))
        let value = MeguriSetupComparison(device: .init(), server: .init(), versions: versions, laterVersion: .server,
            deviceLatestActivityMs: 1_799_000_000_000, serverLatestActivityMs: 1_800_000_000_000)
        #expect(!value.same && !versions.isEmpty)
        #expect(MeguriChoiceText.rows(value.device, now: now).isEmpty)
        #expect(MeguriChoiceText.rows(value.server, now: now).isEmpty)
        let rows = MeguriChoiceText.versionRows(value.versions)
        #expect(rows.map(\.title) == ["27 notes", "1 note type"])
        #expect(rows.map(\.detail) == ["Japanese", "Country"])
        #expect(MeguriChoiceText.summary(value) == "The items in “Different versions” were edited more recently on Meguri Sync. Keeping one collection replaces the other.")
        #expect(MeguriChoiceText.loss(.server, value, now: now) == "This replaces the server’s versions of these items.")
        #expect(MeguriChoiceText.loss(.device, value, now: now) == "This replaces the versions on this \(MeguriChoiceText.device).")
    }
    @Test func versionDirectionIsDescriptiveAndNeverClaimsContainment() {
        let versions = MeguriSetupVersions(notes: .init(notes: 1))
        let device = MeguriSetupComparison(device: .init(), server: .init(), versions: versions, laterVersion: .device)
        let undirected = MeguriSetupComparison(device: .init(), server: .init(), versions: versions)
        #expect(MeguriChoiceText.summary(device) == "The items in “Different versions” were edited more recently on this \(MeguriChoiceText.device). Keeping one collection replaces the other.")
        // Core uses no direction for ties, unknown times and mixed directions.
        #expect(MeguriChoiceText.summary(undirected) == "Some items have different versions. Keeping one collection replaces the other.")
        for value in [device, undirected] {
            #expect(!MeguriChoiceText.summary(value).contains("everything"))
            #expect(!MeguriChoiceText.loss(.device, value, now: now).contains("Nothing is lost"))
        }
        let named = MeguriSetupDifference.Named(count: 2, first: "A / B")
        #expect(MeguriChoiceText.versionRows(.init(cards: 2, decks: named, noteTypes: named, presets: named)).map(\.title)
            == ["2 cards", "2 note types", "2 decks", "2 deck presets"])
    }
    @Test func partialDeckCoverageKeepsItsCount() {
        let versions = MeguriSetupVersions(notes: .init(notes: 10, decks: [.init(name: "Geography", notes: 1)]))
        let rows = MeguriChoiceText.versionRows(versions)
        #expect(rows.map(\.title) == ["10 notes"])
        #expect(rows.map(\.detail) == ["Geography 1"])
    }
    @Test func pairedVersionsDoNotHideExclusiveLossesOrSettings() {
        let value = MeguriSetupComparison(device: .init(notesAdded: .init(notes: 3)), server: .init(reviews: 2),
            versions: .init(notes: .init(notes: 27), noteTypes: .init(count: 1)), laterVersion: .server, settingsDiffer: true)
        #expect(MeguriChoiceText.loss(.server, value, now: now)
            == "This replaces the server’s versions of these items. You lose 2 reviews from the server. This also replaces settings or tags on the server.")
        #expect(MeguriChoiceText.loss(.device, value, now: now)
            == "This replaces the versions on this \(MeguriChoiceText.device). You lose 3 notes from this \(MeguriChoiceText.device). This also replaces settings or tags on this \(MeguriChoiceText.device).")
        #expect(MeguriChoiceText.summary(value)
            == "The items in “Different versions” were edited more recently on Meguri Sync. Keeping one collection replaces the other. Other changes may also be lost.")
        // Settings alone, or rows on either side, also need the heads-up.
        for (device, server, settings) in [
            (MeguriSetupDifference(), MeguriSetupDifference(), true),
            (.init(reviews: 1), .init(), false), (.init(), .init(reviews: 1), false)
        ] {
            let mixed = MeguriSetupComparison(device: device, server: server, versions: value.versions, settingsDiffer: settings)
            #expect(MeguriChoiceText.summary(mixed)
                == "Some items have different versions. Keeping one collection replaces the other. Other changes may also be lost.")
        }
        // Equal totals on distinct rows remain the side-only counts the core supplied.
        let distinct = MeguriSetupComparison(device: .init(notesAdded: .init(notes: 3)), server: .init(notesAdded: .init(notes: 3)))
        #expect(distinct.versions.isEmpty)
        #expect(MeguriChoiceText.loss(.server, distinct, now: now) == "You lose 3 notes from the server.")
        let settingsAndRows = MeguriSetupComparison(device: .init(notesAdded: .init(notes: 3)), server: .init(), settingsDiffer: true)
        #expect(MeguriChoiceText.loss(.device, settingsAndRows, now: now)
            == "You lose 3 notes from this \(MeguriChoiceText.device). This also replaces settings or tags on this \(MeguriChoiceText.device).")
        #expect(MeguriChoiceText.loss(.server, settingsAndRows, now: now) == "Only settings and tags can change.")
        #expect(MeguriChoiceText.summary(settingsAndRows) == "The collections differ in content and settings or tags. Keeping either collection replaces the other.")
    }
    @Test func readyActivityUsesOnlyRecordedMillisecondsAndAlwaysNamesBothSides() {
        let device: Int64 = 1_799_000_000_000, server: Int64 = 1_800_000_000_123
        let fallback = MeguriSetupSide(notes: 27, cards: 27, reviews: 0, mediaFiles: nil, lastChangeMs: 1_900_000_000_000)
        let value = MeguriSetupComparison(device: .init(), server: .init(), deviceLatestActivityMs: device, serverLatestActivityMs: server)
        #expect(value.same) // Activity alone changes no difference group or equality of their contents.
        #expect(value.device.isEmpty && value.server.isEmpty && value.versions.isEmpty)
        #expect(MeguriChoiceText.activity(.device, comparison: value, fallback: fallback, now: now)
            == "Latest edit or review\n\(SyncText.instant(device, now: now))")
        #expect(MeguriChoiceText.activity(.server, comparison: value, fallback: fallback, now: now)
            == "Latest edit or review\n\(SyncText.instant(server, now: now))")
        for stamp in [0, -1, 253_402_300_800_000, Int64.max] {
            let unknown = MeguriSetupComparison(device: .init(), server: .init(), deviceLatestActivityMs: stamp, serverLatestActivityMs: stamp)
            for side in [MeguriChoiceText.Side.device, .server] {
                #expect(MeguriChoiceText.activity(side, comparison: unknown, fallback: fallback, now: now) == "Latest edit or review unavailable")
            }
        }
    }
    @Test func failedComparisonShowsAvailableChangeOrExplicitUnknownForBothSides() {
        let fallback = MeguriSetupSide(notes: 27, cards: 27, reviews: 0, mediaFiles: nil,
            lastChangeMs: 1_799_000_000_000, lastReviewMs: 1_800_000_000_000)
        for side in [MeguriChoiceText.Side.device, .server] {
            #expect(MeguriChoiceText.activity(side, comparison: nil, fallback: fallback, now: now)
                == "Last review\n\(SyncText.instant(1_800_000_000_000, now: now))")
            #expect(MeguriChoiceText.activity(side, comparison: nil, fallback: nil, now: now) == "Latest edit or review unavailable")
            let changeOnly = MeguriSetupSide(notes: 27, cards: 27, reviews: 0, mediaFiles: nil, lastChangeMs: 1_799_000_000_000)
            #expect(MeguriChoiceText.activity(side, comparison: nil, fallback: changeOnly, now: now)
                == "Last changed \(SyncText.instant(1_799_000_000_000, now: now))")
            for change in [1_800_000_000_000, 1_800_000_001_000] as [Int64] {
                let changed = MeguriSetupSide(notes: 27, cards: 27, reviews: 1, mediaFiles: nil,
                    lastChangeMs: change, lastReviewMs: 1_800_000_000_000)
                #expect(MeguriChoiceText.activity(side, comparison: nil, fallback: changed, now: now)
                    == "Last changed \(SyncText.instant(change, now: now))")
            }
            for change in [nil, 0, -1, 253_402_300_800_000, Int64.max] as [Int64?] {
                let reviewOnly = MeguriSetupSide(notes: 27, cards: 27, reviews: 1, mediaFiles: nil,
                    lastChangeMs: change, lastReviewMs: 1_800_000_000_000)
                #expect(MeguriChoiceText.activity(side, comparison: nil, fallback: reviewOnly, now: now)
                    == "Last review\n\(SyncText.instant(1_800_000_000_000, now: now))")
                let noActivity = MeguriSetupSide(notes: 27, cards: 27, reviews: 0, mediaFiles: nil,
                    lastChangeMs: change, lastReviewMs: change)
                #expect(MeguriChoiceText.activity(side, comparison: nil, fallback: noActivity, now: now)
                    == "Latest edit or review unavailable")
            }
        }
    }
    @Test func onlyARowThatCanRunAChoiceKeepsACollection() {
        #expect(SyncCoordinator.meguriSetupKeeps(.ask, .keepDevice) == .keepDevice)
        #expect(SyncCoordinator.meguriSetupKeeps(.uploadToEmptyServer, .noQuestion) == .keepDevice)
        #expect(SyncCoordinator.meguriSetupKeeps(.ask, .noQuestion) == nil)
    }
}
