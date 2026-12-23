@testable import CoreBridge
import Foundation
import Testing
@testable import AppModel

/// N20.8 and `review/card-actions` A4, A5 at the model level: Bury Card and
/// Suspend Card on the presented card, the next card, the announcement, the
/// error path, and an undo that leaves the answers alone.
extension ReviewCoordinatorTests {
    private static func mutation(next: Int64, removed: Int64) -> SchedMutation {
        let changes = ChangeSet(wholeCollection: false, source: .userUndoable, cards: [], notes: [], notetypes: [],
            decks: [], deckConfigs: [], configKeys: [], tags: [], revlogAdded: [], revlogRemoved: [],
            mediaAdded: [], mediaRemoved: [], skippedIncomingCards: [], skippedIncomingNotes: [],
            skippedIncomingDecks: [], collectionRow: false)
        return SchedMutation(summary: MutationSummary(seq: 1, generation: 1, undoName: "Bury", changes: changes,
            pastCancelPoint: true), count: 1, headDiff: ReviewHeadDiff(head: head(next), marks: [], removed: [removed]))
    }

    @Test(arguments: [ReviewCardAction.bury, .suspend])
    func aCardActionShowsTheNextCardOnItsQuestionAndAnnouncesIt(action: ReviewCardAction) async throws {
        let fixture = Fixture()
        await fixture.model.start()
        fixture.model.reveal(); await fixture.model.settled()
        var calls: [(ReviewCardAction, Int64, UInt64)] = []
        fixture.model.startCardAction = { action, card, session in
            calls.append((action, card, session))
            return Self.mutation(next: 2, removed: card)
        }
        #expect(fixture.model.canActOnCard)
        fixture.model.act(action)
        #expect(!fixture.model.canActOnCard, "One action at a time")
        await fixture.model.settled()
        #expect(calls.count == 1 && calls.first?.0 == action && calls.first?.1 == 1 && calls.first?.2 == 5)
        #expect(fixture.model.item?.cardId == 2 && fixture.model.phase == .question)
        #expect(fixture.model.cardActionAnnouncement?.action == action)
        #expect(fixture.client.answers == 0 && fixture.model.record.answers.isEmpty, "No answer is recorded (A1)")
        _ = await fixture.model.end()
    }

    @Test(arguments: [false, true])
    func aFailedCardActionKeepsTheCardOnItsSideAndSaysWhy(answerSide: Bool) async throws {
        let fixture = Fixture()
        await fixture.model.start()
        fixture.now = 10
        if answerSide { fixture.model.reveal(); await fixture.model.settled() }
        let presented = fixture.surface.presented
        fixture.model.startCardAction = { _, _, _ in throw BridgeError.internal("refused") }
        fixture.now = 12
        fixture.model.act(.suspend); await fixture.model.settled()
        #expect(fixture.model.item?.cardId == 1 && fixture.model.phase == (answerSide ? .answer : .question))
        #expect(fixture.surface.presented == presented, "Nothing is presented again (A1)")
        #expect(fixture.model.notice != nil && fixture.model.cardActionAnnouncement == nil)
        if answerSide {
            fixture.now = 15
            fixture.model.rate(.good); await fixture.model.settled()
            #expect(fixture.client.elapsed == [15_000], "12 s before the action and 3 s after: the timer went on")
        }
        _ = await fixture.model.end()
    }

