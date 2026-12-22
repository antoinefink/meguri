import CardRendering
import CoreBridge
import Foundation
import QuartzCore

public protocol ReviewCardSurface: AnyObject {
    var pair: CardPagePair? { get }
    var onAction: ((CardBridgeAction) -> Void)? { get set }
    var onRecovery: (() -> Void)? { get set }
    var editing: Bool { get }
    func load() async throws
    func beginPresentationAudio()
    /// Terminal/error teardown; the next eligible card presentation reopens audio.
    func invalidatePresentationAudio()
    /// True only when present can use this exact render key without another Core read.
    func hasRender(for item: ReviewHeadItem) -> Bool
    func render(sessionID: UInt64, items: [ReviewHeadItem]) async throws
    func present(item: ReviewHeadItem, inputTime: TimeInterval) async throws
    func preload(item: ReviewHeadItem) async throws
    func reveal(inputTime: TimeInterval) async throws
    func admitNativeInput(_ input: NativeReviewInput, coordinator: UUID, session: UInt64, generation: UInt64,
                          deck: Int64, item: ReviewHeadItem, rating: ReviewRating, instant: Int64,
                          eligible: Bool) throws -> NativeReviewInput.AnswerUse
    func suspend() async
    func resume() async
    func close()
    /// Called just before a card is swapped in: Study's review appears with
    /// its first card (N16.8).
    var onWillPresent: (() -> Void)? { get set }
    /// Whether these pages can still serve a session (warm pages, R1813).
    var reusable: Bool { get }
    /// Prepares, before any session, the card a session of this deck would
    /// show first (`sched/review-session` C3), in the idle page: nothing is
    /// presented, no audio plays. `present` uses it only for the same card.
    func prepareFirst(item: ReviewHeadItem, payload: CardPayload) async throws
    /// Drops what `prepareFirst` left.
    func discardFirst()
}

extension ReviewCardSurface {
    public func hasRender(for item: ReviewHeadItem) -> Bool { false }
    public func beginPresentationAudio() {}
    public func invalidatePresentationAudio() { pair?.invalidateReviewPresentation() }
    public var onWillPresent: (() -> Void)? { get { nil } set {} }
    public var reusable: Bool { true }
    public func prepareFirst(item: ReviewHeadItem, payload: CardPayload) async throws {}
    public func discardFirst() {}

    public func admitNativeInput(_ input: NativeReviewInput, coordinator: UUID, session: UInt64, generation: UInt64,
                                 deck: Int64, item: ReviewHeadItem, rating: ReviewRating, instant: Int64,
                                 eligible: Bool) throws -> NativeReviewInput.AnswerUse {
        guard let pair else { throw NativeReviewInput.Refusal(reason: "missing native renderer") }
        try input.validateMediaCurrent(pair: pair, coordinator: coordinator, session: session, generation: generation)
        return try input.admitFacts(coordinator: coordinator, session: session, generation: generation,
            deck: deck, item: item, rating: rating, instant: instant, eligible: eligible)
    }
}

/// Coalesced filenames, bounded even when a review stays paused during sync.
struct ReviewMediaArrivals {
    private var names: Set<String> = []
    private var bytes = 0
    var isEmpty: Bool { names.isEmpty }

    mutating func insert(_ arrivals: [String]) -> Bool {
        for name in arrivals where !names.contains(name) {
            let size = name.utf8.count
            guard names.count < 65_536, size <= 16 * 1_024 * 1_024 - bytes else { return false }
            names.insert(name); bytes += size
        }
        return true
    }
    mutating func take() -> [String] {
        let result = names.sorted()
        names.removeAll(); bytes = 0
        return result
    }
}

