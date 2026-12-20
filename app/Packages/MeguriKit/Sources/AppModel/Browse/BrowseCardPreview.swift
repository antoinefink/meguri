import CardRendering
import CoreBridge
import Foundation
import Observation

/// The inspector's card preview (`browser/workspace` V12, `browser/preview`
/// P8): the shown card as review renders it, in the review's own page
/// pair, so the note type's styling shows as the user wrote it. Audio does
/// not play by itself; a click flips question and answer. It renders
/// after the fields show (V17) and again after each save.
@Observable @MainActor
public final class BrowseCardPreview {
    public private(set) var pair: CardPagePair?
    /// The side shown.
    public private(set) var side: CardRenderSide = .question
    /// The card shown, once its question is on screen.
    public private(set) var card: Int64?
    /// A selected card can be retried even before its first presentation commits.
    public var hasRequestedCard: Bool { requestedCard != nil }
    /// The card last asked for, shown or still rendering.
    var requested: Int64? { requestedCard }

    /// `id` is neither on screen nor on its way there. A failed request
    /// waits for an explicit retry rather than the inspector naming it again.
    func needsShow(card id: Int64) -> Bool {
        requestedCard != id || (!failed && card != id && showing == 0)
    }
    /// The last render failed (a template error, a missing card).
    public private(set) var failed = false
    /// The card shown has sounds: the preview's header offers to play them.
    /// It keeps the last card's answer until the next card's question is on
    /// screen, so stepping between cards never blinks the Play button.
    public private(set) var hasAudio = false
    /// A text input inside the card has the focus, or an input method is
    /// composing there: the card's own keys are left to it (N21.12).
    @ObservationIgnored public private(set) var editing = false
    @ObservationIgnored private var domEditable = false
    @ObservationIgnored private var composing = false

    /// The collection's media, bound as review binds it.
    @ObservationIgnored var resolver: @MainActor () async -> MediaPathResolver? = { nil }
    @ObservationIgnored var render: @MainActor (Int64) async throws -> CardPayload = { id in
        #if os(macOS)
        let platform: CardRenderPlatform = .mac
        #else
        let platform: CardRenderPlatform = .ios
        #endif
        let rendered = try await Core.renderCard(id: id, mode: .preview, platform: platform)
        return CardPayload(rendered, audioPolicy: CardAudioPolicy(autoplay: false, interrupt: true, replayQuestion: false))
    }
    /// The card's own scripts may start sound only after a tap or click in
    /// the page (a Deck Preview's package, D5).
    @ObservationIgnored var requiresTapForPlay = false
    @ObservationIgnored private var appearance: CardRuntime.Appearance = .light
    /// The card text's size (the Card Preview window's Zoom In and Zoom Out).
    @ObservationIgnored private var zoom = CardZoom()
    @ObservationIgnored private var loaded = false
    @ObservationIgnored private(set) var token: UInt64 = 0
    /// Serialize page mutations: an answer reveal must finish before another
    /// side or card prepares the same pair. The latest selection wins.
    @ObservationIgnored private var presentation: Task<Void, Never>?
    @ObservationIgnored private var displayedSide: CardRenderSide = .question
    private var requestedCard: Int64?
    @ObservationIgnored private var committing: (CardUpdate, AsyncStream<CardUpdate>.Continuation)?
    /// Shows not finished yet; a flip waits until there are none.
    @ObservationIgnored private(set) var showing = 0
    /// Raised by `close`: a load of a closed collection's pair lands nothing.
    @ObservationIgnored private var generation: UInt64 = 0
    @ObservationIgnored private var payload: CardPayload?
    /// N21.12's standalone window keeps its side for its lifetime. The
    /// inspector and other previews retain their new-card Front reset.
    @ObservationIgnored private let keepsSideOnCardChange: Bool

    init(keepsSideOnCardChange: Bool = false) {
        self.keepsSideOnCardChange = keepsSideOnCardChange
    }

    /// A pending request for another card must be superseded even while the
    /// previously committed card still matches the inspector's new row.
    func hasCommittedAndRequested(card id: Int64?) -> Bool {
        guard let id else { return false }
        return card == id && requestedCard == id
    }

