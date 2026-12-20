@testable import AppModel
@testable import CoreBridge
import CardRendering
import Foundation
import Testing
#if os(macOS)
import AppKit
import WebKit
#endif

/// The Mac Card Preview window's model (N21.12): it opens on the inspector's
/// card, follows the one selected row, keeps its card while several rows are
/// selected, says when the row cannot be shown, and steps Browse's selection.
@MainActor @Suite struct BrowseCardWindowTests {
    typealias Fixture = BrowseInspectorTests.Fixture

    @Test(arguments: [BrowseMode.cards, .notes])
    func chosenSideFollowsRowsSiblingsAndSavesUntilClose(mode: BrowseMode) async throws {
        let fixture = try await Fixture(mode: mode)
        fixture.backend.cards[10] = [NoteCard(id: 1, ord: 0, deckId: 1, originalDeckId: 0),
                                     NoteCard(id: 99, ord: 1, deckId: 1, originalDeckId: 0)]
        let window = fixture.model.cardWindow, inspector = fixture.inspector
        let hold = ResolverHold()
        defer { window.close(); inspector.preview.close(); hold.release() }
        window.preview.resolver = { await hold.wait(); return nil }
        inspector.preview.resolver = { await hold.wait(); return nil }
        window.displayedCard = { window.shown?.card }
        fixture.select([0])
        try await pollUntil { inspector.noteActionTarget() != nil && inspector.preview.requested == 1 }
        window.open()
        #expect(window.preview.side == .question, "a fresh window opens on Front")
        window.preview.selectSide(.answer)
        inspector.preview.selectSide(.answer)
        inspector.showCard(1)
        try await pollUntil { window.preview.requested == 99 }
        #expect(window.preview.side == .answer && inspector.preview.side == .question,
                "the window keeps Back; the separate inspector still resets for a sibling")