/// Persistent page pair, shared by all adaptive presentations of one session.
public final class ReviewPages: ReviewCardSurface {
    public let pair: CardPagePair?
    public var onAction: ((CardBridgeAction) -> Void)?
    public var onRecovery: (() -> Void)?
    public private(set) var editing = false
    public let presenter = NativeCardBehaviorPresenter()
    var inputActive = true {
        didSet {
            #if os(macOS)
            if !inputActive { editedFocusUpdate = nil }
            #endif
            establishInitialFocus()
        }
    }
    private var initialFocus = ReviewInitialFocus()
    private var hasPresented = false
    private var prepared: (ReviewRenderKey, CardUpdate)?
    private var mediaRevision: UInt64 = 0
    private var cards: [ReviewRenderKey: CardPayload] = [:]
    private var renderRevision: UInt64 = 0
    private var closed = false
    private var priorityHead: [ReviewRenderKey] = []
    private var currentMediaRefs: [String] = []
    private(set) var visibleMediaNames: [String] = []
    // Internal render-provider seam for offscreen page tests without a core host.
    var renderHead: (UInt64, [ReviewRenderKey], CardRenderPlatform) async throws -> [CardPayload] = { session, keys, platform in
        try await Core.renderSessionHead(sessionID: session, keys: keys, platform: platform)
            .map { CardPayload($0, audioPolicy: .init()) }
    }
    private var domEditable = false
    private var composing = false
    private var committedMediaUpdate: CardUpdate?
    #if os(macOS)
    private var editedFocusUpdate: CardUpdate?
    // All OS/presenter readiness lives here so offscreen tests need no app activation.
    var editedCardWindowReady: @MainActor (CardPlatformView, NativeCardBehaviorPresenter) -> Bool? = ReviewInputOwnership.editedCardWindowReady
    #endif
    var onMediaReady: (() -> Void)?
    /// The Study click's way to the first card (R1813): this surface marks the
    /// first card ready and its presentation's commit.
    var startTrace: StudyStartTrace?
    public var onWillPresent: (() -> Void)?
    /// The card `prepareFirst` put in the idle page before the session, with
    /// the head item it was read for and the exact payload it holds.
    private var first: (item: ReviewHeadItem, payload: CardPayload, update: CardUpdate)?
    private var documentsLoaded = false
    #if os(iOS)
    private var tapZones: ReviewTapZones?
    #endif
    /// The review's side and timings for tap zones (U180); the coordinator supplies it.
    var tapState: (() -> ReviewTapState?)?
    public var reusable: Bool { !closed && pair?.documentsAlive == true }
    public convenience init(resolver: MediaPathResolver) {
        self.init(pair: CardPagePair(resolver: resolver))
    }
    init(pair: CardPagePair) {
        self.pair = pair
        pair.onCommitted = { [weak self] update, _ in
            guard let self, let pair = self.pair, pair.current.update == update else { return }
            if let trace = self.startTrace { self.startTrace = nil; trace.mark(.committed) }
            self.observeHost(pair.current, update: update, purpose: .preload)
            self.hasPresented = true
            self.committedMediaUpdate = update
            self.establishInitialFocus()
            self.onMediaReady?()
        }
        pair.behaviorPresenter = presenter
        pair.configureLinks(preferExternalBrowser: false, approvals: CardSchemeApprovals())
        pair.onAction = { [weak self] in self?.onAction?($0) }
        pair.onRecovery = { [weak self] _, _ in self?.onRecovery?() }
        pair.onInteraction = { [weak self] signal, body in
            guard let self else { return }
            if signal == "focus" { domEditable = body["editable"] as? Bool == true }
            if signal == "composition" { composing = body["active"] as? Bool == true }
            editing = domEditable || composing
        }
        #if os(iOS)
        let zones = ReviewTapZones(pair: pair)
        zones.state = { [weak self] in
            // A card's own dialog owns the screen (N4); so do open forms and pauses.
            guard let self, !self.closed, self.inputActive, self.presenter.isAvailable else { return nil }
            return self.tapState?()
        }
        zones.onAction = { [weak self] action in
            switch action {
            case .reveal: self?.onAction?(.reveal)
            case .again: self?.onAction?(.again)
            case .good: self?.onAction?(.good)
            case .dismissKeyboard, .none: break
            }
        }
        tapZones = zones
        #endif
    }
    public func load() async throws {
        guard !closed, let pair else { throw CancellationError() }
        // Warm pages (R1813) are loaded already; loading again would only
        // reinstall the host script beneath a card prepared in the idle page.
        if documentsLoaded, pair.documentsReady { return }
        documentsLoaded = false
        try await pair.load()
        try Task.checkCancellation()
        guard !closed else { throw CancellationError() }
        do { try await pair.installHostScript(CardRuntime.reviewHostScript) }
        catch is CardHostReporting.InstallationFailure {
            // Reporting is optional; the pair has already disabled admission.
        }
        try Task.checkCancellation()
        guard !closed else { throw CancellationError() }
        documentsLoaded = true
    }
    /// Issuance is synchronous and never waits for a result. Native retains
    /// only matching slot facts and owns cancellation/deadline/revision guards.
    private func observeHost(_ page: CardPage, update: CardUpdate, purpose: CardHostResourcePurpose) {
        guard !closed, page.update == update,
              let context = page.hostReports.context, context.update == update else { return }
        page.hostReports.probe(.background) { _, _ in }
        // A cancellation callback or geometry change must not give the second
        // request a newer context than the observation point captured above.
        guard page.hostReports.context == context else { return }
        page.hostReports.probe(.resources, purpose: purpose) { _, _ in }
    }
    /// Gives the first presented card its initial native focus.
    public func establishInitialFocus() {
        #if os(macOS)
        defer { establishEditedCardFocus() }
        #endif
        guard let pages = pair else { return }
        let responderIsOwned = ReviewInputOwnership.initialNativeInputOwned(in: pages.current.webView)
        let acquired = initialFocus.claim(
            presented: hasPresented, active: inputActive, nativeInputOwned: responderIsOwned)
        guard acquired else { return }
        pages.ownsKeyboardFocus = true
        ReviewInputOwnership.focusCard(pages.current.webView)
    }
    #if os(macOS)
    /// The successful edit refresh names the replacement, not the old page
    /// that AppKit retained while the editor window held the keys.
    func restoreFocusAfterEditing(cardID: Int64, side: CardRenderSide) {
        guard !closed, inputActive, let pair, pair.current.update?.card == cardID,
              pair.current.update?.side == side else { return }
        editedFocusUpdate = pair.current.update
        establishEditedCardFocus()
    }

