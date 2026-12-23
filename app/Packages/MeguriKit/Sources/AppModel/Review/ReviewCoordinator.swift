import CardRendering
import CoreBridge
import Foundation
import Observation
#if DEBUG
import OSLog
#endif

@Observable
public final class ReviewCoordinator {
    public enum Phase: Equatable { case loading, question, answer, transition, waiting, finished, ended, error }
    public private(set) var phase: Phase = .loading
    public private(set) var item: ReviewHeadItem?
    /// The head item whose side is on screen, for the answer area's labels. `item`
    /// moves to a new head as soon as it is read, before its card is presented.
    public private(set) var shownItem: ReviewHeadItem?
    public private(set) var counts = ReviewCounts(new: 0, learning: 0, review: 0)
    public private(set) var sessionID: UInt64?
    public private(set) var notice: String? {
        didSet {
            noticeRevision &+= 1
            staleAnswerNoticeRevision = nil
            leechNoticeID = nil; leechNoticeCard = nil
            leechSubject = nil; leechQuestion?.cancel(); leechQuestion = nil
        }
    }
    // Ordering only: even publishing the same persistent text supersedes an answer's notice.
    @ObservationIgnored private var noticeRevision: UInt64 = 0
    @ObservationIgnored private var staleAnswerNoticeRevision: UInt64?
    /// S2/S3: each leech outcome has its own announcement, even with identical text.
    public private(set) var leechNoticeID: UUID?
    /// N16.11 (Antoine, 2026-11-23: it "should just stay visible for as long as you
    /// are on the card"): the card presented after the leech answer. The notice stays
    /// through that whole card and goes when another card is presented.
    @ObservationIgnored private var leechNoticeCard: Int64?
    /// S2, S3: each leech outcome is announced once, kept apart from the icon so
    /// the last card's leech (whose end screen shows no icon) is still announced.
    public private(set) var leechAnnouncement: ReviewLeechAnnouncement?
    /// N16.11: while the notice is a leech answer's (`review/reviewer-strings#S3`),
    /// the screen shows it as one icon in the top controls, not as a banner.
    public var leechNotice: ReviewLeechNotice? { leechNoticeID == nil ? nil : leechSubject }
    /// N16.11: the answered card the notice is about, with its lapse count and,
    /// once read, its question. The card on screen is the one after it.
    private var leechSubject: ReviewLeechNotice?
    @ObservationIgnored private var leechQuestion: Task<Void, Never>?
    public private(set) var undoStatus: ReviewUndoStatus = .unavailable(reason: .none)
    public private(set) var redoStatus: ReviewUndoStatus = .unavailable(reason: .none)
    public private(set) var record: ReviewRecord
    public private(set) var studyState: ReviewDeckStudyState?
    public private(set) var waitingUntil: Date?
    public private(set) var paused = false
    /// The Edit Note form is open over the presented card (`review/edit-current` E2).
    public private(set) var editingNote = false
    /// Delete Note is counting the note's cards or asking about them (A6).
    private var deletingNote = false
    /// Delete Note's question, while it shows (A6).
    public private(set) var deleteQuestion: ReviewDeleteQuestion?
    /// The question's Delete, chosen while the review was paused or busy: the
    /// Mac's alert takes the key window, so its answer can come before the
    /// review resumed. It runs then.
    @ObservationIgnored private var answeredQuestion: ReviewDeleteQuestion?
    /// A form or question over the presented card owns the input (N11.1).
    public var formOpen: Bool { editingNote || deletingNote }
    public let surface: any ReviewCardSurface
    public var onPolicyRefusal: (() -> Void)?
    /// Called, synchronously, when the session comes to a terminal state (waiting or
    /// finished) from any other state (a card, its start, an error's retry): Study's walk
    /// (N24.3) moves on from here. A refresh that stays terminal does not call it again.
    public var onTerminal: (() -> Void)?
    /// N24.3: a walk's later decks reach only their own steps. Undo stays unavailable
    /// until this session's first answer or card action, Redo until one of them is undone.
    public var sessionScopedUndo = false
    /// This session's card actions that Undo, or Redo, still reaches.
    @ObservationIgnored private var cardActionSteps = (done: 0, undone: 0)
    /// True while Undo and Redo must wait: Study's walk holds them between decks (N24.3).
    public var undoHeld: () -> Bool = { false }
    // Named attachments for U154/U177; no fake summary/sync/backup providers.
    public var onRecordChanged: ((ReviewRecord) -> Void)?
    /// Collection-owned routing; pages retain only render metadata, never sync ownership.
    public var onVisibleMediaChanged: (([String]) -> Void)?
    public private(set) var visibleMediaNames: [String] = []
    /// The Study click's way to the first card (R1813); the collection sets it.
    @ObservationIgnored var startTrace: StudyStartTrace?
    /// Called once: just before the session's first card is swapped in, or as
    /// its first state other than loading shows with a session open. Study's
    /// review appears then, with its card (N16.8).
    @ObservationIgnored var onFirstPresentation: (() -> Void)?
    /// Tap zones' timings (R416), on the `uptime` clock: the last accepted
    /// answer input, and when the answer side now shown appeared.
    @ObservationIgnored private(set) var lastAnswerUptime: TimeInterval?
    @ObservationIgnored private(set) var answerShownUptime: TimeInterval?
    private let client: any ReviewSessionClient
    private let store: ReviewRecordStore
    private let clock: AppClock
    private let nativeInput: NativeReviewInput?
    private let recordDiagnostic: FieldDiagnosticRecorder
    private let nativeCoordinator = UUID()
    private let nativeGeneration: UInt64
    var nativeInputEligibility: () -> Bool = { true }
    private let uptime: () -> TimeInterval
    private var timer = ReviewActiveTime()
    private var activeTime = ReviewActiveTime()
    private var sideIsAnswer = false
    private var presentedKey: ReviewRenderKey?
    private var terminalState: ReviewTerminalState?
    // Presentation ownership survives refresh's phase changes. Head facts remain
    // authoritative, but only an explicit action may leave terminal content.
    private var terminalPresentation: Phase?
    private enum PresentationIntent: Equatable { case automatic, explicit, restoration(UUID) }
    private var restorationID: UUID?
    private var busy = false { didSet { if !busy { underCard = false } } }
    /// The running operation is a read nobody asked for (an event's or a
    /// deadline's refresh, a media retry) under the card on screen: that side
    /// and its controls stay as they are until a replacement is ready, never
    /// an empty answer area (Antoine, 2026-11-22: Show Answer flashed after a
    /// sync round). Input meanwhile is held, then given once the read is done.
    private var underCard = false
    private enum HeldInput {
        case reveal(inputTime: TimeInterval)
        case rate(ReviewRating, inputTime: TimeInterval, instant: Date, item: ReviewHeadItem)
        case restore(redo: Bool, step: ReviewUndoStatus)
    }
    private var heldInput: (input: HeldInput, presentation: UInt64, at: TimeInterval)?
    /// A held input older than this is dropped: a press acts at once or not at all.
    static let heldInputLimit: TimeInterval = 1
    /// Counts the sides shown: a held input applies only to the side it was given on.
    private var presentationRevision: UInt64 = 0
    private var refreshPending = false
    #if os(macOS)
    private var editedCardToRefocus: (session: UInt64, card: Int64, answer: Bool)?
    #endif
    private var forceQuestion = false
    private var pendingAnswer: ReviewRecord.Answer?
    private var version: UInt64 = 0
    private var persistence: Task<Void, any Error>?
    // The production store remains actor-isolated; tests can hold an exact write.
    var saveRecord: (ReviewRecord, UInt64) async throws -> Void
    private var preload: Task<Void, Never>?
    private var operation: Task<Void, Never>?
    private var resumeOperation: Task<Void, any Error>?
    private var pagePreparation: Task<Void, any Error>?
    private var closingAdmission = false
    private var startupNeedsPreparation = false
    private(set) var summaryTask: Task<Void, Never>?
    private var deadlineTimer: Timer?
    var armedDeadline: Date? { deadlineTimer?.fireDate }
    private var endTask: Task<Bool, Never>?
    private var pauseRevision: UInt64 = 0
    private var mediaArrivals = ReviewMediaArrivals()
    private var mediaPresentationRevision: UInt64 = 0
    // An internal seam lets model tests observe retries without unhosted WebKit.
    var retryMedia: ([String]) async throws -> Bool