    /// A save keeps its side; a new card resets only outside the standalone window.
    func show(card id: Int64) {
        cancelCommit()
        // A save invalidates the old fields even when this render fails.
        // Only this show's successful commit may supply side recovery.
        payload = nil
        failed = false
        token &+= 1
        let token = token
        if requestedCard != id {
            if !keepsSideOnCardChange { side = .question }
            pair?.pauseAudio()
        }
        requestedCard = id
        showing += 1
        let previous = presentation
        presentation = Task {
            await previous?.value
            guard token == self.token else { showing -= 1; return }
            defer { showing -= 1 }
            do {
                guard let pair = try await readyPair() else {
                    // No media folder to draw with (yet): a failure, retried on the next request.
                    if token == self.token { fail(token: token) }
                    return
                }
                guard token == self.token else { return }
                let payload = try await render(id)
                guard token == self.token else { return }
                // Prepare the window's chosen side off screen, so Back
                // navigation never swaps in Front first. Recheck after each
                // await: a picker change while preparing wins too.
                var update: CardUpdate
                repeat {
                    update = try await pair.prepare(payload, side: keepsSideOnCardChange ? side : .question)
                    guard token == self.token else { return }
                } while keepsSideOnCardChange && update.side != side
                try await present(pair, update: update)
                guard token == self.token else { return }
                self.payload = payload
                hasAudio = !payload.questionAudio.isEmpty || !payload.answerAudio.isEmpty
                displayedSide = update.side
                card = id
                failed = false
                try await presentSelectedSide(token: token)
                if token == self.token { failed = false }
            } catch {
                fail(token: token)
            }
        }
    }

    /// The segmented control sets its side directly, even during a render.
    public func selectSide(_ value: CardRenderSide) {
        guard let requestedCard, side != value || failed else { return }
        side = value
        pair?.pauseAudio()
        if failed && (card != requestedCard || payload == nil) {
            // Only an explicit selection retries a card without committed data.
            // The same request keeps the chosen side through the fresh render.
            show(card: requestedCard)
            return
        }
        let token = token, previous = presentation
        presentation = Task {
            await previous?.value
            do { try await presentSelectedSide(token: token) }
            catch { fail(token: token) }
        }
    }

    /// V12: clicking the card uses the same selection as the native picker.
    public func flip() { selectSide(side == .question ? .answer : .question) }

    #if os(macOS)
    /// Decide only after the card's handlers have seen the click. The host
    /// producer exempts replay controls, links and card-owned interactions;
    /// flipping from a native recognizer would also cancel their playback.
    private func receive(page: CardPage, event: CardHostEvent) {
        guard let pair, page === pair.current, page.presented,
              !failed, showing == 0, card == requestedCard,
              case .input(let context, let input) = event,
              context.visibility == .presented, context == page.hostReports.context,
              context.update == page.update, context.update.card == card,
              context.update.side == side, displayedSide == side,
              case .click(_, _, let button, let pointer) = input.detail,
              button == 0, pointer == .mouse,
              !input.state.exempt, !input.state.selection, !input.state.defaultPrevented,
              !input.state.editable, !input.state.typeans, !input.state.composing else { return }
        flip()
    }
    #endif

    private func presentSelectedSide(token: UInt64) async throws {
        guard token == self.token, requestedCard == card, let pair, let payload else { return }
        // A failed reveal may already have changed the page's update identity.
        // Rebuild Front before retrying rather than revealing that partial page.
        if failed {
            let update = try await pair.prepare(payload)
            guard token == self.token else { return }
            try await present(pair, update: update)
            guard token == self.token else { return }
            displayedSide = .question
        }
        while token == self.token, displayedSide != side {
            let target = side
            if target == .answer {
                try await pair.showAnswer()
            } else {
                let update = try await pair.prepare(payload)
                guard token == self.token else { return }
                try await present(pair, update: update)
            }
            guard token == self.token else { return }
            displayedSide = target
        }
        if token == self.token { failed = false }
    }

    private func fail(token: UInt64) {
        guard token == self.token else { return }
        if !keepsSideOnCardChange { side = displayedSide }
        failed = true
        // The card asked for never showed: the sounds of the card before are not its own.
        if card != requestedCard { hasAudio = false }
        pair?.pauseAllMedia()
    }

    /// The side shown's sounds, from the start (they never play by themselves).
    public func replay() {
        guard let card, requestedCard == card, showing == 0, displayedSide == side, !failed else { return }
        pair?.replay()
    }