    private func establishEditedCardFocus() {
        guard let update = editedFocusUpdate else { return }
        guard !closed, inputActive, !editing,
              let pair, pair.current.update == update else { editedFocusUpdate = nil; return }
        guard let ready = editedCardWindowReady(pair.current.webView, presenter) else { return }
        guard ready else { editedFocusUpdate = nil; return }
        // Both orders occur: the page commits before key return, or the
        // editor closes before the presentation's asynchronous commit.
        guard committedMediaUpdate == update, pair.current.presented else { return }
        editedFocusUpdate = nil
        ReviewInputOwnership.restoreEditedCardResponder(in: pair)
    }
    #endif
    private func payload(_ rendered: CardPayload, item: ReviewHeadItem) -> CardPayload {
        var result = rendered
        result.audioPolicy = CardAudioPolicy(
            autoplay: item.homePreset.autoplay, interrupt: true,
            replayQuestion: !item.homePreset.skipQuestionWhenReplayingAnswer)
        return result
    }
    public func hasRender(for item: ReviewHeadItem) -> Bool { !closed && cards[item.renderKey] != nil }
    public func render(sessionID: UInt64, items: [ReviewHeadItem]) async throws {
        guard !closed else { throw CancellationError() }
        renderRevision &+= 1
        let revision = renderRevision
        let missing = items.filter { cards[$0.renderKey] == nil }
        #if os(macOS)
        let platform: CardRenderPlatform = .mac
        #else
        let platform: CardRenderPlatform = .ios
        #endif
        if !missing.isEmpty {
            let values = try await renderHead(sessionID, missing.map(\.renderKey), platform)
            try Task.checkCancellation()
            guard !closed, revision == renderRevision else { throw CancellationError() }
            guard values.count == missing.count else { throw BridgeError.internal("Incomplete rendered head") }
            for (item, card) in zip(missing, values) { cards[item.renderKey] = card }
        }
        try Task.checkCancellation()
        guard !closed, revision == renderRevision else { throw CancellationError() }
        cards = cards.filter { key, _ in items.contains { $0.renderKey == key } }
        priorityHead = items.prefix(3).map(\.renderKey)
        if items.isEmpty { currentMediaRefs = [] }
        updateVisibleMedia()
    }
    private var presentationAudioIntent: UInt64?
    public func beginPresentationAudio() { presentationAudioIntent = pair?.audioIntent }
    public func present(item: ReviewHeadItem, inputTime: TimeInterval) async throws {
        guard let pair else { throw BridgeError.internal("Missing review pages") }
        guard let rendered = cards[item.renderKey] else { throw BridgeError.internal("Missing rendered card") }
        let card = payload(rendered, item: item)
        let audioIntent = presentationAudioIntent ?? pair.audioIntent
        presentationAudioIntent = nil
        pair.admitReviewAudio(intent: audioIntent)
        let early = first
        first = nil
        let update: CardUpdate
        // A pause, an audio interruption, a cancelled preload or a lost web
        // process empties the idle page: a preload it no longer holds is
        // prepared again.
        if let prepared, prepared.0 == item.renderKey, pair.idle.update == prepared.1, pair.idle.settled, !pair.idle.closed {
            update = prepared.1
        } else if let early, Self.serves(early, item: item, payload: card, idle: pair.idle) {
            // The card prepared before the session (R1813) is this session's
            // own first card, with this session's own render: present it.
            update = early.update
            startTrace?.cardWasPreloaded()
        } else {
            update = try await pair.prepare(card, audioIntent: audioIntent)
            observeHost(pair.idle, update: update, purpose: .warmup)
        }
        try Task.checkCancellation()
        guard !closed else { throw CancellationError() }
        startTrace?.mark(.card)
        prepared = nil; editing = false; domEditable = false; composing = false
        pair.ownsKeyboardFocus = inputActive && ReviewInputOwnership.cardFocused(in: pair.current.webView)
        onWillPresent?()
        CATransaction.begin()
        defer { CATransaction.commit() }
        pair.admitReviewAudio(update: update, intent: audioIntent)
        _ = try pair.present(update, inputTime: inputTime, audioIntent: audioIntent)
        currentMediaRefs = rendered.mediaRefs
        updateVisibleMedia()
        if !inputActive { pair.pauseAudio() }
    }
    /// A preparation made before the session serves its first card only when
    /// the head item has the same card, state token and render key
    /// (`sched/review-session` C3), the session's render gave the same payload
    /// (C6), and the idle page still holds that settled update.
    static func serves(_ early: (item: ReviewHeadItem, payload: CardPayload, update: CardUpdate),
                       item: ReviewHeadItem, payload: CardPayload, idle: CardPage) -> Bool {
        StudyWarmup.sameCard(early.item, item) && early.payload == payload
            && idle.update == early.update && idle.settled && !idle.closed
    }
    public func prepareFirst(item: ReviewHeadItem, payload rendered: CardPayload) async throws {
        guard !closed, let pair else { throw CancellationError() }
        first = nil
        let card = payload(rendered, item: item)
        let revision = mediaRevision
        let update = try await pair.prepare(card)
        try Task.checkCancellation()
        guard !closed, revision == mediaRevision, pair.idle.update == update else { throw CancellationError() }
        observeHost(pair.idle, update: update, purpose: .preload)
        first = (item, card, update)
    }
    public func discardFirst() { first = nil }
    public func preload(item: ReviewHeadItem) async throws {
        guard let pair else { return }
        guard let rendered = cards[item.renderKey] else { throw BridgeError.internal("Missing preloaded card") }
        let revision = mediaRevision
        // The idle page is reused from here: it no longer holds an earlier preload.
        prepared = nil
        let update = try await pair.prepare(payload(rendered, item: item))
        // An arrival can be delivered while the idle page is still settling.
        // Do not publish that older preparation after its invalidation.
        guard !closed, !Task.isCancelled, revision == mediaRevision else { return }
        observeHost(pair.idle, update: update, purpose: .preload)
        prepared = (item.renderKey, update)
    }
    public func reveal(inputTime: TimeInterval) async throws {
        _ = try await pair?.showAnswer(inputTime: inputTime)
        committedMediaUpdate = pair?.current.update
        if let pair, let update = pair.current.update {
            observeHost(pair.current, update: update, purpose: .preload)
        }
        if !inputActive { pair?.pauseAudio() }
    }
    /// False keeps arrivals pending until the native presentation is committed.
    func retryMedia(_ names: [String]) async throws -> Bool {
        guard inputActive, let pair, let committedMediaUpdate,
              committedMediaUpdate == pair.current.update, pair.current.presented,
              !pair.current.closed else { return false }
        // Only the visible side is retried in place. Every idle preparation
        // predates this arrival, including resources absent from the visible side.
        // The next present re-prepares idle; the current DOM stays untouched.
        mediaRevision &+= 1
        prepared = nil; first = nil
        try await pair.mediaArrived(names)
        return true
    }
    public func suspend() async { pair?.ownsKeyboardFocus = false; await pair?.suspend() }
    public func resume() async {
        await pair?.resume()
        guard !Task.isCancelled, let pair, let update = pair.current.update else { return }
        observeHost(pair.current, update: update, purpose: .warmup)
    }
    private func updateVisibleMedia() {
        visibleMediaNames = Set(currentMediaRefs + priorityHead.flatMap { cards[$0]?.mediaRefs ?? [] }).sorted()
    }
    func clearVisibleMedia() {
        renderRevision &+= 1
        priorityHead = []; currentMediaRefs = []; visibleMediaNames = []
    }
    public func close() {
        #if os(macOS)
        editedFocusUpdate = nil
        #endif
        #if os(iOS)
        tapZones?.close(); tapZones = nil
        #endif
        closed = true; clearVisibleMedia()
        mediaRevision &+= 1; prepared = nil; first = nil; startTrace = nil; committedMediaUpdate = nil; pair?.close()
    }
}