    public init(deckID: Int64, surface: any ReviewCardSurface, store: ReviewRecordStore,
                clock: AppClock = .system, client: any ReviewSessionClient = CoreReviewSessionClient(),
                uptime: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime },
                nativeInput: NativeReviewInput? = nil, nativeGeneration: UInt64 = 0,
                recordDiagnostic: @escaping FieldDiagnosticRecorder = { _ in }) {
        self.recordDiagnostic = recordDiagnostic
        self.nativeInput = nativeInput; self.nativeGeneration = nativeGeneration
        self.surface = surface; self.store = store; self.clock = clock; self.client = client; self.uptime = uptime
        saveRecord = { record, version in try await store.save(record, version: version) }
        retryMedia = { names in
            guard let pages = surface as? ReviewPages else { return false }
            return try await pages.retryMedia(names)
        }
        record = ReviewRecord(deckID: deckID, startedAt: clock.now())
        surface.onAction = { [weak self] action in
            switch action {
            case .reveal: self?.reveal()
            case .again: self?.rate(.again)
            case .good: self?.rate(.good)
            case .play: break // CardPagePair already owns playback.
            }
        }
        surface.onRecovery = { [weak self] in self?.requestRefresh(question: true) }
        (surface as? ReviewPages)?.tapState = { [weak self] in self?.tapState() }
        surface.onWillPresent = { [weak self] in self?.firstPresentation() }
        (surface as? ReviewPages)?.onMediaReady = { [weak self] in self?.mediaPresentationReady() }
        if nativeInput != nil, let pair = surface.pair {
            let previous = pair.onPlaybackObservation
            pair.onPlaybackObservation = { [weak self, weak pair] entry, observation in
                previous?(entry, observation)
                guard let self, let pair, let session = self.sessionID else { return }
                self.nativeInput?.observePlayback(pair: pair, entry: entry, observation: observation,
                    coordinator: self.nativeCoordinator, session: session, generation: self.nativeGeneration)
            }
        }
    }
    public var pair: CardPagePair? { surface.pair }
    public var canFinish: Bool { !busy && phase != .ended }
    public var continueAvailable: Bool {
        guard terminalPresentation != nil else { return false }
        switch terminalState {
        case .active: return true
        case .waitingUntil(let instant): return Double(instant) <= clock.now().timeIntervalSince1970
        default: return false
        }
    }
    public var canContinue: Bool {
        continueAvailable && !busy && !paused && !closingAdmission && sessionID != nil &&
            (phase == .waiting || phase == .finished)
    }
    public var canRefresh: Bool { !busy && !paused && !closingAdmission && sessionID != nil && phase != .ended }
    public var canReveal: Bool { phase == .question && admitsInput && !paused && !formOpen }
    public var canRate: Bool { phase == .answer && admitsInput && !paused && !formOpen }
    public var canUndo: Bool { if case .available = undoStatus { return admitsInput && !paused && !formOpen && phase != .ended && !undoHeld() }; return false }
    public var canRedo: Bool { if case .available = redoStatus { return admitsInput && !paused && !formOpen && phase != .ended && !undoHeld() }; return false }
    /// Idle, or reading under the card on screen, which holds the input until it is done.
    private var admitsInput: Bool { !busy || (underCard && showsCard) }
    /// N20.8: Edit Note acts on a presented card, on either side, and never
    /// while a transition, a pause or another open form owns the screen.
    public var canEditNote: Bool {
        (phase == .question || phase == .answer) && item != nil && sessionID != nil &&
            !busy && !paused && !formOpen && !closingAdmission && terminalPresentation == nil
    }
    /// N20.8: Bury Card, Suspend Card and Delete Note act on the presented
    /// card, on either side, as Edit Note does.
    public var canActOnCard: Bool { canEditNote }
    /// VoiceOver's announcement of the last card action ("Card Buried"); the
    /// screen posts it once per id. No banner or toast (N20.8).
    public private(set) var cardActionAnnouncement: (id: UUID, action: ReviewCardAction)?
    /// S5: a successful Undo or Redo, with the restored step's core name.
    public private(set) var restoreAnnouncement: (id: UUID, redo: Bool, step: String)?
    // Tests replace the op; production runs `sched/manual-ops` M2 or M3 on the
    // card, naming this session so the result carries the head diff (M9).
    @ObservationIgnored var startCardAction: (ReviewCardAction, Int64, UInt64) async throws -> SchedMutation = ReviewCoordinator.coreCardAction
    nonisolated static func coreCardAction(_ action: ReviewCardAction, card: Int64, session: UInt64) async throws -> SchedMutation {
        let operation: SchedOperation = action == .bury ? .bury(.cards([card])) : .suspend(.cards([card]))
        return try await CoreSchedOpsService().start(operation, sessionID: session).value()
    }
    // Delete Note's read and its op, also replaced by tests: the op names this
    // session, so the result carries the head diff (`sched/review-session` C13.1).
    @ObservationIgnored var noteDeletionFacts: (Int64) async throws -> NoteDeletionFacts = ReviewCoordinator.coreDeletionFacts
    /// The note, the number of cards stated or counted, and the session.
    @ObservationIgnored var startNoteDeletion: (Int64, UInt64, UInt64) async throws -> NoteDeletion = ReviewCoordinator.coreNoteDeletion
    nonisolated static func coreDeletionFacts(_ note: Int64) async throws -> NoteDeletionFacts {
        try await CoreNoteService().noteDeletionFacts(noteId: note)
    }
    nonisolated static func coreNoteDeletion(_ note: Int64, cards: UInt64, session: UInt64) async throws -> NoteDeletion {
        try await CoreNoteService().startDeleteNotes(ids: [note], review: .init(sessionID: session, confirmedCards: cards)).value()
    }
    public var progress: Double { sessionProgress.fraction }
    /// Answers given and cards left in this session, for the bottom-edge bar (N16.1).
    public var sessionProgress: ReviewSessionProgress {
        ReviewSessionProgress(answered: record.answers.count,
            remaining: Int(counts.new) + Int(counts.learning) + Int(counts.review))
    }
    /// What the end of a session states (N16.5). Active time is the monotonic
    /// study clock, which stops while the session is paused or at its end.
    public var sessionSummary: ReviewSessionSummary {
        ReviewSessionSummary(cards: Set(record.answers.map(\.cardID)).count, seconds: activeMilliseconds / 1_000)
    }
    /// The session's active study time so far (N16.5).
    public var activeMilliseconds: UInt64 { activeTime.milliseconds(at: uptime(), capSeconds: UInt32.max) }
    #if DEBUG
    private var startObservation: ReviewStartObservation?
    public var debugSessionStatus: String {
        switch phase {
        case .loading:
            if sessionID != nil { return "cardLoad" }
            let stage = startObservation?.stage
            if stage == .maintenanceQueued,
               let call = MaintenanceCallObservation.shared.currentCall {
                return "maintenanceQueued:\(call.name)"
            }
            return stage?.rawValue ?? "coreStart"
        case .question: return "question"
        case .answer: return "answer"
        case .transition: return "transition"
        case .waiting: return "waiting"
        case .finished: return "finished"
        case .ended: return "ended"
        case .error: return "error"
        }
    }
    #endif

    public func start() async {
        guard !closingAdmission, sessionID == nil, !busy, phase == .loading else { return }
        recordDiagnostic(.init(component: .review, operation: .start, stage: .requested, outcome: .observed))
        busy = true
        // Core start owns admission through its terminal result, even if pause
        // arrives before either task executes. Only page preparation is cancelled.
        let coreStart = Task {
            #if DEBUG
            let observation = ReviewStartObservation()
            startObservation = observation
            return try await client.start(deckID: record.deckID, observation: observation)
            #else
            return try await client.start(deckID: record.deckID)
            #endif
        }
        let task = Task { await startOwned(coreStart) }
        operation = task
        await withTaskCancellationHandler {
            await task.value
        } onCancel: {
            task.cancel()
        }
    }
    private func startOwned(_ coreStart: Task<ReviewStartResult, any Error>) async {
        var failureStage = FieldDiagnosticObservation.Stage.admission
        #if DEBUG
        let logger = Logger(subsystem: "Meguri", category: "ReviewStartup")
        logger.notice("start.begin")
        #endif
        do {
            let result = try await coreStart.value
            startTrace?.mark(.core)
            failureStage = .presentation
            #if DEBUG
            logger.notice("core.returned")
            #endif
            switch result {
            case .refused(.fsrsPolicyPending):
                startTrace?.cancel()
                recordDiagnostic(.init(component: .review, operation: .start, stage: .admission, outcome: .refused))
                onPolicyRefusal?(); phase = .error; notice = "Meguri couldn’t prepare this collection for study."
            case .refused(.presetUnsupported):
                startTrace?.cancel()
                recordDiagnostic(.init(component: .review, operation: .start, stage: .admission, outcome: .refused))
                phase = .error; notice = "This preset needs a newer Meguri"
            case .started(let id, let generation, let head, _):
                recordDiagnostic(.init(component: .review, operation: .start, stage: .coreAccepted, outcome: .succeeded))
                sessionID = id
                try nativeInput?.bindSession(coordinator: nativeCoordinator, session: id, generation: generation, deck: record.deckID)
                startupNeedsPreparation = true
                activeTime.start(at: uptime())
                if paused { activeTime.pause(at: uptime()) }
                #if DEBUG
                logger.notice("surface.begin")
                #endif
                let loaded = try await preparePages { try await self.surface.load() }
                if loaded { startupNeedsPreparation = false; startTrace?.mark(.loaded) }
                #if DEBUG
                logger.notice("surface.end")
                logger.notice("apply.begin")
                #endif
                try await apply(head, question: true)
                #if DEBUG
                logger.notice("apply.end")
                logger.notice("persist.begin")
                #endif
                failureStage = .persistence
                try await persist()
                #if DEBUG
                logger.notice("persist.end")
                #endif
            }
        } catch {
            recordDiagnostic(.init(component: .review, operation: .start,
                stage: failureStage, outcome: .failed, failure: .other))
            #if DEBUG
            logger.notice("start.failed")
            #endif
            fail(error)
        }
        completeOperation()
        #if DEBUG
        logger.notice("start.complete")
        #endif
    }

    /// Tap zones (U180): the side that takes a tap now. The card view adds
    /// its own facts (the update on screen, its width, assistive technologies).
    func tapState() -> ReviewTapState? {
        let side: ReviewTapState.Side? = canReveal ? .question : canRate ? .answer : nil
        return ReviewTapState(side: side, update: nil, visibleX: 0...0,
            doubleTapPrevention: ReviewTapRules.defaultDoubleTapPrevention,
            lastAnswerUptime: lastAnswerUptime, answerShownUptime: answerShownUptime, assistiveTechnology: false)
    }

    public func reveal() {
        let inputTime = uptime()
        if phase == .question, hold(.reveal(inputTime: inputTime)) { return }
        reveal(inputTime: inputTime)
    }
    private func reveal(inputTime: TimeInterval) {
        guard phase == .question, !busy, !paused, !formOpen else { return }
        busy = true; phase = .transition
        operation = Task {
            #if DEBUG
            let logger = Logger(subsystem: "Meguri", category: "ReviewAnswerStage")
            #endif
            do {
                #if DEBUG
                logger.debug("surfaceReveal.begin")
                #endif
                _ = try await preparePages { [self] in
                    try await surface.reveal(inputTime: inputTime)
                    try Task.checkCancellation()
                    #if DEBUG
                    logger.debug("surfaceReveal.end")
                    #endif
                    if let nativeInput, let pair = surface.pair, let sessionID {
                        #if DEBUG
                        logger.debug("nativeImage.begin")
                        #endif
                        try await nativeInput.captureImage(pair: pair, coordinator: nativeCoordinator,
                            session: sessionID, generation: nativeGeneration)
                        #if DEBUG
                        logger.debug("nativeImage.end")
                        #endif
                    }
                    try Task.checkCancellation()
                    sideIsAnswer = true
                    answerShownUptime = uptime()
                    presentationRevision &+= 1
                    phase = .answer
                }
            } catch { nativeInput?.failed(error); fail(error) }
            completeOperation()
            #if DEBUG
            logger.debug("reveal.complete")
            #endif
        }
    }

    public func rate(_ rating: ReviewRating) {
        let inputTime = uptime()
        let instant = clock.now()
        if phase == .answer, let shownItem, hold(.rate(rating, inputTime: inputTime, instant: instant, item: shownItem)) { return }
        rate(rating, inputTime: inputTime, instant: instant)
    }
    private func rate(_ rating: ReviewRating, inputTime: TimeInterval, instant: Date) {
        guard phase == .answer, !busy, !paused, !formOpen, let item, let sessionID else { return }
        dismissLeechNotice()
        let answerNoticeRevision = noticeRevision
        // All input paths enter this synchronous gate, before any suspension.
        busy = true; phase = .transition
        let use: NativeReviewInput.AnswerUse?
        do {
            if let nativeInput {
                use = try surface.admitNativeInput(nativeInput, coordinator: nativeCoordinator, session: sessionID,
                    generation: nativeGeneration, deck: record.deckID, item: item, rating: rating,
                    instant: Int64(instant.timeIntervalSince1970 * 1000),
                    eligible: nativeInputEligibility() && terminalState == .active && sideIsAnswer && !refreshPending &&
                        presentedKey == item.renderKey)
            } else { use = nil }
        } catch { busy = false; nativeInput?.failed(error); fail(error); return }
        lastAnswerUptime = inputTime
        timer.pause(at: inputTime)
        let elapsed = use?.elapsed ?? timer.milliseconds(at: inputTime, capSeconds: item.homePreset.maximumAnswerSeconds)
        let answer = ReviewRecord.Answer(cardID: item.cardId, rating: Self.name(rating), kind: String(describing: item.kind),
                                         answeredAt: instant, elapsedMilliseconds: elapsed)
        pendingAnswer = answer
        operation = Task {
            var answerReturned = false
            do {
                let outcome = try await client.answer(sessionID: sessionID, item: item, rating: rating,
                    at: Int64(instant.timeIntervalSince1970 * 1_000), elapsed: elapsed)
                answerReturned = true
                switch outcome {
                case .accepted(let diff, let leech, let suspended, _):
                    recordDiagnostic(.init(component: .review, operation: .answer, stage: .coreAccepted, outcome: .succeeded))
                    if let use { nativeInput?.completed(use, outcome: "accepted") }
                    // A failure may arrive while answer() returns. Never resurrect it.
                    if let pendingAnswer, pendingAnswer.id == answer.id {
                        record.answers.append(pendingAnswer); record.undone.removeAll(); cardActionSteps.undone = 0
                        self.pendingAnswer = nil
                        if noticeRevision == answerNoticeRevision {
                            if leech { showLeechNotice(suspended: suspended, item: item, rating: rating) }
                            else if staleAnswerNoticeRevision == answerNoticeRevision { notice = nil }
                        }
                        if suspended { record.suspended.insert(item.cardId) }
                    }
                    enqueuePersistence(diagnosticAnswer: true)
                    let needsRefresh = refreshPending
                    let intent = restorationIntent
                    refreshPending = false; forceQuestion = false
                    do {
                        let head = needsRefresh ? try await client.head(sessionID: sessionID) : diff.head
                        try await apply(head, question: true, inputTime: inputTime, intent: intent)
                        recordDiagnostic(.init(component: .review, operation: .answer, stage: .presentation,
                            outcome: paused || closingAdmission ? .waiting : .succeeded))
                    } catch {
                        recordDiagnostic(.init(component: .review, operation: .answer, stage: .presentation, outcome: .failed, failure: .other))
                        // Presentation failure cannot skip the accepted record.
                        try await persist(diagnosticAnswer: true)
                        throw error
                    }
                    persistAfterPresentation(diagnosticAnswer: true)
                case .stale(let head, let showNotice):
                    recordDiagnostic(.init(component: .review, operation: .answer, stage: .coreAccepted, outcome: .stale))
                    if let use { nativeInput?.completed(use, outcome: "stale") }
                    pendingAnswer = nil
                    if showNotice { notice = "Card changed, please answer again" }
                    try await apply(head, question: true)
                case .notAtHead(let head):
                    recordDiagnostic(.init(component: .review, operation: .answer, stage: .coreAccepted, outcome: .refused))
                    if let use { nativeInput?.completed(use, outcome: "not-at-head") }
                    pendingAnswer = nil
                    try await apply(head, question: true)
                }
            } catch {
                if !answerReturned {
                    recordDiagnostic(.init(component: .review, operation: .answer, stage: .coreAccepted, outcome: .failed, failure: .other))
                }
                if let use { nativeInput?.completed(use, outcome: "failed") }
                pendingAnswer = nil
                notice = String(describing: error)
                // An uncertain answer is never retried; ask the authoritative head.
                let intent = restorationIntent
                refreshPending = false; forceQuestion = false
                do { try await apply(client.head(sessionID: sessionID), question: true, intent: intent) }
                catch { fail(error) }
            }
            completeOperation()
        }
    }

    /// Bury Card or Suspend Card (`review/card-actions` A4, A5): the card
    /// leaves the head and the next card shows on its question side, or the
    /// end of the session. One undo step brings it back.
    public func act(_ action: ReviewCardAction) {
        guard canActOnCard, let item else { return }
        switch action {
        case .bury, .suspend:
            let start = startCardAction
            perform(action) { try await start(action, item.cardId, $0).headDiff }
        case .deleteNote:
            askToDelete(item.noteId, shown: nil)
        }
    }

    /// Delete Note (A6): a note with one card is deleted at once; one with more
    /// asks first. The count is read when the command is chosen and again when
    /// the question is answered, so it asks again when that count changed. The
    /// answer timer keeps running meanwhile, as under any open item (A12).
    private func askToDelete(_ note: Int64, shown: ReviewDeleteQuestion?) {
        deletingNote = true; heldInput = nil
        (surface as? ReviewPages)?.inputActive = false
        let presentation = presentationRevision
        busy = true
        operation = Task {
            let facts: NoteDeletionFacts
            do { facts = try await noteDeletionFacts(note) }
            catch {
                busy = false
                notice = String(describing: error)
                // The note may be gone: show what the session has now.
                refreshPending = true
                return endDeleting()
            }
            busy = false
            guard !closingAdmission, sessionID != nil, presentation == presentationRevision else {
                return endDeleting()
            }
            if paused {
                guard let shown else { return endDeleting() }
                answeredQuestion = shown
                return
            }
            guard facts.cards <= 1 || facts.cards == shown?.cards else {
                deleteQuestion = ReviewDeleteQuestion(note: note, cards: facts.cards, sortField: facts.sortField)
                return
            }
            releaseDeleting()
            guard canActOnCard else { return endDeleting() }
            let start = startNoteDeletion
            perform(.deleteNote) { session in
                let deletion = try await start(note, facts.cards, session)
                // Already gone: no step was made, so nothing is announced.
                guard deletion.count > 0 else { throw BridgeError.stale(table: .notes, key: String(note)) }
                return deletion.headDiff
            }
        }
    }
    /// The question's Delete.
    public func confirmDelete(_ question: ReviewDeleteQuestion) {
        guard deleteQuestion == question else { return }
        deleteQuestion = nil
        answeredQuestion = question
        deleteAnswered()
    }
    private func deleteAnswered() {
        guard !busy, !paused, let question = answeredQuestion else { return }
        answeredQuestion = nil
        askToDelete(question.note, shown: question)
    }
    /// The question's Cancel: nothing changes, and a refresh held meanwhile runs.
    /// Only for the question on screen: a dismissed one says nothing about the
    /// question that replaced it.
    public func cancelDelete(_ question: ReviewDeleteQuestion) {
        guard deleteQuestion == question else { return }
        endDeleting()
    }
    private func releaseDeleting() {
        deletingNote = false; deleteQuestion = nil; answeredQuestion = nil
        if !paused && phase != .ended { (surface as? ReviewPages)?.inputActive = !formOpen }
    }
    private func endDeleting() {
        releaseDeleting()
        guard sessionID != nil, phase != .ended, !closingAdmission else { return }
        if refreshPending {
            leaveForRefresh()
            if !busy && !paused { refresh() }
        } else { retryArrivedMedia() }
    }

    private func perform(_ action: ReviewCardAction, _ run: @escaping (UInt64) async throws -> ReviewHeadDiff?) {
        guard canActOnCard, let sessionID, let acting = item?.cardId else { return }
        dismissLeechNotice()
        busy = true; phase = .transition
        let inputTime = uptime()
        timer.pause(at: inputTime)
        operation = Task {
            var acted = false, countChanged = false
            do {
                let diff = try await run(sessionID)
                acted = true
                cardActionSteps = (cardActionSteps.done + 1, 0)
                let intent = restorationIntent
                let needsRefresh = refreshPending || diff == nil
                refreshPending = false; forceQuestion = false
                let head = needsRefresh ? try await client.head(sessionID: sessionID) : diff!.head
                try await apply(head, question: true, inputTime: inputTime, intent: intent)
                // A new step: what was undone can no longer be redone.
                record.undone.removeAll()
                cardActionAnnouncement = (UUID(), action)
            } catch {
                // A refused or failed op changes nothing on screen but its error
                // (A1): the same card keeps its side and its timer goes on. When
                // the op committed and only showing the next card failed, that
                // card shows on its question side (A4).
                // Delete Note's note or its number of cards changed meanwhile: the
                // review shows what it has now, and a new count asks again (A6).
                switch error {
                case BridgeError.stale(table: .cards, _) where action == .deleteNote: countChanged = true
                case BridgeError.stale(table: .notes, _) where action == .deleteNote: break
                default: notice = String(describing: error)
                }
                // A committed action is a new step even when its card could not show.
                if acted { record.undone.removeAll() }
                let intent = restorationIntent
                refreshPending = false; forceQuestion = false
                do { try await apply(client.head(sessionID: sessionID), question: acted, intent: intent) }
                catch { fail(error) }
                if phase == .question || phase == .answer { timer.resume(at: uptime()) }
            }
            completeOperation()
            if countChanged, canActOnCard, let item, item.cardId == acting { askToDelete(item.noteId, shown: nil) }
        }
    }

    public func restore(redo: Bool = false) {
        guard (redo ? canRedo : canUndo), let sessionID else { return }
        dismissLeechNotice()
        if hold(.restore(redo: redo, step: redo ? redoStatus : undoStatus)) { return }
        // Only an answer step moves the record's answers; a bury, a suspend or an edit does not.
        let answerStep: Bool = {
            if case .available(let step) = redo ? redoStatus : undoStatus { return step.kind == .answer }
            return false
        }()
        // The answer this step moves, read now: a commit failure reported while
        // the restore runs may remove answers, and then this one is gone too.
        let moving = answerStep ? (redo ? record.undone.last?.id : record.answers.last?.id) : nil
        let stepName: String? = {
            if case .available(let step) = redo ? redoStatus : undoStatus { return step.name }
            return nil
        }()
        let cardAction = stepName.map(ReviewStepNames.cardActions.contains) ?? false
        busy = true; phase = .transition
        let intent = beginRestoration()
        timer.pause(at: uptime())
        operation = Task {
            do {
                let head = try await client.restore(sessionID: sessionID, redo: redo)
                if cardAction {
                    if redo, cardActionSteps.undone > 0 { cardActionSteps = (cardActionSteps.done + 1, cardActionSteps.undone - 1) }
                    else if !redo, cardActionSteps.done > 0 { cardActionSteps = (cardActionSteps.done - 1, cardActionSteps.undone + 1) }
                }
                if let moving {
                    if redo {
                        if record.undone.last?.id == moving, var answer = record.undone.popLast() {
                            answer.durable = false; record.answers.append(answer)
                        }
                    } else if record.answers.last?.id == moving, let answer = record.answers.popLast() {
                        record.undone.append(answer)
                    }
                }
                do { try await apply(head, question: true, intent: intent) }
                catch {
                    // The original Undo/Redo record must drain even if rendering fails.
                    try await persist()
                    throw error
                }
                try await persist()
                if let stepName { restoreAnnouncement = (UUID(), redo, stepName) }
            } catch {
                notice = String(describing: error)
                let recoveryIntent = restorationIntent
                refreshPending = false; forceQuestion = false
                do { try await apply(client.head(sessionID: sessionID), question: true, intent: recoveryIntent) }
                catch { fail(error) }
            }
            completeOperation()
        }
    }

    /// Ordered fan-out calls this synchronously, including while rendering awaits.
    public func receive(_ event: CoreEvent) {
        switch event.kind {
        case .commitFailed(let id, let cardID, let error) where id == sessionID:
            commitFailed(cardID: cardID, error: error)
        case .queueHeadChanged(let id, _) where id == sessionID:
            requestRefresh()
        case .currentCardChanged(let id, _, _) where id == sessionID:
            requestRefresh()
        case .presetUnsupported(let id, _) where id == sessionID:
            notice = "This preset needs a newer Meguri"; phase = .error
        case .waitingUntil(let id, let instant) where id == sessionID:
            terminalChanged(.waitingUntil(instant: instant))
        case .finished(let id, _) where id == sessionID:
            terminalChanged(.finished)
        case .changes(let change):
            // Incoming sync changes cannot acknowledge a local answer commit.
            guard change.source != .syncIncoming else { break }
            // Review commits are ordered. Retain accepted-vs-durable distinction.
            for card in change.cards where !change.revlogAdded.isEmpty {
                if let index = record.answers.firstIndex(where: { $0.cardID == card.id && !$0.durable }) {
                    record.answers[index].durable = true
                } else if pendingAnswer?.cardID == card.id { pendingAnswer?.durable = true }
            }
        default: break
        }
    }

    func terminalChanged(_ hint: ReviewTerminalState) {
        // head() itself emits terminal events. A hint already satisfied by
        // the applied head must not start another polling cycle.
        if terminalState != hint { requestRefresh() }
    }

    func commitFailed(cardID: Int64, error: BridgeError) {
        nativeInput?.failed(error)
        record.reject(cardID: cardID)
        pendingAnswer = nil
        if case .stale(table: .cards, key: _) = error {
            notice = "The card changed before your answer was saved. Please answer again."
            staleAnswerNoticeRevision = noticeRevision
        } else {
            notice = "Couldn’t save the answer. \(error)"
        }
        _ = beginRestoration()
        requestRefresh(question: true)
        enqueuePersistence()
    }

    public func requestRefresh(question: Bool = false) {
        guard !closingAdmission, sessionID != nil, phase != .ended else { return }
        refreshPending = true; forceQuestion = forceQuestion || question
        // E2: the side on screen is not rendered again while the form is
        // open; the read runs once when it closes.
        if formOpen { return }
        leaveForRefresh()
        if !busy && !paused { refresh() }
    }
    /// A refresh never empties the answer area of a card on screen: that side
    /// stays until the read presents its replacement (or keeps it).
    private func leaveForRefresh() {
        if !paused && terminalPresentation == nil && !showsCard { phase = .transition }
    }
    private var showsCard: Bool { phase == .question || phase == .answer }
    /// Holds input given while a read runs under the card on screen; the first one wins.
    private func hold(_ input: HeldInput) -> Bool {
        guard busy, underCard, showsCard, !paused, !formOpen else { return false }
        if heldInput == nil { heldInput = (input, presentationRevision, uptime()) }
        return true
    }
    /// Gives the held input once nothing runs, to the side it was given on.
    private func giveHeldInput() {
        guard !busy, let held = heldInput else { return }
        heldInput = nil
        guard held.presentation == presentationRevision, showsCard, !paused, !formOpen, !closingAdmission,
              uptime() - held.at <= Self.heldInputLimit else { return }
        switch held.input {
        case .reveal(let inputTime): reveal(inputTime: inputTime)
        case .rate(let rating, let inputTime, let instant, let shown):
            // The same choice: the card, its state and the labels that were on the buttons.
            guard let item, item.cardId == shown.cardId, item.stateToken == shown.stateToken,
                  item.renderKey == shown.renderKey, Self.labels(item) == Self.labels(shown) else { return }
            rate(rating, inputTime: inputTime, instant: instant)
        case .restore(let redo, let step):
            // The step named on the button or menu when it was pressed.
            guard (redo ? redoStatus : undoStatus) == step else { return }
            restore(redo: redo)
        }
    }
    private static func labels(_ item: ReviewHeadItem) -> [ReviewAnswerLabel] {
        let states = item.nextStates
        return [states.again.label, states.hard.label, states.good.label, states.easy.label]
    }
    public func retry() {
        // Check Now refreshes facts. Error Retry explicitly recovers presentation.
        if phase == .error { _ = beginRestoration() }
        requestRefresh(question: true)
    }
    public func continueReview() {
        guard canContinue else { return }
        forceQuestion = true
        refresh(intent: .explicit)
    }
    private var restorationIntent: PresentationIntent {
        restorationID.map { .restoration($0) } ?? .automatic
    }
    private func beginRestoration() -> PresentationIntent {
        guard !closingAdmission, sessionID != nil, phase != .ended else { return .automatic }
        let id = UUID()
        restorationID = id
        return .restoration(id)
    }
    private func finishRestoration(_ intent: PresentationIntent) {
        // Older reads/presentations cannot consume a newer recovery event.
        if case .restoration(let id) = intent, restorationID == id { restorationID = nil }
    }
    private func refresh(intent: PresentationIntent = .automatic) {
        guard !closingAdmission, let sessionID, !busy, !paused, !formOpen else { return }
        let restoration = restorationIntent
        let presentationIntent = restoration == .automatic ? intent : restoration
        busy = true
        leaveForRefresh()
        underCard = showsCard
        let question = forceQuestion; forceQuestion = false; refreshPending = false
        operation = Task {
            do {
                try await apply(client.head(sessionID: sessionID), question: question, intent: presentationIntent)
                try await persist()
                #if os(macOS)
                restoreEditedCardFocus()
                #endif
            }
            catch { fail(error) }
            completeOperation()
        }
    }
    #if os(macOS)
    private func restoreEditedCardFocus() {
        guard !paused, !formOpen, !closingAdmission, let edited = editedCardToRefocus else { return }
        editedCardToRefocus = nil
        guard sessionID == edited.session, item?.cardId == edited.card,
              shownItem?.renderKey == item?.renderKey, presentedKey == item?.renderKey,
              showsCard, sideIsAnswer == edited.answer else { return }
        // ReviewPages waits for this exact native update's commit and key return.
        (surface as? ReviewPages)?.restoreFocusAfterEditing(
            cardID: edited.card, side: edited.answer ? .answer : .question)
    }
    #endif
    private func completeOperation() {
        busy = false
        if answeredQuestion != nil && !paused { return deleteAnswered() }
        if refreshPending && !paused && !formOpen { refresh() }
        else {
            // A media retry keeps the presentation: the held input goes first.
            giveHeldInput()
            retryArrivedMedia()
        }
        giveHeldInput()
    }

    func mediaArrived(_ names: [String]) {
        guard phase != .ended else { return }
        guard mediaArrivals.insert(names) else { mediaUnavailable(); return }
        retryArrivedMedia()
    }
    func mediaPresentationReady() {
        mediaPresentationRevision &+= 1
        retryArrivedMedia()
    }
    private func retryArrivedMedia() {
        guard !busy, !paused, !formOpen, sessionID != nil, phase == .question || phase == .answer,
              !mediaArrivals.isEmpty else { return }
        let names = mediaArrivals.take(), revision = pauseRevision, expected = sessionID
        let presentation = mediaPresentationRevision
        busy = true; underCard = true
        operation = Task {
            var deferred = false
            do {
                deferred = !(try await retryMedia(names))
            } catch {
                if revision == pauseRevision, sessionID == expected, phase != .ended {
                    notice = "Couldn’t refresh card media. Try again, or return to Home."
                    phase = .error
                }
            }
            guard sessionID == expected, phase != .ended else { busy = false; return }
            if deferred || revision != pauseRevision {
                if !mediaArrivals.insert(names) { mediaUnavailable() }
                // Presentation/resume owns the next attempt; never spin on readiness.
                busy = false
                if refreshPending && !paused { refresh() }
                else {
                    giveHeldInput()
                    if presentation != mediaPresentationRevision { retryArrivedMedia() }
                }
                giveHeldInput()
            } else { completeOperation() }
        }
    }

    @discardableResult
    private func apply(_ head: ReviewHead, question: Bool, inputTime: TimeInterval? = nil,
                       whilePaused: Bool = false, intent: PresentationIntent = .automatic) async throws -> Date? {
        guard !closingAdmission, sessionID != nil, phase != .ended else { return nil }
        summaryTask?.cancel(); summaryTask = nil
        counts = head.counts
        terminalState = head.terminalState
        guard let sessionID else { return nil }
        let previous = item
        item = head.items.first
        #if os(macOS)
        if editedCardToRefocus?.card != item?.cardId { editedCardToRefocus = nil }
        #endif
        switch head.terminalState {
        case .active:
            guard item != nil else { throw BridgeError.internal("Active review head has no item") }
            studyState = nil; waitingUntil = nil
            if let terminalPresentation, intent == .automatic {
                // No render, present or autoplay while terminal content owns the
                // screen, including deadline, event and resume reads.
                phase = terminalPresentation
                timer.pause(at: uptime()); activeTime.pause(at: uptime())
                clearVisibleMedia()
            } else {
                _ = try await preparePages(whilePaused: whilePaused) {
                    try await self.preparePresentation(head, sessionID: sessionID, previous: previous,
                                                       question: question, inputTime: inputTime, intent: intent)
                }
            }
        case .waitingUntil, .finished:
            // No first card to show: the start's intervals end without one.
            startTrace?.cancel()
            // N16.11: the leech icon belongs to a card; the end screen has none.
            dismissLeechNotice()
            clearVisibleMedia()
            surface.invalidatePresentationAudio()
            preload?.cancel(); await preload?.value; preload = nil
            timer.pause(at: uptime()); activeTime.pause(at: uptime())
            studyState = nil; presentationRevision &+= 1
            // From cards, a start, or an error's retry: any way into the end state counts.
            let entering = phase != .waiting && phase != .finished
            if case .waitingUntil(let instant) = head.terminalState {
                waitingUntil = Date(timeIntervalSince1970: Double(instant)); phase = .waiting
            } else { waitingUntil = nil; phase = .finished }
            terminalPresentation = phase; shownItem = nil
            firstPresentation()
            if entering { onTerminal?() }
            // An empty head settles the restoration it belongs to.
            // Later work still requires a new explicit action.
            finishRestoration(intent)
            // Committed facts are optional and must not hold operation/lifecycle admission.
            let revision = pauseRevision
            summaryTask = Task { [weak self, client, deckID = record.deckID] in
                do {
                    let state = try await client.studyState(deckID: deckID)
                    guard let self, !Task.isCancelled, self.sessionID == sessionID,
                          self.pauseRevision == revision,
                          self.phase == .waiting || self.phase == .finished else { return }
                    self.studyState = state
                    if self.phase == .finished, self.record.finished != state.finished {
                        self.record.finished = state.finished
                        self.enqueuePersistence()
                    }
                } catch {
                    guard let self, !Task.isCancelled, self.sessionID == sessionID,
                          self.pauseRevision == revision,
                          self.phase == .waiting || self.phase == .finished else { return }
                    self.notice = "Couldn’t load the study summary. \(error)"
                }
            }
        }
        var undo = try await client.undoStatus(sessionID: sessionID, redo: false)
        var redo = try await client.undoStatus(sessionID: sessionID, redo: true)
        if sessionScopedUndo {
            if record.answers.isEmpty && cardActionSteps.done == 0 { undo = .unavailable(reason: .none) }
            if record.undone.isEmpty && cardActionSteps.undone == 0 { redo = .unavailable(reason: .none) }
        }
        undoStatus = undo; redoStatus = redo
        let deadline = min(Date(timeIntervalSince1970: Double(head.validUntil)), waitingUntil ?? .distantFuture)
        arm(at: deadline)
        return deadline
    }

    /// One child owns only visual preparation. Its parent retains Core calls and
    /// record writes, and joins this child before lifecycle physical suspension.
    @discardableResult private func preparePages(
        whilePaused: Bool = false,
        _ work: @escaping @MainActor () async throws -> Void
    ) async throws -> Bool {
        guard !closingAdmission, whilePaused || !paused else { forceQuestion = true; return false }
        let preparation = Task {
            try Task.checkCancellation()
            try await work()
            try Task.checkCancellation()
        }
        pagePreparation = preparation
        let result = await withTaskCancellationHandler {
            await preparation.result
        } onCancel: {
            preparation.cancel()
        }
        pagePreparation = nil
        if case .failure(let error) = result {
            // Cancellation belongs to this child, never to a Core result or
            // persistence failure observed after a lifecycle change.
            if error is CancellationError && preparation.isCancelled && paused {
                forceQuestion = true
                return false
            }
            throw error
        }
        return true
    }

    private func preparePresentation(_ head: ReviewHead, sessionID: UInt64, previous: ReviewHeadItem?,
                                     question: Bool, inputTime: TimeInterval?, intent: PresentationIntent) async throws {
        guard let item = head.items.first else { throw BridgeError.internal("Active review head has no item") }
        #if DEBUG
        let logger = Logger(subsystem: "Meguri", category: "ReviewStartup")
        logger.notice("render.begin")
        #endif
        surface.beginPresentationAudio()
        // Stop the previous head's speculative work before admitting this presentation.
        preload?.cancel(); await preload?.value; preload = nil
        try Task.checkCancellation()
        let renderLater = surface.hasRender(for: item)
        if !renderLater { try await surface.render(sessionID: sessionID, items: head.items) }
        try Task.checkCancellation()
        startTrace?.mark(.rendered)
        #if DEBUG
        logger.notice("render.end")
        #endif
        guard self.sessionID == sessionID else { throw BridgeError.unavailable(reason: "Session ended during rendering") }
        publishVisibleMedia()
        let needsPresentation = question || previous?.cardId != item.cardId || presentedKey != item.renderKey
        if needsPresentation {
            preload?.cancel(); await preload?.value; preload = nil
            try Task.checkCancellation()
            let keepAnswer = !question && sideIsAnswer && previous?.cardId == item.cardId
            // Input given from here on meets another page: never given (F3).
            presentationRevision &+= 1
            #if DEBUG
            logger.notice("present.begin")
            #endif
            try await surface.present(item: item, inputTime: inputTime ?? uptime())
            try Task.checkCancellation()
            startTrace?.mark(.presented)
            #if DEBUG
            logger.notice("present.end")
            #endif
            guard self.sessionID == sessionID else { throw BridgeError.unavailable(reason: "Session ended during presentation") }
            presentedKey = item.renderKey
            publishVisibleMedia()
            sideIsAnswer = false
            timer.start(at: uptime())
            if paused { timer.pause(at: uptime()) }
            if keepAnswer {
                try await surface.reveal(inputTime: uptime()); sideIsAnswer = true
                answerShownUptime = uptime()
            }
            presentationRevision &+= 1
        }
        try Task.checkCancellation()
        terminalPresentation = nil
        shownItem = item
        presentedForLeechNotice(item.cardId)
        phase = sideIsAnswer ? .answer : .question
        firstPresentation()
        finishRestoration(intent)
        if !paused { activeTime.resume(at: uptime()) }
        let next = head.items.dropFirst().first
        if renderLater || next != nil {
            let revision = pauseRevision
            preload = Task { [weak self] in
                guard let self else { return }
                do {
                    try Task.checkCancellation()
                    if renderLater { try await surface.render(sessionID: sessionID, items: head.items) }
                    try Task.checkCancellation()
                    guard self.sessionID == sessionID, pauseRevision == revision,
                          presentedKey == item.renderKey, !closingAdmission else { return }
                    publishVisibleMedia()
                    if let next { try await surface.preload(item: next) }
                } catch {
                    // Speculative preparation has the same cancellation/failure policy as preload.
                }
            }
        }
    }

    private func arm(at date: Date) {
        deadlineTimer?.invalidate(); deadlineTimer = nil
        guard !paused, date < .distantFuture, !clock.isFixed else { return }
        let fire = max(date, Date(timeIntervalSince1970: floor(clock.now().timeIntervalSince1970) + 1))
        deadlineTimer = Timer(fire: fire, interval: 0, repeats: false) { [weak self] _ in
            Task { @MainActor in self?.requestRefresh() }
        }
        if let deadlineTimer { RunLoop.main.add(deadlineTimer, forMode: .common) }
    }

    public func beginPause() {
        summaryTask?.cancel()
        pauseRevision &+= 1
        paused = true
        // Input held under a read belongs to the card as it was; after a pause it is gone.
        heldInput = nil
        // Only the shared visual child is cancelled; original Core calls and
        // accepted/Undo record persistence drain in their parent operations.
        if pagePreparation != nil {
            forceQuestion = true
            pagePreparation?.cancel()
        }
        (surface as? ReviewPages)?.inputActive = false
        surface.pair?.ownsKeyboardFocus = false
        timer.pause(at: uptime()); activeTime.pause(at: uptime())
        deadlineTimer?.invalidate(); deadlineTimer = nil
        surface.pair?.revokeReviewAudio()
    }
    public func pause() async throws {
        beginPause()
        timer.pause(at: uptime()); activeTime.pause(at: uptime())
        deadlineTimer?.invalidate(); deadlineTimer = nil
        surface.pair?.pauseAudio()
        await operation?.value
        _ = await resumeOperation?.result
        _ = await persistence?.result
        timer.pause(at: uptime()); activeTime.pause(at: uptime())
        preload?.cancel(); await preload?.value; preload = nil
        await surface.suspend()
        try await persist()
    }
    public func resume() async throws {
        guard !closingAdmission else { return }
        if let resumeOperation { return try await resumeOperation.value }
        guard let sessionID, phase != .ended, paused else { return }
        let revision = pauseRevision
        await operation?.value
        guard !closingAdmission, self.sessionID == sessionID, phase != .ended,
              paused, revision == pauseRevision else { return }
        if let resumeOperation { return try await resumeOperation.value }
        busy = true
        let task = Task { try await resumeOwned(sessionID: sessionID, revision: revision) }
        resumeOperation = task
        try await withTaskCancellationHandler {
            try await task.value
        } onCancel: {
            task.cancel()
        }
    }
    private func resumeOwned(sessionID: UInt64, revision: UInt64) async throws {
        defer { resumeOperation = nil }
        guard !closingAdmission, self.sessionID == sessionID, phase != .ended,
              paused, revision == pauseRevision else { busy = false; return }
        do {
            let ready = try await preparePages(whilePaused: true) {
                await self.surface.resume()
                try Task.checkCancellation()
                if self.startupNeedsPreparation { try await self.surface.load() }
            }
            // A second Pause cancels only preparation; caller cancellation cancels this owner too.
            try Task.checkCancellation()
            guard ready, !closingAdmission, revision == pauseRevision else { busy = false; return }
            startupNeedsPreparation = false
            var resumedDeadline: Date?
            if formOpen {
                // E2: the read and any render wait for the form to close.
                refreshPending = true
            } else {
                // Consume only requests known before this read. Later events own
                // another fresh read, including those received during presentation.
                let intent = restorationIntent
                let question = forceQuestion
                forceQuestion = false; refreshPending = false
                // Read the retained Core session afresh, outside cancellable visuals.
                let head = try await client.head(sessionID: sessionID)
                guard !closingAdmission, self.sessionID == sessionID, phase != .ended,
                      revision == pauseRevision else { busy = false; return }
                resumedDeadline = try await apply(head, question: question, whilePaused: true, intent: intent)
            }
            try Task.checkCancellation()
            guard !closingAdmission, revision == pauseRevision else { busy = false; return }
            paused = false
            if let resumedDeadline { arm(at: resumedDeadline) }
            (surface as? ReviewPages)?.inputActive = !formOpen
            #if os(macOS)
            restoreEditedCardFocus()
            #endif
            if item != nil, phase == .question || phase == .answer {
                // Under the delete question the timer goes on (A12); under the form it waits.
                if !editingNote { timer.resume(at: uptime()) }
                activeTime.resume(at: uptime())
            }
            completeOperation()
        } catch {
            paused = true; busy = false
            fail(error); throw error
        }
    }
    /// E2: the Edit Note form opens over the presented card. Review keys and
    /// tap zones go inactive, card audio stops and the answer timer pauses.
    /// Nothing is written and nothing is rendered again.
    @discardableResult public func beginEditingNote() -> Bool {
        guard canEditNote else { return false }
        #if os(macOS)
        editedCardToRefocus = nil
        #endif
        editingNote = true; heldInput = nil
        timer.pause(at: uptime())
        surface.pair?.pauseAudio()
        (surface as? ReviewPages)?.inputActive = false
        surface.pair?.ownsKeyboardFocus = false
        return true
    }

    /// E3: after a save the side that was showing is rendered again as a new
    /// presentation, which restarts the answer timer; with nothing saved the
    /// paused timer goes on from its value and nothing is rendered. Reports
    /// held while the form was open are read now, once.
    public func endEditingNote(saved: Bool) {
        guard editingNote else { return }
        editingNote = false
        guard sessionID != nil, phase != .ended, !closingAdmission else { return }
        if !paused {
            (surface as? ReviewPages)?.inputActive = true
            if phase == .question || phase == .answer { timer.resume(at: uptime()) }
        }
        if saved {
            #if os(macOS)
            // The refresh swaps pages. Restore only its replacement after
            // success and key return, including when the save precedes resume.
            if let sessionID, let item {
                editedCardToRefocus = (sessionID, item.cardId, sideIsAnswer)
            }
            #endif
            // The same card and side, presented again from the saved note. The
            // person's own step: the answers wait for the new labels (F3).
            presentedKey = nil
            if !paused && terminalPresentation == nil && showsCard { phase = .transition }
            requestRefresh()
        } else if refreshPending {
            leaveForRefresh()
            if !busy && !paused { refresh() }
        } else { retryArrivedMedia() }
    }

    /// A notice above the card, for a change the screen reports itself.
    func showNotice(_ text: String) { notice = text }

    private func showLeechNotice(suspended: Bool, item: ReviewHeadItem, rating: ReviewRating) {
        guard !closingAdmission, phase != .ended else { return }
        notice = suspended ? ReviewLeechNotice.suspendedText : ReviewLeechNotice.tagged
        // No expiry (N16.11, replacing #166's 2 s): it lasts for the card that
        // follows, until that card is answered, acted on or undone, another
        // card is presented, or the session ends.
        let id = UUID()
        leechNoticeID = id
        leechSubject = ReviewLeechNotice(suspended: suspended, cardID: item.cardId,
                                         lapses: ReviewLeechNotice.lapses(after: rating, of: item))
        if let notice { leechAnnouncement = ReviewLeechAnnouncement(text: notice) }
        // The popover names the card: its question arrives a moment after the icon.
        leechQuestion = Task { [weak self, client] in
            guard let text = try? await client.question(cardID: item.cardId),
                  let self, self.leechNoticeID == id else { return }
            self.leechSubject?.question = text
        }
    }
    /// The leech notice's question read, for tests.
    func leechQuestionSettled() async { await leechQuestion?.value }
    /// The read itself, for a test that outlives the notice it was started for.
    var leechQuestionRead: Task<Void, Never>? { leechQuestion }
    /// N16.11: the first card presented after the leech answer keeps the notice;
    /// any other card presented after it ends it.
    private func presentedForLeechNotice(_ card: Int64) {
        guard leechNoticeID != nil else { return }
        if let leechNoticeCard { if leechNoticeCard != card { dismissLeechNotice() } }
        else { leechNoticeCard = card }
    }

    private func dismissLeechNotice() {
        if leechNoticeID != nil { notice = nil }
    }

    public func mediaUnavailable() {
        mediaArrivals = ReviewMediaArrivals()
        beginPause()
        notice = "Collection media is unavailable. Return to Home and try again."
        phase = .error
    }

    private func publishVisibleMedia() {
        // An event delivered while rendering awaits already requires a newer
        // head. Do not publish that obsolete head; the next apply covers cache hits too.
        guard sessionID != nil, phase != .ended, !refreshPending,
              let pages = surface as? ReviewPages else { return }
        setVisibleMedia(pages.visibleMediaNames)
    }
    private func setVisibleMedia(_ names: [String]) {
        guard names != visibleMediaNames else { return }
        visibleMediaNames = names
        onVisibleMediaChanged?(names)
    }
    private func clearVisibleMedia() {
        (surface as? ReviewPages)?.clearVisibleMedia()
        setVisibleMedia([])
    }

    /// Idempotent across Close, sidebar navigation, window close and app quit.
    @discardableResult public func end() async -> Bool {
        if let endTask { return await endTask.value }
        closingAdmission = true
        #if os(macOS)
        editedCardToRefocus = nil
        #endif
        dismissLeechNotice()
        deletingNote = false; deleteQuestion = nil; answeredQuestion = nil
        restorationID = nil
        startTrace?.cancel()
        beginPause()
        let task = Task { () -> Bool in
            do {
                try await pause()
                if let sessionID {
                    try await client.end(sessionID: sessionID)
                    nativeInput?.ended(coordinator: nativeCoordinator, session: sessionID)
                    self.sessionID = nil
                }
                record.endedAt = clock.now()
                try await persist()
                sessionID = nil; phase = .ended; surface.close()
                clearVisibleMedia()
                mediaArrivals = ReviewMediaArrivals()
                return true
            } catch { fail(error); return false }
        }
        endTask = task
        let result = await task.value
        if !result { endTask = nil }
        return result
    }
    public func generationEnded() {
        closingAdmission = true
        #if os(macOS)
        editedCardToRefocus = nil
        #endif
        dismissLeechNotice()
        deletingNote = false; deleteQuestion = nil; answeredQuestion = nil
        restorationID = nil
        startTrace?.cancel()
        summaryTask?.cancel()
        paused = true; deadlineTimer?.invalidate(); preload?.cancel()
        sessionID = nil; phase = .ended; surface.close()
        clearVisibleMedia()
        mediaArrivals = ReviewMediaArrivals()
    }
    private enum PersistenceFailure { case propagate, notice }

    private func persist(diagnosticAnswer: Bool = false) async throws {
        record.activeMilliseconds = activeTime.milliseconds(at: uptime(), capSeconds: UInt32.max)
        try await queuePersistence(diagnosticAnswer: diagnosticAnswer, notify: true, failure: .propagate).value
    }
    private func persistAfterPresentation(diagnosticAnswer: Bool) {
        record.activeMilliseconds = activeTime.milliseconds(at: uptime(), capSeconds: UInt32.max)
        _ = queuePersistence(diagnosticAnswer: diagnosticAnswer, notify: true, failure: .notice)
    }
    private func enqueuePersistence(diagnosticAnswer: Bool = false) {
        _ = queuePersistence(diagnosticAnswer: diagnosticAnswer, notify: false, failure: .notice)
    }
    /// Capture versions and snapshots synchronously, then write in that same order. A
    /// failed write does not prevent a later recovery snapshot from being saved.
    private func queuePersistence(diagnosticAnswer: Bool, notify: Bool,
                                  failure: PersistenceFailure) -> Task<Void, any Error> {
        let begin = version == 0
        version &+= 1
        let snapshot = record, revision = version, previous = persistence
        let store = store, saveRecord = saveRecord, recordDiagnostic = recordDiagnostic
        let next = Task { [weak self] in
            _ = await previous?.result
            do {
                if begin { try await store.begin(snapshot) }
                try await saveRecord(snapshot, revision)
                if diagnosticAnswer { recordDiagnostic(.init(component: .review, operation: .save, stage: .persistence, outcome: .succeeded)) }
                if notify { self?.onRecordChanged?(snapshot) }
            } catch {
                if diagnosticAnswer { recordDiagnostic(.init(component: .review, operation: .save, stage: .persistence, outcome: .failed, failure: .storageUnavailable)) }
                switch failure {
                case .propagate: break
                // Core has the answer; the record is presentation history, so the review goes on.
                case .notice: self?.notice = "Couldn’t save the session record. \(error)"
                }
                throw error
            }
        }
        persistence = next
        return next
    }
    func settled() async {
        while busy { let task = operation; await task?.value; if case nil = task { await Task.yield() } }
        _ = await persistence?.result
    }
    private func fail(_ error: any Error) {
        guard phase != .ended else { return }
        #if os(macOS)
        editedCardToRefocus = nil
        #endif
        startTrace?.cancel()
        presentationRevision &+= 1
        preload?.cancel()
        surface.invalidatePresentationAudio()
        presentedKey = nil
        notice = String(describing: error); phase = .error
        // A start that failed before its session opened never shows (N16.8).
        if sessionID != nil { firstPresentation() }
    }
    private func firstPresentation() {
        guard let hook = onFirstPresentation else { return }
        onFirstPresentation = nil
        hook()
    }
    public static func name(_ rating: ReviewRating) -> String {
        switch rating { case .again: "again"; case .hard: "hard"; case .good: "good"; case .easy: "easy" }
    }
}