    /// The system appearance the card is drawn in.
    public func setAppearance(_ value: CardRuntime.Appearance) {
        guard value != appearance else { return }
        appearance = value
        guard let pair else { return }
        Task { try? await pair.setAppearance(value) }
    }

    /// The size the card's text is drawn at, now and in pages made later.
    func setZoom(_ value: CardZoom) {
        guard value != zoom else { return }
        zoom = value
        pair?.cardZoom = value
    }

    /// Nothing to show (no card, several rows).
    func clear() {
        cancelCommit()
        token &+= 1
        card = nil
        requestedCard = nil
        if !keepsSideOnCardChange { side = .question }
        hasAudio = false
        payload = nil
        pair?.pauseAllMedia()
    }

    func close() {
        cancelCommit()
        token &+= 1
        generation &+= 1
        loading = nil
        pair?.close()
        pair = nil
        loaded = false
        failed = false
        editing = false; domEditable = false; composing = false
        requestedCard = nil
        side = .question
        displayedSide = .question
        hasAudio = false
        card = nil
        payload = nil
    }

    /// Answer reveal requires the question's native presentation to commit.
    /// Join the pair's acknowledgement instead of racing its CA completion.
    private func present(_ pair: CardPagePair, update: CardUpdate) async throws {
        let committed = AsyncStream<CardUpdate>.makeStream(bufferingPolicy: .bufferingNewest(1))
        committing = (update, committed.continuation)
        defer {
            if committing?.0 == update { committing = nil }
            committed.continuation.finish()
        }
        let previousCard = pair.current.update?.card
        try pair.present(update)
        // Native pages have already swapped in this main-actor turn. Until
        // this identity's acknowledgement, no old witness may lift the cover.
        if previousCard != update.card { card = nil }
        // The prepared side is now native current, even if its completion is lost.
        displayedSide = update.side
        // Native completion can disappear during process recovery or occlusion.
        let timeout = Task {
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            committed.continuation.finish()
        }
        defer { timeout.cancel() }
        for await shown in committed.stream where shown == update { return }
        throw CardPage.Failure.updateFailed
    }

    private func cancelCommit() {
        let pending = committing
        committing = nil
        pending?.1.finish()
    }

    /// The pair, made and loaded once; callers meanwhile wait for the same load.
    private func readyPair() async throws -> CardPagePair? {
        if let pair, loaded { return pair }
        if let loading { return try await loading.value }
        let generation = generation
        let work = Task { [self] () throws -> CardPagePair? in
            if pair == nil {
                guard let resolver = await resolver(), generation == self.generation else { return nil }
                // A package's own media waits for a gesture too (D5): the preview configuration.
                let made = CardPagePair(configuration: requiresTapForPlay ? .preview : .shared, resolver: resolver,
                                        appearance: appearance)
                if zoom != CardZoom() { made.cardZoom = zoom }
                if requiresTapForPlay { made.playNeedsTap = true }
                made.configureLinks(preferExternalBrowser: true, approvals: CardSchemeApprovals())
                made.onInteraction = { [weak self] signal, body in
                    guard let self else { return }
                    if signal == "focus" { domEditable = body["editable"] as? Bool == true }
                    if signal == "composition" { composing = body["active"] as? Bool == true }
                    editing = domEditable || composing
                }
                made.onCommitted = { [weak self] update, _ in
                    guard let self, let pending = committing, pending.0 == update else { return }
                    committing = nil
                    pending.1.yield(update)
                    pending.1.finish()
                }
                #if os(macOS)
                made.onHostEvent = { [weak self] page, event in self?.receive(page: page, event: event) }
                #endif
                pair = made
            }
            guard let pair else { return nil }
            try await pair.load()
            #if os(macOS)
            do { try await pair.installHostScript(CardRuntime.reviewHostScript) }
            catch is CardHostReporting.InstallationFailure {
                // Observation failure leaves clicks unavailable, not rendering.
            }
            #endif
            guard generation == self.generation else { return nil }
            loaded = true
            return pair
        }
        loading = work
        defer { if generation == self.generation { loading = nil } }
        return try await work.value
    }
    @ObservationIgnored private var loading: Task<CardPagePair?, any Error>?
}
