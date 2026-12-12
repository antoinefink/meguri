@testable import CardRendering
import CoreBridge
import Foundation
import Testing
import WebKit
#if os(macOS)
import AppKit
#endif
@testable import AppModel

/// Exercise the real page pair, including side changes queued during render.
@MainActor @Suite(.serialized) struct BrowseCardPreviewTests {
    #if os(macOS)
    @Test func inlineReplayKeepsFrontAndBackWhileOrdinaryClickFlips() async throws {
        try await withSettledA(holds: []) { preview in
            let pair = try #require(preview.pair)
            var actions: [CardBridgeAction] = []
            pair.onAction = { actions.append($0) }
            preview.render = { id in
                func control(_ side: String) -> String {
                    // Synthetic D4 replay markup, with no collection or real audio.
                    """
                    <a class="replay-button soundLink" href="#" onclick="pycmd('play:\(side):0'); return false;">Play</a>
                    """
                }
                return CardPayload(cardID: id, question: "Front \(id)" + control("q"), answer: "Back \(id)" + control("a"),
                    questionAudio: [.sound(name: "missing-front.wav")], answerAudio: [.sound(name: "missing-back.wav")],
                    audioPolicy: .init(autoplay: false, interrupt: true, replayQuestion: false))
            }
            preview.show(card: 7)
            try await shown(preview, card: 7, side: .question, contents: "Play")
            #expect(actions.isEmpty)
            for side in [CardRenderSide.question, .answer] {
                let page = pair.current
                let context = try await presentedContext(page)
                let update = page.update
                // Exercise the page's actual replay bridge, then deliver the
                // observer's post-handler facts through native schema admission.
                _ = try await page.webView.callAsyncJavaScript("document.querySelector('.replay-button').click();",
                    arguments: [:], in: nil, contentWorld: .page)
                try await until { actions.last == .play(side, 0) }
                sendPreviewClick(page, context: context, serial: 1, fields: ["exempt": true, "defaultPrevented": true])
                #expect(preview.side == side && page.update == update && page.presented)
                sendPreviewClick(page, context: context, serial: 2)
                let other: CardRenderSide = side == .question ? .answer : .question
                try await shown(preview, card: 7, side: other, contents: "Play")
            }
            #expect(actions == [.play(.question, 0), .play(.answer, 0)])
        }
    }

    @Test func previewClicksRejectCardOwnedInputAndStalePresentations() async throws {
        let pending = PreviewRenderHold()
        try await withSettledA(holds: [pending]) { preview in
            let pair = try #require(preview.pair)
            let page = pair.current
            let context = try await presentedContext(page)
            var serial: UInt64 = 0
            for fields: [String: Any] in [
                ["exempt": true], ["selection": true], ["defaultPrevented": true],
                ["editable": true], ["editable": true, "typeans": true], ["composing": true],
                ["button": 1], ["button": 2], ["pointer": "touch"], ["pointer": "pen"], ["pointer": "unknown"]
            ] {
                serial += 1
                sendPreviewClick(page, context: context, serial: serial, fields: fields)
                #expect(preview.side == .question)
            }
            // Cached focus can outlive the presentation during WebKit recovery.
            pair.onInteraction?("focus", ["editable": true])
            // While another render is held, even an otherwise valid click on
            // the old current page cannot change the pending card's side.
            preview.render = { id in try await pending.wait(); return Self.payload(id) }
            preview.show(card: 8)
            try await until { pending.entered }
            serial += 1
            sendPreviewClick(page, context: context, serial: serial)
            #expect(preview.side == .question)
            pending.release()
            try await shown(preview, card: 8, side: .question)
            serial += 1
            sendPreviewClick(page, context: context, serial: serial)
            #expect(preview.side == .question, "old page and update cannot flip the new card")
            let current = pair.current
            let front = try await presentedContext(current)
            #expect(preview.editing)
            sendPreviewClick(current, context: front, serial: 1)
            try await shown(preview, card: 8, side: .answer)
            sendPreviewClick(current, context: front, serial: 2)
            #expect(preview.side == .answer, "the preceding side cannot flip the presented answer")
            let back = try await presentedContext(current)
            sendPreviewClick(current, context: back, serial: 1)
            try await shown(preview, card: 8, side: .question)
            let clearedPage = pair.current
            let clearedContext = try await presentedContext(clearedPage)
            preview.clear()
            sendPreviewClick(clearedPage, context: clearedContext, serial: 1)
            #expect(preview.card == nil && preview.side == .question && !preview.hasRequestedCard)
        }
    }