    @Test func undoingABuryLeavesTheAnswersAlone() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        fixture.model.reveal(); await fixture.model.settled()
        fixture.model.rate(.good); await fixture.model.settled()
        #expect(fixture.model.record.answers.count == 1)
        fixture.model.startCardAction = { _, card, _ in Self.mutation(next: 3, removed: card) }
        // The bury is the newest step; the screen reads it after the bury.
        fixture.client.undoStep = (name: "Bury", kind: .other)
        fixture.model.act(.bury); await fixture.model.settled()
        fixture.client.restoredHead = Self.head(2)
        fixture.model.restore(); await fixture.model.settled()
        #expect(fixture.model.item?.cardId == 2, "The buried card comes back on screen")
        #expect(fixture.model.record.answers.count == 1 && fixture.model.record.undone.isEmpty)
        _ = await fixture.model.end()
    }

    @Test func cardActionsWaitWhileTheEditFormIsOpen() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        #expect(fixture.model.beginEditingNote())
        #expect(!fixture.model.canActOnCard)
        var calls = 0
        fixture.model.startCardAction = { _, card, _ in calls += 1; return Self.mutation(next: 2, removed: card) }
        fixture.model.act(.bury); await fixture.model.settled()
        #expect(calls == 0 && fixture.model.item?.cardId == 1)
        fixture.model.endEditingNote(saved: false); await fixture.model.settled()
        #expect(fixture.model.canActOnCard)
        _ = await fixture.model.end()
    }

    // MARK: Delete Note (A6)

    /// A model whose note has the counts `cards`, one per read, and whose
    /// deletion shows card 2.
    private final class Deletion {
        var cards: [UInt64]
        var reads: [Int64] = []
        var deleted: [(note: Int64, cards: UInt64, session: UInt64)] = []
        var count: UInt64 = 1
        var error: BridgeError?
        var failing: () -> Void = {}
        init(cards: [UInt64], on model: ReviewCoordinator) {
            self.cards = cards
            model.noteDeletionFacts = { [self] note in
                reads.append(note)
                return NoteDeletionFacts(cards: self.cards.count > 1 ? self.cards.removeFirst() : self.cards[0], sortField: " a word ")
            }
            model.startNoteDeletion = { [self] note, cards, session in
                if let error { self.error = nil; failing(); throw error }
                deleted.append((note, cards, session))
                return NoteDeletion(summary: nil, count: count,
                                    headDiff: ReviewHeadDiff(head: ReviewCoordinatorTests.head(2), marks: [], removed: [1]))
            }
        }
    }

    @Test func aNoteWithOneCardIsDeletedAtOnce() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        fixture.model.reveal(); await fixture.model.settled()
        let note = try #require(fixture.model.item?.noteId)
        let deletion = Deletion(cards: [1], on: fixture.model)
        fixture.model.act(.deleteNote)
        #expect(!fixture.model.canActOnCard && !fixture.model.canRate && !fixture.model.canUndo, "One action at a time")
        await fixture.model.settled()
        #expect(fixture.model.deleteQuestion == nil && !fixture.model.formOpen)
        #expect(deletion.reads == [note] && deletion.deleted.count == 1 && deletion.deleted.first?.note == note && deletion.deleted.first?.session == 5)
        #expect(fixture.model.item?.cardId == 2 && fixture.model.phase == .question)
        #expect(fixture.model.cardActionAnnouncement?.action == .deleteNote)
        #expect(fixture.client.answers == 0 && fixture.model.record.answers.isEmpty)
        #expect(fixture.model.canActOnCard)
        _ = await fixture.model.end()
    }

    @Test func aNoteWithSeveralCardsAsksFirstAndCancelChangesNothing() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        fixture.now = 10
        fixture.model.reveal(); await fixture.model.settled()
        let deletion = Deletion(cards: [3], on: fixture.model)
        fixture.model.act(.deleteNote); await fixture.model.settled()
        let question = try #require(fixture.model.deleteQuestion)
        #expect(question.cards == 3 && question.sortField == " a word ")
        #expect(fixture.model.phase == .answer && !fixture.model.canRate && !fixture.model.canActOnCard && !fixture.model.canUndo)
        let presented = fixture.surface.presented
        fixture.model.requestRefresh(); await fixture.model.settled()
        #expect(fixture.model.deleteQuestion == question && fixture.surface.presented == presented, "A refresh waits for the answer")
        fixture.now = 15
        fixture.model.cancelDelete(question); await fixture.model.settled()
        #expect(deletion.deleted.isEmpty && fixture.model.item?.cardId == 1 && fixture.model.phase == .answer)
        #expect(fixture.model.deleteQuestion == nil && fixture.model.cardActionAnnouncement == nil)
        fixture.model.rate(.good); await fixture.model.settled()
        #expect(fixture.client.elapsed == [15_000], "The timer kept running under the question (A12)")
        _ = await fixture.model.end()
    }

    @Test func theQuestionsDeleteCountsAgainAndAsksAgainWhenTheCountChanged() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        let deletion = Deletion(cards: [2, 3, 3], on: fixture.model)
        fixture.model.act(.deleteNote); await fixture.model.settled()
        let first = try #require(fixture.model.deleteQuestion)
        fixture.model.confirmDelete(first); await fixture.model.settled()
        let second = try #require(fixture.model.deleteQuestion)
        #expect(second.cards == 3 && second.id != first.id && deletion.deleted.isEmpty)
        fixture.model.confirmDelete(first); fixture.model.cancelDelete(first); await fixture.model.settled()
        #expect(fixture.model.deleteQuestion == second)
        #expect(deletion.deleted.isEmpty, "Only the question on screen is answered")
        fixture.model.confirmDelete(second); await fixture.model.settled()
        #expect(deletion.deleted.map(\.cards) == [3] && fixture.model.item?.cardId == 2 && fixture.model.deleteQuestion == nil)
        _ = await fixture.model.end()
    }

    @Test func aFailedDeletionKeepsTheCardAndSaysWhy() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        let deletion = Deletion(cards: [1], on: fixture.model)
        deletion.error = .internal("refused")
        fixture.model.act(.deleteNote); await fixture.model.settled()
        #expect(fixture.model.item?.cardId == 1 && fixture.model.phase == .question && fixture.model.notice != nil)
        #expect(fixture.model.cardActionAnnouncement == nil && fixture.model.canActOnCard)
        fixture.model.noteDeletionFacts = { _ in throw BridgeError.internal("gone") }
        fixture.model.act(.deleteNote); await fixture.model.settled()
        #expect(fixture.model.item?.cardId == 1 && !fixture.model.formOpen && fixture.model.canActOnCard)
        _ = await fixture.model.end()
    }

    /// N24.3: in Study's walk Undo reaches this session's own steps, and a
    /// deletion is one even before the first answer.
    @Test func undoReachesADeletionMadeBeforeAnyAnswerInAWalk() async throws {
        let fixture = Fixture()
        fixture.model.sessionScopedUndo = true
        fixture.client.undoStep = (name: "Delete Note", kind: .other)
        fixture.client.undoStepIsForeign = true
        await fixture.model.start()
        #expect(!fixture.model.canUndo, "The step is another session's")
        fixture.client.undoStepIsForeign = false
        _ = Deletion(cards: [1], on: fixture.model)
        fixture.model.act(.deleteNote); await fixture.model.settled()
        #expect(fixture.model.canUndo)
        fixture.client.restoredHead = Self.head(1)
        fixture.client.undoStepIsForeign = true
        fixture.model.restore(); await fixture.model.settled()
        #expect(fixture.model.item?.cardId == 1 && !fixture.model.canUndo)
        _ = await fixture.model.end()
    }

    @Test func aCountThatChangesWhileDeletingAsksAgain() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        let deletion = Deletion(cards: [1, 2], on: fixture.model)
        deletion.error = .stale(table: .cards, key: "1")
        // The change that added the card asks for a refresh too, which waits.
        deletion.failing = { fixture.model.requestRefresh() }
        fixture.model.act(.deleteNote); await fixture.model.settled()
        #expect(fixture.model.deleteQuestion?.cards == 2 && deletion.deleted.isEmpty && fixture.model.notice == nil)
        #expect(fixture.model.item?.cardId == 1)
        fixture.model.cancelDelete(try #require(fixture.model.deleteQuestion))
        _ = await fixture.model.end()
    }

    @Test func aNoteAlreadyGoneIsNotAnnouncedAsDeleted() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        let deletion = Deletion(cards: [1], on: fixture.model)
        deletion.count = 0
        fixture.model.act(.deleteNote); await fixture.model.settled()
        #expect(fixture.model.cardActionAnnouncement == nil && fixture.model.notice == nil && !fixture.model.formOpen)
        _ = await fixture.model.end()
    }

    /// The Mac's alert takes the key window, which pauses the review.
    @Test func aDeleteChosenWhilePausedRunsOnResume() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        let deletion = Deletion(cards: [2], on: fixture.model)
        fixture.model.act(.deleteNote); await fixture.model.settled()
        let question = try #require(fixture.model.deleteQuestion)
        try await fixture.model.pause()
        fixture.model.confirmDelete(question)
        #expect(deletion.deleted.isEmpty && fixture.model.formOpen)
        // After a pause the screen reads the session's head again.
        fixture.client.currentHead = Self.head(2)
        try await fixture.model.resume(); await fixture.model.settled()
        #expect(deletion.deleted.count == 1 && fixture.model.item?.cardId == 2 && !fixture.model.formOpen)
        _ = await fixture.model.end()
    }

    /// The media error tells the person to leave: nothing may hold Back to Decks.
    @Test func lostMediaDropsAConfirmedDeletion() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        let deletion = Deletion(cards: [2], on: fixture.model)
        fixture.model.act(.deleteNote); await fixture.model.settled()
        let question = try #require(fixture.model.deleteQuestion)
        fixture.model.confirmDelete(question)
        fixture.model.mediaUnavailable()
        #expect(!fixture.model.formOpen)
        await fixture.model.settled()
        #expect(!fixture.model.formOpen && deletion.deleted.isEmpty && fixture.model.phase == .error)
        _ = await fixture.model.end()
    }

    @Test func endingTheReviewDropsTheQuestion() async throws {
        let fixture = Fixture()
        await fixture.model.start()
        let deletion = Deletion(cards: [2], on: fixture.model)
        fixture.model.act(.deleteNote); await fixture.model.settled()
        let question = try #require(fixture.model.deleteQuestion)
        _ = await fixture.model.end()
        fixture.model.confirmDelete(question)
        #expect(fixture.model.deleteQuestion == nil && deletion.deleted.isEmpty)
    }

    @Test func aDeleteQuestionNamesTheNoteByItsSortField() {
        #expect(NoteDeleteName.shown(" a word ") == "a word")
        #expect(NoteDeleteName.shown("  ") == nil && NoteDeleteName.shown(nil) == nil)
        #expect(NoteDeleteName.shown(String(repeating: "x", count: 41)) == String(repeating: "x", count: 40) + "…")
        #expect(NoteDeleteName.shown(String(repeating: "x", count: 40)) == String(repeating: "x", count: 40))
    }

    @Test func reviewStepsTakeTheirDisplayNames() {
        #expect(ReviewStepNames.display("Answer Card") == "Answer")
        #expect(ReviewStepNames.display("Bury") == "Bury Card")
        #expect(ReviewStepNames.display("Suspend") == "Suspend Card")
        #expect(ReviewStepNames.display("Update Note") == "Edit Note")
        #expect(ReviewStepNames.display("Rename Deck") == "Rename Deck")
    }
}