/// One VoiceOver announcement of a leech outcome (`review/reviewer-strings#S2`, S3).
public nonisolated struct ReviewLeechAnnouncement: Equatable, Sendable {
    public let id = UUID()
    public let text: String
}

/// A leech answer's notice (`review/reviewer-strings#S3`): the answered card's
/// note was tagged, and the card suspended when its deck's leech action says so.
/// Read from the notice's text, S3's two sentences, which the answer path sets.
public nonisolated struct ReviewLeechNotice: Equatable, Sendable {
    static let tagged = "Card was a leech."
    static let suspendedText = "Card was a leech. It has been suspended."
    public let suspended: Bool
    /// The answered card, the leech: Show in Browse opens it.
    public var cardID: Int64?
    /// How many times it has been forgotten, this answer included.
    public var lapses: UInt32?
    /// Its question as one plain-text line, once read.
    public var question: String?
    public init(suspended: Bool, cardID: Int64? = nil, lapses: UInt32? = nil, question: String? = nil) {
        self.suspended = suspended; self.cardID = cardID; self.lapses = lapses; self.question = question
    }
    /// The lapse count the rating gives the card, where its next state has one.
    static func lapses(after rating: ReviewRating, of item: ReviewHeadItem) -> UInt32? {
        let next = switch rating {
        case .again: item.nextStates.again
        case .hard: item.nextStates.hard
        case .good: item.nextStates.good
        case .easy: item.nextStates.easy
        }
        return switch next.state {
        case .review(let state): state.lapses
        case .relearning(_, let review): review.lapses
        case .new, .learning, .preview: nil
        }
    }
    init?(notice: String?) {
        switch notice {
        case Self.tagged: suspended = false
        case Self.suspendedText: suspended = true
        default: return nil
        }
    }
}