    private func presentedContext(_ page: CardPage) async throws -> CardHostContext {
        try await until {
            guard let update = page.update, let context = page.hostReports.context else { return false }
            return context.update == update && context.visibility == .presented
        }
        return try #require(page.hostReports.context)
    }

    /// Deterministic reports use the same decoder, revision and serial gate
    /// as WebKit. Trusted physical hit testing stays in the Mac UI suite.
    private func sendPreviewClick(_ page: CardPage, context: CardHostContext, serial: UInt64,
                                  fields: [String: Any] = [:]) {
        var input: [String: Any] = ["kind": "click", "timeMs": 12.5, "defaultPrevented": false,
            "exempt": false, "selection": false, "editable": false, "typeans": false, "composing": false,
            "geometry": ["width": 480, "height": 320, "offsetX": 0, "offsetY": 0, "scale": 1, "layoutRevision": 1],
            "x": 20, "y": 30, "button": 0, "pointer": "mouse"]
        input.merge(fields) { _, value in value }
        page.hostReports.receive(["signal": "hostInput", "version": 1, "card": context.update.card,
            "generation": context.update.generation, "side": context.update.side == .question ? "question" : "answer",
            "viewRevision": context.viewRevision, "serial": serial, "payload": input])
    }
    #endif

    @Test func swappedSiblingWithoutAcknowledgementCannotLendTheReturningCardItsWitness() async throws {
        let returningA = PreviewRenderHold()
        try await withSettledA(holds: [returningA]) { preview in
            let pair = try #require(preview.pair)
            let committed = pair.onCommitted
            var bNotificationWithheld = false
            pair.onCommitted = { update, receipt in
                if update.card == 8 {
                    bNotificationWithheld = true
                    return // Withhold only B's matching notification, after its real native swap.
                }
                committed?(update, receipt)
            }
            preview.show(card: 8)
            try await until { bNotificationWithheld }
            #expect(pair.current.update?.card == 8 && pair.current.presented)
            #expect(preview.card == nil, "the successful native identity change clears A's witness immediately")
            preview.render = { id in
                if id == 7 { try await returningA.wait() }
                return Self.payload(id)
            }
            preview.show(card: 7) // Cancels B's pending acknowledgement.
            try await until { returningA.entered }
            #expect(pair.current.update?.card == 8)
            #expect(preview.card == nil && !preview.hasCommittedAndRequested(card: 7),
                    "the touch cover must remain opaque while native B is still current")
            returningA.release()
            try await shown(preview, card: 7, side: .question)
            #expect(preview.hasCommittedAndRequested(card: 7))
        }
    }

    @Test func returningToCommittedCardBeforeSiblingSwapsSupersedesItsPendingRequest() async throws {
        let pendingB = PreviewRenderHold()
        try await withSettledA(holds: [pendingB]) { preview in
            let pair = try #require(preview.pair)
            let committed = pair.onCommitted
            var commits: [Int64] = []
            pair.onCommitted = { update, receipt in
                commits.append(update.card)
                committed?(update, receipt)
            }
            preview.render = { id in
                if id == 8 { try await pendingB.wait() }
                return Self.payload(id)
            }
            preview.show(card: 8)
            try await until { pendingB.entered }
            #expect(preview.card == 7 && pair.current.update?.card == 7)
            // Same predicate as the inspector's same-note row skip: the old
            // committed A alone cannot skip superseding the request for B.
            #expect(!preview.hasCommittedAndRequested(card: 7))
            if !preview.hasCommittedAndRequested(card: 7) { preview.show(card: 7) }
            pendingB.release()
            try await shown(preview, card: 7, side: .question)
            #expect(commits == [7] && preview.hasCommittedAndRequested(card: 7))
        }
    }

    @Test func playKeepsTheLastCardsStateUntilTheNextCardIsOnScreen() async throws {
        let pendingB = PreviewRenderHold()
        try await withSettledA(holds: [pendingB]) { preview in
            preview.render = { id in
                if id == 8 { try await pendingB.wait() }
                guard id == 7 else { return Self.payload(id) }
                return CardPayload(cardID: id, question: "Front \(id)", answer: "Back \(id)", questionAudio: [.sound(name: "a.mp3")],
                                   audioPolicy: .init(autoplay: false, interrupt: true, replayQuestion: false))
            }
            preview.show(card: 7)  // A save: A again, now with a sound.
            try await until { preview.hasAudio && preview.showing == 0 }
            preview.show(card: 8)
            try await until { pendingB.entered }
            #expect(preview.hasAudio, "hasAudio holds until card 8 commits")
            pendingB.release()
            try await shown(preview, card: 8, side: .question)
            #expect(!preview.hasAudio, "B has no sound")
        }
    }

    private static func payload(_ id: Int64) -> CardPayload {
        CardPayload(cardID: id, question: "Front \(id)", answer: "Back \(id)",
                    audioPolicy: .init(autoplay: false, interrupt: true, replayQuestion: false))
    }

    /// Real pair, empty synthetic media root, bounded holds, and joined teardown
    /// even when the body fails. No app resources or collection are involved.
    private func withSettledA(holds: [PreviewRenderHold],
                              body: @MainActor (BrowseCardPreview) async throws -> Void) async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let resolver = try await MediaPathResolver.open(root: root, trackedNames: [])
        let preview = BrowseCardPreview()
        preview.resolver = { resolver }
        preview.render = { Self.payload($0) }
        defer { holds.forEach { $0.release() }; preview.close() }
        var failure: (any Error)?
        #if os(macOS)
        var window: PreviewTestWindow?
        defer { window?.contentView = nil; window?.close() }
        #endif
        do {
            preview.show(card: 7)
            try await until { preview.pair != nil }
            #if os(macOS)
            let pair = try #require(preview.pair)
            let made = PreviewTestWindow(contentRect: CGRect(x: -30_000, y: -30_000, width: 480, height: 320),
                                         styleMask: [.borderless], backing: .buffered, defer: false)
            made.isReleasedWhenClosed = false
            pair.container.frame = CGRect(x: 0, y: 0, width: 480, height: 320)
            made.contentView = pair.container
            window = made
            #endif
            try await shown(preview, card: 7, side: .question)
            try await body(preview)
        } catch { failure = error }
        holds.forEach { $0.release() }
        preview.close()
        do { try await until { preview.showing == 0 } } catch { if failure == nil { failure = error } }
        await resolver.close()
        try FileManager.default.removeItem(at: root)
        if let failure { throw failure }
    }

    @Test func directSelectionFlipSaveAndNavigationKeepTheRenderedSideInSync() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let resolver = try await MediaPathResolver.open(root: root, trackedNames: [])
        let preview = BrowseCardPreview()
        defer { preview.close(); Task { await resolver.close(); try? FileManager.default.removeItem(at: root) } }
        preview.resolver = { resolver }
        let state = PreviewRenderState()
        preview.render = { [weak preview] id in
            state.renders += 1
            if state.renderFails { throw CardPage.Failure.updateFailed }
            if state.renders == 1 {
                let committed = preview?.pair?.onCommitted
                preview?.pair?.onCommitted = nil
                state.restoreCommit = { [weak preview] in preview?.pair?.onCommitted = committed }
            }
            return CardPayload(cardID: id, question: "Front \(id)\(state.fieldContents)", answer: "Back \(id)\(state.fieldContents)",
                               audioPolicy: .init(autoplay: false, interrupt: true, replayQuestion: false))
        }
        #expect(!preview.hasRequestedCard)
        preview.show(card: 7)
        #expect(preview.hasRequestedCard)
        // Set Back before the first question finishes preparing.
        preview.selectSide(.answer)
        #if os(macOS)
        try await until { preview.pair != nil }
        let pair = try #require(preview.pair)
        let window = PreviewTestWindow(contentRect: CGRect(x: -30_000, y: -30_000, width: 480, height: 320),
                                       styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        pair.container.frame = CGRect(x: 0, y: 0, width: 480, height: 320)
        window.contentView = pair.container
        defer { window.contentView = nil; window.close() }
        #endif
        // The first presentation can lose its callback before any card/payload
        // commits. It must stop, then recover on the picker's explicit selection.
        try await until { preview.failed && preview.showing == 0 }
        #expect(preview.card == nil && preview.side == .question && preview.hasRequestedCard)
        #expect(state.renders == 1)
        let restore = try #require(state.restoreCommit)
        restore()
        preview.selectSide(.answer)
        try await shown(preview, card: 7, side: .answer)
        #expect(state.renders == 2)
        preview.selectSide(.answer) // direct selection is idempotent
        preview.flip()
        try await shown(preview, card: 7, side: .question)
        preview.selectSide(.answer)
        try await shown(preview, card: 7, side: .answer)
        preview.show(card: 7) // a field save rerenders this card
        try await shown(preview, card: 7, side: .answer)
        preview.selectSide(.question)
        preview.selectSide(.answer)
        preview.selectSide(.question)
        try await shown(preview, card: 7, side: .question)

        // A failed render after saving must not rebuild the old fields when
        // the user explicitly selects a side, even for the same card and side.
        state.fieldContents = " saved"
        state.renderFails = true
        let beforeSave = state.renders
        preview.show(card: 7)
        try await until { preview.failed && preview.showing == 0 }
        state.renderFails = false
        preview.selectSide(.question)
        preview.selectSide(.answer)
        try await shown(preview, card: 7, side: .answer, contents: state.fieldContents)
        #expect(state.renders == beforeSave + 2)
        preview.selectSide(.question)
        try await shown(preview, card: 7, side: .question, contents: state.fieldContents)

        state.fieldContents = ""
        preview.show(card: 8) // another card starts on Front
        try await shown(preview, card: 8, side: .question)

        // An actual reveal error restores Front; selecting Back again retries
        // from a fresh question page rather than the failed answer identity.
        let page = try #require(preview.pair?.current)
        _ = try await page.webView.callAsyncJavaScript("window._showAnswer = () => { throw new Error('synthetic reveal failure'); };",
                                                       arguments: [:], in: nil, contentWorld: .page)
        preview.selectSide(.answer)
        try await until { preview.failed }
        #expect(preview.side == .question)
        preview.selectSide(.answer)
        try await shown(preview, card: 8, side: .answer)

        // A save whose native completion is lost must also discard old fields.
        let committed = preview.pair?.onCommitted
        preview.pair?.onCommitted = nil
        state.fieldContents = " saved again"
        let beforeLostCommit = state.renders
        preview.show(card: 8)
        try await until { preview.failed && preview.showing == 0 }
        #expect(preview.side == .question)
        preview.pair?.onCommitted = committed
        preview.selectSide(.question)
        try await shown(preview, card: 8, side: .question, contents: state.fieldContents)
        #expect(state.renders == beforeLostCommit + 2)
        preview.selectSide(.answer)
        try await shown(preview, card: 8, side: .answer, contents: state.fieldContents)

        // Supersede a question at the exact callback/await boundary. Its old
        // task must not publish card 9 after clear has invalidated the request.
        preview.pair?.onCommitted = { update, receipt in
            committed?(update, receipt)
            preview.clear()
        }
        preview.show(card: 9)
        try await until { preview.showing == 0 }
        #expect(preview.card == nil && !preview.hasAudio)
        preview.clear()
        #expect(preview.card == nil && preview.side == .question && !preview.hasAudio)
        #expect(!preview.hasRequestedCard)
    }

    private func shown(_ preview: BrowseCardPreview, card: Int64, side: CardRenderSide, contents: String = "") async throws {
        try await until {
            guard preview.showing == 0, preview.card == card, preview.side == side,
                  let page = preview.pair?.current, page.update?.side == side, page.presented, !preview.failed else { return false }
            let rendered = try await page.webView.callAsyncJavaScript("return document.getElementById('qa')?.textContent.trim();",
                                                                    arguments: [:], in: nil, contentWorld: .page) as? String
            return rendered == "\(side == .question ? "Front" : "Back") \(card)\(contents)"
        }
        #expect(!preview.failed && preview.showing == 0 && preview.card == card && preview.side == side)
        #expect(preview.pair?.current.update?.card == card && preview.pair?.current.update?.side == side)
    }

    private func until(_ condition: () async throws -> Bool) async throws {
        for _ in 0..<1000 {
            if try await condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        try #require(try await condition(), "preview completed within its bounded wait")
    }
}

@MainActor private final class PreviewRenderHold {
    private(set) var entered = false
    private var released = false

    func wait() async throws {
        entered = true
        let clock = ContinuousClock(), deadline = clock.now + .seconds(5)
        while !released {
            guard clock.now < deadline else { throw CardPage.Failure.updateFailed }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    func release() { released = true }
}

@MainActor private final class PreviewRenderState {
    var renders = 0
    var fieldContents = ""
    var renderFails = false
    var restoreCommit: (() -> Void)?
}

#if os(macOS)
/// The CardRendering test harness uses this same never-ordered window pattern
/// to let real offscreen WebKit pages run their frame callbacks.
@MainActor private final class PreviewTestWindow: NSWindow {
    override var isVisible: Bool { true }
    override var occlusionState: NSWindow.OcclusionState { .visible }
}
#endif