        window.step(by: 1)
        try await pollUntil { window.shown?.card == 2 && inspector.noteActionTarget() != nil }
        #expect(window.preview.side == .answer)
        let beforeSave = window.preview.token
        let runtime = try #require(fixture.runtime)
        try await runtime.type(0, "saved on Back")
        runtime.blur()
        try await pollUntil { fixture.backend.saves.count == 1 && window.preview.token > beforeSave }
        #expect(window.preview.side == .answer, "saving keeps Back too")
        window.step(by: -1)
        try await pollUntil { window.shown?.note == 10 && inspector.noteActionTarget() != nil }
        #expect(window.preview.side == .answer)
        window.preview.selectSide(.question)
        window.step(by: 1)
        try await pollUntil { window.shown?.card == 2 && inspector.noteActionTarget() != nil }
        #expect(window.preview.side == .question, "an explicit Front choice is kept as well")
        window.preview.selectSide(.answer)
        window.rowUnavailable()
        #expect(window.preview.side == .answer, "an unavailable row does not forget the choice")
        window.close()
        window.open()
        #expect(window.preview.side == .question, "closing ends the window's side choice")
    }

    #if os(macOS)
    @Test func navigationPreparesBackAndUsesTheLatestChoiceDuringRendering() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow, preview = window.preview
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let resolver = try await MediaPathResolver.open(root: root, trackedNames: [])
        let second = ResolverHold(), third = ResolverHold()
        var rendering: Int64?
        preview.resolver = { resolver }
        preview.render = { id in
            rendering = id
            if id == 2 { await second.wait() }
            if id == 3 { await third.wait() }
            return CardPayload(cardID: id, question: "Front \(id)", answer: "Back \(id)",
                               audioPolicy: .init(autoplay: false, interrupt: true, replayQuestion: false))
        }
        defer {
            second.release(); third.release(); window.close()
            Task { await resolver.close(); try? FileManager.default.removeItem(at: root) }
        }
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        try await pollUntil { preview.pair != nil }
        let pair = try #require(preview.pair)
        let native = CardWindowTestWindow(contentRect: CGRect(x: -30_000, y: -30_000, width: 480, height: 320),
                                          styleMask: [.borderless], backing: .buffered, defer: false)
        native.isReleasedWhenClosed = false
        pair.container.frame = CGRect(x: 0, y: 0, width: 480, height: 320)
        native.contentView = pair.container
        defer { native.contentView = nil; native.close() }
        try await rendered(preview, card: 1, side: .question)
        preview.selectSide(.answer)
        try await rendered(preview, card: 1, side: .answer)
        var commits: [CardUpdate] = []
        let committed = pair.onCommitted
        pair.onCommitted = { update, receipt in commits.append(update); committed?(update, receipt) }

        window.step(by: 1)
        try await pollUntil { rendering == 2 }
        #expect(preview.side == .answer)
        second.release()
        try await rendered(preview, card: 2, side: .answer)
        #expect(commits.filter { $0.card == 2 }.map(\.side) == [.answer], "Back navigation never presents Front first")

        window.step(by: 1)
        try await pollUntil { rendering == 3 }
        preview.selectSide(.question)  // Latest choice, after the render began on Back.
        third.release()
        try await rendered(preview, card: 3, side: .question)
        #expect(commits.filter { $0.card == 3 }.map(\.side) == [.question])
        window.step(by: -1)
        try await rendered(preview, card: 2, side: .question)
        try await pollUntil { window.followsSelection && window.canPerform(.flag(3)) }

        // A failed same-card reveal keeps Back chosen over the stale Front.
        let page = try #require(preview.pair?.current)
        _ = try await page.webView.callAsyncJavaScript("window._showAnswer = () => { throw new Error('synthetic reveal failure'); };",
                                                       arguments: [:], in: nil, contentWorld: .page)
        preview.selectSide(.answer)
        try await pollUntil { preview.failed && preview.showing == 0 }
        #expect(preview.card == 2 && preview.side == .answer)
        #expect(!window.followsSelection && !window.canPerform(.flag(3)))
        window.perform(.flag(3))
        #expect(fixture.session.actions.isEmpty, "a failed presentation cannot lend its retained card identity to a command")
        let failed = preview.token
        window.open()
        #expect(preview.token == failed, "bringing the window forward does not retry")
        window.retryIfFailed()
        try await rendered(preview, card: 2, side: .answer)
        #expect(window.followsSelection && window.canPerform(.flag(3)))

        // A same-card Front commit can time out while the picker keeps Front.
        let notify = pair.onCommitted
        pair.onCommitted = nil
        preview.selectSide(.question)
        try await pollUntil { preview.failed && preview.showing == 0 }
        #expect(preview.card == 2 && preview.side == .question && !window.followsSelection)
        #expect(!window.canPerform(.suspend))
        pair.onCommitted = notify
        window.retryIfFailed()
        try await rendered(preview, card: 2, side: .question)
        #expect(window.followsSelection && window.canPerform(.suspend))
    }

    private func rendered(_ preview: BrowseCardPreview, card: Int64, side: CardRenderSide) async throws {
        for _ in 0..<1000 {
            if preview.showing == 0, preview.card == card, preview.side == side,
               let page = preview.pair?.current, page.update?.side == side, page.presented, !preview.failed {
                let text = try await page.webView.callAsyncJavaScript("return document.getElementById('qa')?.textContent.trim();",
                                                                    arguments: [:], in: nil, contentWorld: .page) as? String
                if text == "\(side == .question ? "Front" : "Back") \(card)" { return }
            }
            try await Task.sleep(for: .milliseconds(10))
        }
        try #require(Bool(false), "the chosen side's actual content rendered within the bounded wait")
    }
    #endif

    @Test func opensOnTheInspectorsCardAndFollowsTheSelectedRow() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        // No resolver means a failed render, and a failed card is not followed:
        // hold the render so following depends only on the selection.
        let hold = ResolverHold()
        defer { window.close(); hold.release() }
        window.preview.resolver = { await hold.wait(); return nil }
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        fixture.select([1])
        // The inspector names the card before its fields are open; the window
        // follows the selection only once the inspector admits note actions.
        try await pollUntil { fixture.inspector.note?.card?.id == 2 && fixture.inspector.noteActionTarget() != nil }
        #expect(!window.isOpen && window.shown == nil, "nothing is shown before the window opens")
        window.open()
        #expect(window.isOpen && window.raiseRequests == 1)
        #expect(window.shown?.card == 2 && window.shown?.note == 20 && window.shown?.titleHTML == "front 20")
        #expect(window.preview.hasRequestedCard && window.followsSelection)
        #expect(window.position?.index == 1 && window.position?.count == 5)

        fixture.select([3])
        try await pollUntil { window.shown?.card == 4 && fixture.inspector.noteActionTarget() != nil }
        #expect(window.shown?.note == 40 && window.followsSelection)

        // Several rows: the last card stays, and the commands no longer act from the window.
        fixture.select([2, 3])
        try await pollUntil { fixture.inspector.content == .several }
        #expect(window.shown?.card == 4 && !window.followsSelection && !window.canStep(by: 1))

        // Opening again only brings it forward.
        window.open()
        #expect(window.raiseRequests == 2 && window.shown?.card == 4)
    }

    @Test func previousAndNextMoveBrowsesSelectionAndStopAtTheEnds() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow, results = fixture.model.results
        window.displayedCard = { window.shown?.card }
        fixture.select([0])
        try await pollUntil { fixture.inspector.note?.card?.id == 1 }
        window.open()
        #expect(!window.canStep(by: -1) && window.canStep(by: 1))
        window.step(by: -1)
        #expect(results.selection == [0], "no step before the first result")
        window.step(by: 1)
        #expect(results.selection == [1] && results.scrollTarget?.index == 1, "the new row is brought into view")
        try await pollUntil { window.shown?.card == 2 }
        fixture.select([4])
        try await pollUntil { window.shown?.card == 5 }
        #expect(window.canStep(by: -1) && !window.canStep(by: 1))
        window.step(by: 1)
        #expect(results.selection == [4])
    }

    @Test func nextRendersTheNewRowsCardBeforeTheInspectorOpensItsNoteAndOnlyOnce() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        let hold = ResolverHold()
        defer { hold.release() }
        // Every render stays on its way (no WebKit here): each request is one token.
        window.preview.resolver = { await hold.wait(); return nil }
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        let opened = window.preview.token

        fixture.backend.holdReads = true
        window.step(by: 1)
        try await pollUntil { window.preview.requested == 2 }
        try await pollUntil { fixture.backend.heldReads > 0 }
        #expect(fixture.inspector.note?.card?.id == 1 && window.shown?.card == 1,
                "the card renders while the inspector still reads the new row's note")
        #expect(window.position?.index == 1, "the subtitle's place names the new row at once")
        #expect(window.preview.token == opened + 1)

        fixture.backend.holdReads = false
        fixture.backend.releaseReads()
        try await pollUntil { window.shown?.card == 2 && fixture.inspector.noteActionTarget() != nil }
        #expect(window.preview.token == opened + 1, "the inspector naming the card it already renders starts no second render")

        // A save of the shown note renders it again.
        let runtime = try #require(fixture.runtime)
        try await runtime.type(0, "edited")
        runtime.blur()
        try await pollUntil { fixture.backend.saves.count == 1 }
        try await pollUntil { window.preview.token == opened + 2 }
        #expect(window.preview.requested == 2)
    }

    @Test func aRowLeftWhileItsFieldsOpenNeverTakesThePageBack() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        let hold = ResolverHold()
        defer { hold.release() }
        window.preview.resolver = { await hold.wait(); return nil }
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        let gate = HeldFieldStart()
        window.preview.selectSide(.answer)
        fixture.page.beforeOpen = { runtime in try await gate.wait(runtime) }
        try await fixture.withHeldStarts([gate]) {
            window.step(by: 1)
            try await pollUntil { gate.runtime != nil }
            #expect(window.preview.requested == 2 && window.shown?.card == 2 && window.preview.side == .answer)
            fixture.page.beforeOpen = nil
            window.step(by: 1)
            try await pollUntil { window.preview.requested == 3 }
            window.preview.selectSide(.question)
            let before = window.preview.token
            gate.release()
            try await pollUntil { window.shown?.card == 3 && fixture.inspector.noteActionTarget() != nil }
            #expect(window.preview.requested == 3 && window.preview.token == before,
                    "row 2's late page and its save ask for nothing")
            #expect(window.preview.side == .question, "a late page/save never overrides the latest side")
        }
    }

    @Test func aSaveOfTheShownNoteAfterTheSelectionLeftItStillRendersIt() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        let hold = ResolverHold()
        defer { hold.release() }
        window.preview.resolver = { await hold.wait(); return nil }
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        let opened = window.preview.token
        let runtime = try #require(fixture.runtime)
        try await runtime.type(0, "edited")
        fixture.select([1, 2])  // Several rows: the window keeps card 1; the inspector saves note 10 as it leaves it.
        try await pollUntil { fixture.backend.saves.count == 1 && fixture.inspector.content == .several }
        try await pollUntil { window.preview.token == opened + 1 }
        #expect(window.shown?.card == 1 && window.preview.requested == 1)
    }

    @Test func aFailedRenderRetriesTheRequestedCardOnlyOnRequest() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        defer { window.close(); fixture.backend.holdReads = false; fixture.backend.releaseReads() }
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()  // The test's resolver gives no media folder.
        try await pollUntil { window.preview.failed && window.preview.showing == 0 }
        let failed = window.preview.token
        window.retryIfFailed()
        #expect(window.preview.token == failed + 1, "Try Again explicitly retries")
        try await pollUntil { window.preview.failed && window.preview.showing == 0 }

        fixture.backend.holdReads = true
        window.step(by: 1)
        try await pollUntil { window.preview.requested == 2 && window.preview.failed && window.preview.showing == 0 }
        #expect(window.shown?.card == 1, "the failed request is ahead of the inspector's title")
        let ahead = window.preview.token
        window.retryIfFailed()
        #expect(window.preview.requested == 2 && window.preview.token == ahead + 1,
                "Try Again retries the requested card, not the older title's card")
        try await pollUntil { window.preview.failed && window.preview.showing == 0 }
        let retried = window.preview.token
        fixture.backend.holdReads = false
        fixture.backend.releaseReads()
        try await pollUntil { window.shown?.card == 2 && fixture.inspector.noteActionTarget() != nil }
        #expect(window.preview.token == retried, "the inspector naming a failed request does not retry it automatically")

        window.rowUnavailable()
        let unreadable = window.preview.token
        window.retryIfFailed()
        #expect(window.showsUnavailable && !window.preview.hasRequestedCard && window.preview.token == unreadable,
                "an unreadable or deleted row has no presentation to retry")
    }

    @Test func aRenderAheadGoesBackToTheNamedCardWhenTheSelectionStopsBeingOneRow() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        let hold = ResolverHold()
        defer { hold.release() }
        window.preview.resolver = { await hold.wait(); return nil }
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        fixture.backend.holdReads = true
        fixture.select([1])
        try await pollUntil { window.preview.requested == 2 }
        fixture.select([1, 2])
        try await pollUntil { window.preview.requested == 1 }
        #expect(window.shown?.card == 1, "the page shows the card the title names")
        fixture.backend.holdReads = false
        fixture.backend.releaseReads()
        try await pollUntil { fixture.inspector.content == .several }
        #expect(window.shown?.card == 1 && window.preview.requested == 1)
    }

    @Test func aCardRenderedAheadRendersAgainWhenItChangesElsewhere() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        let hold = ResolverHold()
        defer { hold.release() }
        window.preview.resolver = { await hold.wait(); return nil }
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        fixture.backend.holdReads = true
        fixture.select([1])
        try await pollUntil { window.preview.requested == 2 }
        let ahead = window.preview.token
        window.changesCommitted(Self.cardChanged(5, note: 50))
        #expect(window.preview.token == ahead, "another card's change leaves it")
        window.changesCommitted(Self.cardChanged(2, note: 20))
        #expect(window.preview.token == ahead + 1 && window.preview.requested == 2)
        fixture.backend.holdReads = false
        fixture.backend.releaseReads()
        try await pollUntil { window.shown?.card == 2 }
    }

    private static func cardChanged(_ card: Int64, note: Int64) -> ChangeSet {
        ChangeSet(wholeCollection: false, source: .userUndoable,
                  cards: [ChangeSet.Card(id: card, noteID: note, change: .updated, memoryStateOnly: false)], notes: [], notetypes: [],
                  decks: [], deckConfigs: [], configKeys: [], tags: [], revlogAdded: [], revlogRemoved: [], mediaAdded: [],
                  mediaRemoved: [], skippedIncomingCards: [], skippedIncomingNotes: [], skippedIncomingDecks: [], collectionRow: false)
    }

    @Test func notesModeRendersOnceTheInspectorNamesTheCard() async throws {
        let fixture = try await Fixture(mode: .notes)
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        fixture.select([0])
        // The window opens on the inspector's card only once its fields are open.
        try await pollUntil { fixture.inspector.note?.card != nil && fixture.inspector.noteActionTarget() != nil }
        window.open()
        let first = try #require(window.preview.requested)
        fixture.backend.holdReads = true
        window.step(by: 1)
        try await pollUntil { fixture.backend.heldReads > 0 }
        #expect(window.preview.requested == first, "a note row names no card before the inspector reads it")
        fixture.backend.holdReads = false
        fixture.backend.releaseReads()
        try await pollUntil { window.preview.requested != first && window.shown?.card == window.preview.requested }
    }

    @Test func aRowThatCannotBeShownSaysSoAndTheNextRowRecovers() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        fixture.select([0])
        try await pollUntil { fixture.inspector.note?.card?.id == 1 }
        window.open()
        fixture.backend.notes[20] = nil
        fixture.select([1])
        try await pollUntil { window.unavailable }
        #expect(!window.followsSelection)
        fixture.select([2])
        try await pollUntil { window.shown?.card == 3 && !window.unavailable }
    }

    @Test func closingLetsTheCardGoAndSpaceTogglesTheWindow() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        fixture.select([0])
        try await pollUntil { fixture.inspector.note?.card?.id == 1 && fixture.inspector.noteActionTarget() != nil }
        window.toggle()
        #expect(window.isOpen && window.shown?.card == 1)
        window.toggle()
        #expect(!window.isOpen && window.shown == nil && !window.preview.hasRequestedCard)
        // A closed window follows nothing.
        fixture.select([1])
        try await pollUntil { fixture.inspector.note?.card?.id == 2 && fixture.inspector.noteActionTarget() != nil }
        #expect(window.shown == nil)
        window.open()
        #expect(window.shown?.card == 2)
        fixture.model.collectionReplaced()
        #expect(!window.isOpen)
    }

    @Test func aSiblingShownInCardsModeRefusesCardWrites() async throws {
        let fixture = try await Fixture(notesOf: [1: 10, 2: 10])
        fixture.backend.cards[10] = [NoteCard(id: 1, ord: 0, deckId: 1, originalDeckId: 0),
                                     NoteCard(id: 2, ord: 1, deckId: 1, originalDeckId: 0)]
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        #expect(window.shown?.card == 1 && window.canPerform(.flag(3)))
        fixture.inspector.showCard(1)
        try await pollUntil { window.shown?.card == 2 }
        for command in [BrowseCommand.suspend, .unsuspend, .flag(3), .bury, .unbury] { #expect(!window.canPerform(command)) }
        window.perform(.bury)
        window.perform(.flag(3))
        #expect(fixture.session.actions.isEmpty, "the selected row's card is not the one shown")
    }

    @Test func itOpensOnlyForOneRowAndNotDuringAReview() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        fixture.select([1, 2])
        window.open()
        #expect(!window.isOpen, "several rows: nothing to show")
        fixture.select([1])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        #expect(window.isOpen && window.followsSelection)
        window.actionsAvailable = { false }
        #expect(!window.followsSelection && !window.canPerform(.suspend))
    }

    @Test func cardCommandsWaitUntilTheNamedCardIsOnScreen() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        let onScreen = OnScreen()
        window.displayedCard = { onScreen.card }
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        #expect(window.shown?.card == 1 && !window.followsSelection && !window.canPerform(.suspend),
                "the title names card 1 before its page is on screen")
        onScreen.card = 1
        #expect(window.followsSelection && window.canPerform(.suspend))
        fixture.select([1])
        try await pollUntil { window.shown?.card == 2 }
        #expect(!window.canPerform(.suspend), "card 1's page still shows under card 2's title")
    }

    @Test func zoomStaysWithinItsRange() async throws {
        let fixture = try await Fixture()
        let window = fixture.model.cardWindow
        window.displayedCard = { window.shown?.card }  // No WebKit here: the shown card counts as on screen.
        window.zoomIn()
        #expect(window.zoom.percent == 110)
        for _ in 0..<40 { window.zoomIn() }
        #expect(window.zoom.percent == 300 && !window.canZoomIn)
        window.actualSize()
        #expect(window.zoom.percent == 100)
        for _ in 0..<40 { window.zoomOut() }
        #expect(window.zoom.percent == 50 && !window.canZoomOut)
        fixture.select([0])
        try await pollUntil { fixture.inspector.noteActionTarget() != nil }
        window.open()
        window.zoomIn()
        window.close()
        #expect(window.zoom.percent == 100, "the size is kept only while the window is open")
    }
}

/// Keeps the preview's renders on their way until the test ends.
@MainActor private final class ResolverHold {
    private var released = false
    func wait() async { while !released { try? await Task.sleep(for: .milliseconds(5)) } }
    func release() { released = true }
}

/// The card the test says is on screen (no WebKit in these tests).
@MainActor private final class OnScreen {
    var card: Int64?
}

#if os(macOS)
/// Never ordered on screen; lets offscreen WebKit finish its frame callbacks.
@MainActor private final class CardWindowTestWindow: NSWindow {
    override var isVisible: Bool { true }
    override var occlusionState: NSWindow.OcclusionState { .visible }
}
#endif
