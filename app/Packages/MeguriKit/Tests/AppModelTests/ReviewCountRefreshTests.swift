@testable import CoreBridge
import Foundation
import Testing
@testable import AppModel

extension ReviewCollectionStartupTests {
@MainActor
@Suite(.serialized) struct ReviewCountRefreshTests {
    private typealias CancellableGate = ReviewCoordinatorTests.CancellableGate
    @Test(arguments: [false, true])
    func twentyAnswersDeferTheTreeUntilTheTerminalScreen(waiting: Bool) async throws {
        let fixture = Fixture()
        await fixture.start()
        let revision = fixture.owner.deckSearchRevision
        for seq in 1...20 { fixture.deliver(Self.answer(), seq: UInt64(seq)) }
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == 0)
        #expect(fixture.owner.deckSearchRevision == revision + 20)
        fixture.nextCount = 0
        fixture.review.client.answerHead = .accepted(headDiff: .init(
            head: ReviewCoordinatorTests.emptyHead(waiting ? .waitingUntil(instant: 4_000_000_000) : .finished),
            marks: [], removed: [1]), leech: false, suspended: false, rolledOver: false)
        fixture.review.model.reveal(); await fixture.review.model.settled()
        fixture.review.model.rate(.good); await fixture.review.model.settled()
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == 1)
        #expect(fixture.owner.deck(1)?.counts.new == 0)
        await fixture.owner.finishReview()
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == 1)
    }

    @Test(arguments: [false, true])
    func answerUndoAndSiblingBurialOnlyMarkStale(undo: Bool) async {
        let fixture = Fixture()
        await fixture.start()
        fixture.deliver(Self.answer(undo: undo, config: "lastUnburied", source: .userNonUndoable))
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == 0)
        fixture.nextCount = 7
        await fixture.owner.finishReview()
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == 1)
        #expect(fixture.owner.review == nil && fixture.owner.navigation.review == nil)
        #expect(fixture.owner.deck(1)?.counts.new == 7)
    }

    @Test(arguments: ["rename", "sync", "rollover", "note", "config", "whole", "generation", "deckAdded", "collectionRow", "noReview"])
    func otherChangesStillRefreshAtOnce(kind: String) async {
        let fixture = Fixture()
        await fixture.start()
        fixture.deliver(Self.answer())
        switch kind {
        case "rollover":
            fixture.owner.receive(CoreEvent(seq: 2, generation: 1, kind: .rolledOver(oldDay: 1, newDay: 2)))
        case "noReview":
            fixture.owner.navigation.endReview()
            fixture.deliver(Self.answer())
        default:
            fixture.deliver(Self.answer(
                config: kind == "config" ? "newSpread" : nil,
                source: kind == "sync" ? .syncIncoming : .userUndoable,
                notes: kind == "note" ? [.init(id: 1, change: .updated)] : [],
                whole: kind == "whole", deckChange: kind == "deckAdded" ? .added : .updated,
                revlog: kind != "rename", collectionRow: kind == "collectionRow"),
                generation: kind == "generation" ? 0 : 1)
        }
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == 1)
        #expect(await fixture.review.model.end())
    }

    @Test(.timeLimit(.minutes(1))) func navigatingAwayStartsTheReadWhileTheSessionIsStillHeld() async {
        let fixture = Fixture(), held = CancellableGate()
        defer { held.release() }
        await fixture.start()
        fixture.deliver(Self.answer())
        fixture.nextCount = 4
        fixture.review.client.onEnd = { try await held.wait() }
        fixture.owner.navigation.endReview()
        fixture.owner.navigationChanged()
        await held.requested()
        await fixture.owner.waitForCounts()
        #expect(fixture.owner.review != nil && fixture.reads == 1)
        held.release()
        // Joining finishReview also waits for the navigation-owned end operation.
        await fixture.owner.finishReview()
        await fixture.owner.waitForCounts()
        #expect(fixture.owner.review == nil && fixture.owner.deck(1)?.counts.new == 4)
        #expect(fixture.reads == 1)
    }

    @Test(.timeLimit(.minutes(1))) func finishingStartsTheReadBeforeEndAndALateAnswerGetsOneCoalescedRepeat() async {
        let fixture = Fixture(), ending = CancellableGate(), reading = CancellableGate()
        defer { ending.release(); reading.release() }
        await fixture.start()
        fixture.deliver(Self.answer())
        fixture.holdRead = reading
        fixture.review.client.onEnd = { try await ending.wait() }
        let finishing = Task { await fixture.owner.finishReview() }
        await ending.requested()
        await reading.requested()
        #expect(fixture.reads == 1 && fixture.owner.review != nil)
        fixture.nextCount = 3
        fixture.deliver(Self.answer(), seq: 2)
        ending.release(); await finishing.value
        reading.release(); await fixture.owner.waitForCounts()
        #expect(fixture.owner.review == nil && fixture.owner.navigation.review == nil)
        #expect(fixture.owner.deck(1)?.counts.new == 3 && fixture.reads == 2)
    }

    @Test(.timeLimit(.minutes(1))) func aCommitAfterTheTerminalPresentationIsReadWithoutWaitingForTheRecord() async {
        let fixture = Fixture(), saving = CancellableGate()
        defer { saving.release() }
        await fixture.start()
        fixture.review.client.answerHead = .accepted(headDiff: .init(
            head: ReviewCoordinatorTests.emptyHead(.finished), marks: [], removed: [1]),
            leech: false, suspended: false, rolledOver: false)
        fixture.review.model.reveal(); await fixture.review.model.settled()
        fixture.review.model.saveRecord = { _, _ in try await saving.wait() }
        fixture.review.model.rate(.good)
        await saving.requested()
        for _ in 0..<10_000 {
            if fixture.review.model.phase == .finished { break }
            await Task.yield()
        }
        #expect(fixture.review.model.phase == .finished)
        #expect(fixture.reads == 0)
        fixture.deliver(Self.answer())
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == 1)
        saving.release(); await fixture.review.model.settled()
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == 1)
        #expect(await fixture.review.model.end())
    }

    /// `duringRead`: the collection closes off while the read runs, which drops its result.
    @Test(.timeLimit(.minutes(1)), arguments: [false, true])
    func countsAskedForWhileTheCollectionIsBusyAreReadWhenTheReviewEnds(duringRead: Bool) async {
        let fixture = Fixture(), reading = CancellableGate()
        defer { reading.release() }
        await fixture.start()
        fixture.deliver(Self.answer())
        if duringRead {
            fixture.holdRead = reading
            fixture.owner.refreshCounts()
            await reading.requested()
        }
        fixture.owner.receiveLifecycle(.exclusiveBusy(op: .oneWaySync, phase: .working, cancellable: true))
        fixture.owner.refreshCounts()
        reading.release()
        await fixture.owner.waitForCounts()
        let before = fixture.reads
        fixture.nextCount = 5
        fixture.owner.receiveLifecycle(.ready(generation: 1))
        await fixture.owner.waitForCounts()
        // The review still covers the counts.
        #expect(fixture.reads == before)
        await fixture.owner.finishReview()
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == before + 1)
        #expect(fixture.owner.deck(1)?.counts.new == 5)
    }

    /// The refresh starts before the review, so only the answer during its first read needs one.
    @Test(.timeLimit(.minutes(1))) func anAnswerDuringAReadStaysOwedWhenTheRepeatIsDropped() async {
        let fixture = Fixture(), first = CancellableGate(), second = CancellableGate()
        defer { first.release(); second.release() }
        fixture.owner.receiveLifecycle(.ready(generation: 1))
        await fixture.owner.loadCounts()
        fixture.holdRead = first
        fixture.owner.refreshCounts()
        await first.requested()
        fixture.owner.presentReview(fixture.review.model)
        await fixture.review.model.start()
        fixture.deliver(Self.answer())
        fixture.holdRead = second
        fixture.owner.refreshCounts()
        first.release()
        await second.requested()
        fixture.owner.receiveLifecycle(.exclusiveBusy(op: .oneWaySync, phase: .working, cancellable: true))
        second.release()
        await fixture.owner.waitForCounts()
        fixture.owner.receiveLifecycle(.ready(generation: 1))
        fixture.nextCount = 9
        await fixture.owner.finishReview()
        await fixture.owner.waitForCounts()
        #expect(fixture.owner.deck(1)?.counts.new == 9)
    }

    @Test func replacingTheCollectionLeavesTheReadToTheNewCollectionsOpening() async {
        let fixture = Fixture()
        await fixture.start()
        fixture.deliver(Self.answer())
        await fixture.owner.waitForCounts()
        #expect(fixture.reads == 0)
        fixture.nextCount = 6
        fixture.owner.receive(CoreEvent(seq: 2, generation: 2, kind: .collectionReplaced(generation: 2)))
        await fixture.owner.waitForCounts()
        // This synthetic owner never opened a Core host. Completion observes
        // NoCollection; the serialized parent keeps real-host tests away.
        await fixture.owner.waitForCollectionActivation()
        #expect(fixture.owner.review == nil && fixture.owner.navigation.review == nil)
        #expect(fixture.review.model.phase == .ended)
        #expect(fixture.reads == 0 && fixture.owner.deckTreeGeneration == nil)
        await fixture.owner.loadCounts()
        #expect(fixture.owner.deckTreeGeneration == 2 && fixture.owner.deck(1)?.counts.new == 6)
    }

    private static func answer(undo: Bool = false, config: String? = nil, source: OpSource = .userUndoable,
                               notes: [ChangeSet.Row] = [], whole: Bool = false,
                               deckChange: ChangeSet.Change = .updated, revlog: Bool = true,
                               collectionRow: Bool = false) -> ChangeSet {
        ChangeSet(wholeCollection: whole, source: source,
            cards: [.init(id: 1, noteID: 1, change: .updated, memoryStateOnly: false)], notes: notes,
            notetypes: [], decks: [.init(id: 1, change: deckChange)], deckConfigs: [],
            configKeys: config.map { [.init(name: $0, change: .updated)] } ?? [], tags: [],
            revlogAdded: revlog && !undo ? [1] : [], revlogRemoved: revlog && undo ? [1] : [],
            mediaAdded: [], mediaRemoved: [], skippedIncomingCards: [], skippedIncomingNotes: [],
            skippedIncomingDecks: [], collectionRow: collectionRow)
    }

    private final class Fixture {
        let review = ReviewCoordinatorTests.Fixture()
        let owner: ReviewCollection
        var reads = 0
        var nextCount: UInt32 = 20
        var holdRead: CancellableGate?
        init() {
            var configuration = LaunchConfiguration()
            configuration.clock = .fixed(Date(timeIntervalSince1970: 1_800_000_000))
            configuration.collectionLocation = CollectionLocation(directory: review.directory)
            owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
                maintenanceService: BackupServiceProbe())
            owner.studiedTodayService = NoStudiedNumbers()
            owner.loadDeckStudyState = { _ in throw BridgeError.internal("No state scripted") }
            owner.loadMediaIndex = { MediaNameSnapshot(generation: 1, root: URL(filePath: "/tmp/synthetic-media"), names: []) }
            owner.loadDeckTree = { [unowned self] in
                reads += 1
                let count = nextCount, generation = owner.generation
                if let held = holdRead { holdRead = nil; try await held.wait() }
                return CountedDeckTree(generation: generation, nextChangeAt: Int64.max, nodes: [
                    CountedDeckNode(id: 1, name: "Synthetic", filtered: false, studyCollapsed: false,
                        browserCollapsed: false, counts: ReviewCounts(new: count, learning: 0, review: 0), children: [])])
            }
        }
        func start() async {
            owner.receiveLifecycle(.ready(generation: 1))
            await owner.loadCounts()
            owner.presentReview(review.model)
            await review.model.start()
            reads = 0
        }
        func deliver(_ changes: ChangeSet, seq: UInt64 = 1, generation: UInt64 = 1) {
            owner.receive(CoreEvent(seq: seq, generation: generation, kind: .changes(changes)))
        }
    }
    private struct NoStudiedNumbers: StudiedTodayService {
        func numbers() async throws(BridgeError) -> StudiedToday { throw .internal("No numbers scripted") }
    }
}
}