/// The More menu's card actions (N20.8).
public nonisolated enum ReviewCardAction: Sendable, Hashable {
    case bury, suspend, deleteNote
}

/// Delete Note's question about a note with several cards (A6).
public nonisolated struct ReviewDeleteQuestion: Identifiable, Equatable, Sendable {
    public let id = UUID()
    let note: Int64
    public let cards: UInt64
    /// The Sort Field cell's text, whole.
    public let sortField: String
}

/// `browser/workspace` V8.2: a note's name in a delete question: its Sort
/// Field text, 40 characters and then "…"; nil when it is empty.
public nonisolated enum NoteDeleteName {
    public static func shown(_ sortField: String?) -> String? {
        guard let field = sortField?.trimmingCharacters(in: .whitespacesAndNewlines), !field.isEmpty else { return nil }
        return field.count > 40 ? String(field.prefix(40)) + "…" : field
    }
}

/// `review/reviewer-strings` S5's display names: the review's steps in
/// Apple's style ("Undo Answer", "Undo Bury Card"); any other step keeps the
/// core's name ("Undo Rename Deck").
public nonisolated enum ReviewStepNames {
    /// The core's names of the review's card actions.
    static let cardActions: Set<String> = ["Bury", "Suspend", "Delete Note"]
    public static func display(_ name: String) -> String {
        switch name {
        case "Answer Card": "Answer"
        case "Bury": "Bury Card"
        case "Suspend": "Suspend Card"
        case "Update Note": "Edit Note"
        default: name
        }
    }
}
