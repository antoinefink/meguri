import CoreBridge
import Foundation
import Synchronization

/// The caller supplies the home-deck and collection playback policy.
public nonisolated struct CardAudioPolicy: Sendable, Equatable {
    public var autoplay: Bool
    public var interrupt: Bool
    public var replayQuestion: Bool
    public init(autoplay: Bool = true, interrupt: Bool = true, replayQuestion: Bool = true) {
        self.autoplay = autoplay; self.interrupt = interrupt; self.replayQuestion = replayQuestion
    }
}

public nonisolated struct CardAudioSample: Sendable {
    public let position: TimeInterval
    public let observedAt: TimeInterval
    public init(position: TimeInterval, observedAt: TimeInterval) {
        self.position = position; self.observedAt = observedAt
    }
}

/// One play attempt's authority to submit output. Scheduling and blocking
/// revocation share a lock; Pause invalidates without waiting for that lock.
/// No asynchronous work may occur inside the scheduling closure.
public nonisolated final class CardAudioPlayPermit: Sendable {
    private enum State { case pending, revoked, submitted }
    private let state = Mutex<State>(.pending)
    private let pauseInvalidated = Atomic<Bool>(false)

    public init() {}
    public var hasSubmitted: Bool { state.withLock { $0 == .submitted } }
    public func revoke() { state.withLock { if $0 == .pending { $0 = .revoked } } }
    func invalidateForPause() { pauseInvalidated.store(true, ordering: .sequentiallyConsistent) }

    /// A false result means the backend refused scheduling, so no output exists.
    public func trySchedule(_ schedule: () throws -> Bool) throws -> Bool {
        try state.withLock { state in
            // This flag load is the scheduling claim boundary. Pause before
            // it prevents output; Pause after it crosses the physical pause
            // barrier once this synchronous native call returns.
            guard state == .pending, !pauseInvalidated.load(ordering: .sequentiallyConsistent) else { throw CancellationError() }
            // Consume even a failed attempt; retries need a fresh permit.
            state = .revoked
            let submitted = try schedule()
            if submitted { state = .submitted }
            return submitted
        }
    }
}

public protocol CardAudioClip: AnyObject {
    var duration: TimeInterval? { get }
    var seekable: Bool { get }
    var onEnd: ((Bool) -> Void)? { get set }
    func play(permit: CardAudioPlayPermit) async throws
    func pause() async
    func stop() async
    func sample() async -> CardAudioSample
    func seek(to time: TimeInterval) async throws
}
public extension CardAudioClip {
    func play() async throws { try await play(permit: CardAudioPlayPermit()) }
}
public protocol CardAudioBackend: AnyObject {
    func prepare(_ file: MediaFile) async throws -> any CardAudioClip
}
public protocol CardAudioSession: AnyObject {
    func activate(_ owner: UUID) async throws
    func release(_ owner: UUID)
    func maintainContinuity(_ owner: UUID)
    func releaseContinuity(_ owner: UUID)
}
public extension CardAudioSession {
    func maintainContinuity(_ owner: UUID) {}
    func releaseContinuity(_ owner: UUID) {}
}

public final class CardAudioController {
    public nonisolated struct Entry: Sendable, Equatable {
        public let update: CardUpdate
        public let side: CardRenderSide
        public let index: Int
        public let name: String
    }
    /// Narrow native timing observation seam. No observer means no polling.
    /// Advancement comes from the backend timeline, not the play request.
    public enum PlaybackObservation {
        case advanced(position: TimeInterval, duration: TimeInterval?, observedAt: TimeInterval)
        case completed(success: Bool, observedAt: TimeInterval)
    }
    var onPlaybackObservation: ((Entry, PlaybackObservation) -> Void)?
    private var playbackObservation: Task<Void, Never>?
    @_spi(MeguriTestHooks) public struct Readiness {
        public enum Stage: String { case idle, resolving, preparing, ready, activating, playPending, playReturned }
        public let entryPresent: Bool
        public let paused: Bool
        public let stage: Stage
        public let clipPresent: Bool
        public let loadingTaskStored: Bool
        public let loadingPending: Bool
        public let observerRegistered: Bool
        public let observerTaskStored: Bool
        public let transportOwnerCurrent: Bool
        public let playingIntent: Bool
        public let returnedSamples: Int
        public let lastFinitePosition: TimeInterval?
        /// Logical manual replay requests, independent of an audio device.
        public let replayRequests: UInt64
        public let replaySides: [CardRenderSide]
    }
    private var replayRequests: UInt64 = 0
    private var replaySides: [CardRenderSide] = []
    private var readinessStage: Readiness.Stage = .idle
    private var readinessLoadingPending = false
    private var readinessReturnedSamples = 0
    private var readinessLastFinitePosition: TimeInterval?
    // Backing facts are recorded only while the existing observation hook is installed.
    var nativeReviewReadiness: Readiness {
        let native = transport.readiness(serial: generation)
        return Readiness(entryPresent: current != nil, paused: paused,
            stage: native.stage ?? readinessStage, clipPresent: clip != nil,
            loadingTaskStored: loading != nil, loadingPending: readinessLoadingPending,
            observerRegistered: onPlaybackObservation != nil, observerTaskStored: playbackObservation != nil,
            transportOwnerCurrent: native.ownerCurrent, playingIntent: native.playingIntent,
            returnedSamples: readinessReturnedSamples, lastFinitePosition: readinessLastFinitePosition,
            replayRequests: replayRequests, replaySides: replaySides)
    }
    private func resetReadiness() {
        readinessStage = .idle; readinessLoadingPending = false
        readinessReturnedSamples = 0; readinessLastFinitePosition = nil
    }
    public private(set) var current: Entry?
    public private(set) var paused = false
    private let resolver: MediaPathResolver
    private let backend: any CardAudioBackend
    private let diagnostics: CardDiagnostics
    private let transport: AudioTransport
    // The task owns transport resources only; it never retains this controller.
    private var drainTask: Task<Void, Never>?
    private var callbackGeneration: UInt64 = 0
    private var queue: [Entry] = []
    private var clip: (any CardAudioClip)?
    private var loading: Task<Void, Never>?
    // Prepare at most one waiting clip; question and answer preparation remain separate.
    // It belongs to the current waiting queue and never starts itself early.
    private var nextLoad: Task<Void, Never>?
    private var nextClip: (Entry, any CardAudioClip)?
    private var nextSerial: UInt64 = 0
    private var preloads: [CardUpdate: Task<Void, Never>] = [:]
    private var prepared: [CardUpdate: (Entry, any CardAudioClip, autoplay: Bool)] = [:]
    private var preloadSerials: [CardUpdate: UInt64] = [:]
    private var preparationOrder: [CardUpdate] = []
    private var generation: UInt64 = 0
    private var preloadGeneration: UInt64 = 0
    private var seekGeneration: UInt64 = 0
    private var presentation: CardUpdate?
    private var lastTransition: CardUpdate?
    private var closed = false
    private let session: any CardAudioSession
    private let continuityOwner = UUID()
    private var reviewAdmitted = false
    private var continuityAllowed = false
    private var audioRevision: UInt64 = 0
    public var audioIntent: UInt64 { audioRevision }
    public func allowsAudio(_ intent: UInt64) -> Bool { !closed && intent == audioRevision }
    private var sessionObserver: UUID?

    public init(resolver: MediaPathResolver, backend: any CardAudioBackend = AVQueuePlayback(),
                session: any CardAudioSession = AudioSessionCoordinator.shared, diagnostics: CardDiagnostics = CardDiagnostics()) {
        self.resolver = resolver; self.backend = backend; self.diagnostics = diagnostics; self.session = session
        transport = AudioTransport(session: session)
        transport.onStopped = { [weak self] in self?.advance() }
        transport.onStarted = { [weak self] clip, entry, serial in
            guard let self, self.generation == serial, self.clip === clip, !self.paused, !self.closed else { return }
            self.observePlayback(clip, entry: entry, serial: serial)
            self.prepareNext()
        }
        transport.onFailure = { [weak self] serial, sessionFailure in
            guard let self, self.generation == serial, let entry = self.current, !self.closed else { return }
            if sessionFailure {
                self.diagnostics.record("audioSession", update: self.diagnosticUpdate(entry), name: entry.name, index: entry.index)
            }
            if self.paused {
                // A genuine play failure has already stopped the native owner.
                // Retire it without carrying the disconnected queue forward.
                self.cancelNext()
                self.queue.removeAll()
            }
            self.complete(serial, success: false, reportFailure: !sessionFailure)
        }
        transport.onSeekEnd = { [weak self] serial in self?.complete(serial, success: true) }
        if let coordinator = session as? AudioSessionCoordinator {
            sessionObserver = coordinator.observe { [weak self] event in self?.sessionEvent(event) }
        }
    }
    isolated deinit { close() }

    /// Only the actual native review surface admits continuity. In particular,
    /// preparing the deck list's first card and preview playback never admit it.
    public func admitReview(update: CardUpdate? = nil, intent: UInt64? = nil) {
        guard !closed, intent.map(allowsAudio) ?? true else { return }
        reviewAdmitted = true; continuityAllowed = true
        if let update, prepared[update]?.autoplay == true { maintainContinuity() }
    }
    private func maintainContinuity() {
        if reviewAdmitted && continuityAllowed && !closed { session.maintainContinuity(continuityOwner) }
    }

    private func entries(_ payload: CardPayload, update: CardUpdate, side: CardRenderSide) -> [Entry] {
        payload.audio(on: side).enumerated().compactMap { index, audio in
            guard case .sound(let name) = audio else { return nil }
            return Entry(update: update, side: side, index: index, name: name)
        }
    }

    /// Departure can precede a slow prepare. A presentation of the same
    /// transition never resets its surviving old clip twice.
    public func beginTransition(to update: CardUpdate, policy: CardAudioPolicy) {
        guard !closed, lastTransition != update else { return }
        lastTransition = update
        cancelNext()
        queue.removeAll()
        if policy.interrupt || clip == nil { replace(keepPreload: true) }
    }
    public func present(payload: CardPayload, update: CardUpdate, intent: UInt64? = nil) {
        guard !closed, intent.map(allowsAudio) ?? true, presentation != update else { return }
        beginTransition(to: update, policy: payload.audioPolicy)
        presentation = update
        continuityAllowed = true
        queue = payload.audioPolicy.autoplay ? entries(payload, update: update, side: update.side) : []
        advance()
        if clip != nil { prepareNext() }
    }

    public func replay(payload: CardPayload, update: CardUpdate) {
        guard !closed else { return }
        replace()
        continuityAllowed = true
        if update.side == .answer, payload.audioPolicy.replayQuestion {
            queue = entries(payload, update: update, side: .question) + entries(payload, update: update, side: .answer)
        } else { queue = entries(payload, update: update, side: update.side) }
        replayRequests &+= 1
        replaySides = queue.map(\.side)
        advance()
    }

    public func playEntry(payload: CardPayload, update: CardUpdate, side: CardRenderSide, index: Int) {
        guard !closed, payload.audio(on: side).indices.contains(index) else { return }
        replace()
        continuityAllowed = true
        if case .sound(let name) = payload.audio(on: side)[index] { queue = [Entry(update: update, side: side, index: index, name: name)] }
        advance()
    }

    @discardableResult public func prepare(payload: CardPayload, update: CardUpdate, intent: UInt64? = nil) -> Task<Void, Never>? {
        cancelPreparation(update)
        let intent = intent ?? audioIntent
        guard allowsAudio(intent) else { return nil }
        while preparationOrder.count >= 2 { cancelPreparation(preparationOrder[0]) }
        preparationOrder.append(update)
        preloadGeneration += 1
        let serial = preloadGeneration
        preloadSerials[update] = serial
        let entries = self.entries(payload, update: update, side: update.side)
        let autoplay = payload.audioPolicy.autoplay
        let resolver = self.resolver, backend = self.backend
        let task = Task { [weak self] in
            for entry in entries {
                do {
                    try Task.checkCancellation()
                    let file = try await resolver.openAudioName(entry.name)
                    let clip = try await Self.prepareFile(file, backend: backend)
                    guard let self, !Task.isCancelled, self.preloadSerials[update] == serial, self.allowsAudio(intent) else { await clip.stop(); return }
                    self.prepared[update] = (entry, clip, autoplay: autoplay)
                    if autoplay { self.maintainContinuity() }
                    return
                } catch {
                    guard !Task.isCancelled else { return }
                    self?.diagnose(error, entry: entry)
                }
            }
        }
        preloads[update] = task
        return task
    }
    func preparationTask(for update: CardUpdate) -> Task<Void, Never>? { preloads[update] }

    public func cancelPreparation(_ update: CardUpdate) {
        preloadSerials[update] = nil
        preloads.removeValue(forKey: update)?.cancel()
        if let clip = prepared.removeValue(forKey: update)?.1 { closePreparedClip(clip) }
        preparationOrder.removeAll { $0 == update }
    }

    private func advance() {
        guard !closed, current == nil, transport.isEmpty else { return }
        guard !queue.isEmpty else { transport.releaseIfIdle(); return }
        // A lookahead already resolving/decoding this exact queue completes
        // advance itself; never cancel it and reopen the same missing file.
        guard nextLoad == nil else { return }
        let entry = queue.removeFirst()
        current = entry
        generation += 1
        resetReadiness()
        let serial = generation
        if let ready = nextClip, ready.0 == entry {
            nextClip = nil
            start(ready.1, entry: entry, serial: serial)
            return
        }
        if let ready = takePreparation(for: entry) {
            start(ready, entry: entry, serial: serial)
            return
        }
        cancelPreparation(entry.update)
        let resolver = self.resolver, backend = self.backend
        if onPlaybackObservation != nil {
            readinessStage = .resolving; readinessLoadingPending = true
        }
        loading = Task { [weak self] in
            defer {
                if self?.generation == serial { self?.readinessLoadingPending = false }
            }
            do {
                try Task.checkCancellation()
                let file = try await resolver.openAudioName(entry.name)
                if self?.generation == serial, self?.onPlaybackObservation != nil {
                    self?.readinessStage = .preparing
                }
                let clip = try await Self.prepareFile(file, backend: backend)
                guard let self, !Task.isCancelled, self.generation == serial, !self.closed else { await clip.stop(); return }
                self.start(clip, entry: entry, serial: serial)
            } catch {
                guard let self, !Task.isCancelled, self.generation == serial else { return }
                self.diagnose(error, entry: entry)
                self.complete(serial, success: false, reportFailure: false)
            }
        }
    }

    private func takePreparation(for entry: Entry) -> (any CardAudioClip)? {
        guard let ready = prepared[entry.update], ready.0 == entry else { return nil }
        prepared[entry.update] = nil
        preloadSerials[entry.update] = nil
        preloads[entry.update] = nil
        preparationOrder.removeAll { $0 == entry.update }
        return ready.1
    }

    private func cancelNext() {
        nextSerial += 1
        nextLoad?.cancel(); nextLoad = nil
        if let clip = nextClip?.1 { closePreparedClip(clip) }
        nextClip = nil
    }

    private func prepareNext() {
        guard !closed, nextLoad == nil, nextClip == nil, let first = queue.first else { return }
        if let ready = takePreparation(for: first) {
            nextClip = (first, ready)
            return
        }
        nextSerial += 1
        let serial = nextSerial, entries = queue
        let resolver = self.resolver, backend = self.backend
        nextLoad = Task { [weak self] in
            for entry in entries {
                do {
                    try Task.checkCancellation()
                    let file = try await resolver.openAudioName(entry.name)
                    let clip = try await Self.prepareFile(file, backend: backend)
                    guard let self, !Task.isCancelled, self.nextSerial == serial, !self.closed,
                          self.queue.first == entry else { await clip.stop(); return }
                    self.nextClip = (entry, clip)
                    self.nextLoad = nil
                    self.advance()
                    return
                } catch {
                    guard let self, !Task.isCancelled, self.nextSerial == serial, !self.closed,
                          self.queue.first == entry else { return }
                    self.diagnose(error, entry: entry)
                    self.queue.removeFirst()
                }
            }
            guard let self, self.nextSerial == serial, !Task.isCancelled else { return }
            self.nextLoad = nil
            self.advance()
        }
    }

    private func start(_ clip: any CardAudioClip, entry: Entry, serial: UInt64) {
        self.clip = clip
        maintainContinuity()
        if onPlaybackObservation != nil { readinessStage = .ready }
        armCompletion(clip, serial: serial)
        transport.install(clip, entry: entry, serial: serial, paused: paused,
                          diagnosticEnabled: onPlaybackObservation != nil)
        drain()
    }
    private func armCompletion(_ clip: any CardAudioClip, serial: UInt64) {
        let callback = callbackGeneration
        clip.onEnd = { [weak self, weak clip] success in
            guard let self, let clip, self.clip === clip, self.callbackGeneration == callback, !self.paused, !self.closed else { return }
            self.complete(serial, success: success)
        }
    }
    private func drain() {
        if let task = transport.run() { drainTask = task }
    }
    /// Await physical effects when an async caller needs their completion.
    /// Public transport intents themselves remain synchronous and coalesced.
    func transportSettled() async { await drainTask?.value }
    private static func prepareFile(_ file: MediaFile, backend: any CardAudioBackend) async throws -> any CardAudioClip {
        do {
            try Task.checkCancellation()
            return try await backend.prepare(file)
        } catch {
            await file.close()
            throw error
        }
    }
    private func closePreparedClip(_ clip: any CardAudioClip) {
        clip.onEnd = nil
        // A prepared clip was never activated/played. Its one cleanup task
        // owns only that bounded preparation resource, never this controller.
        Task { await clip.stop() }
    }
    private func observePlayback(_ clip: any CardAudioClip, entry: Entry, serial: UInt64) {
        playbackObservation?.cancel()
        readinessReturnedSamples = 0; readinessLastFinitePosition = nil
        guard onPlaybackObservation != nil else { return }
        playbackObservation = Task { [weak self, weak clip] in
            var previous: TimeInterval = 0
            while !Task.isCancelled {
                guard let clip else { return }
                guard self?.generation == serial, self?.clip === clip, self?.paused == false else { return }
                let sample = await clip.sample()
                guard !Task.isCancelled, self?.generation == serial, self?.clip === clip,
                      self?.paused == false, self?.closed == false else { return }
                let position = sample.position
                if self?.onPlaybackObservation != nil {
                    self?.readinessReturnedSamples = min((self?.readinessReturnedSamples ?? 0) + 1, 9_999)
                    if position.isFinite { self?.readinessLastFinitePosition = min(max(position, 0), 600) }
                }
                if position.isFinite, position > previous {
                    previous = position
                    self?.onPlaybackObservation?(entry, .advanced(position: position, duration: clip.duration,
                                                                  observedAt: sample.observedAt))
                }
                do { try await Task.sleep(for: .milliseconds(5)) } catch { return }
            }
        }
    }

    private func complete(_ serial: UInt64, success: Bool, reportFailure: Bool = true) {
        guard generation == serial, let entry = current else { return }
        playbackObservation?.cancel(); playbackObservation = nil
        if clip != nil { onPlaybackObservation?(entry, .completed(success: success, observedAt: ProcessInfo.processInfo.systemUptime)) }
        generation += 1; seekGeneration += 1; callbackGeneration += 1
        resetReadiness()
        if !success && reportFailure { diagnostics.record("audioDecode", update: diagnosticUpdate(entry), name: entry.name, index: entry.index) }
        clip?.onEnd = nil; clip = nil
        current = nil; paused = paused && !queue.isEmpty
        // Continue with the same lease only after the physical stop barrier.
        transport.stop(keepSession: !paused && !queue.isEmpty)
        drain()
        advance()
    }
    private func diagnose(_ error: any Error, entry: Entry) {
        let kind = error is MediaPathResolver.Failure ? "missingAudio" : error is AVQueuePlayback.Failure ? "audioUnsupported" : "audioDecode"
        diagnostics.record(kind, update: diagnosticUpdate(entry), name: entry.name, index: entry.index)
    }
    private func diagnosticUpdate(_ entry: Entry) -> CardUpdate {
        CardUpdate(card: entry.update.card, generation: entry.update.generation, side: entry.side)
    }

    public func pause() {
        guard current != nil else { return }
        paused = true; callbackGeneration += 1
        clip?.onEnd = nil
        playbackObservation?.cancel(); playbackObservation = nil
        transport.pause()
        drain()
    }
    public func sessionEvent(_ event: AudioSessionCoordinator.Event) {
        switch event {
        case .stop: stop()
        case .pause:
            transport.revokePendingOutput()
            audioRevision += 1
            continuityAllowed = false
            session.releaseContinuity(continuityOwner)
            // Preserve only the current word actually submitted to the backend.
            // Pending activation/decode belongs to the disconnected route.
            if let clip, current != nil, transport.canPreserve(clip, serial: generation) {
                cancelPreload()
                pause()
            } else { replace() }
        case .available: break // Explicit user play is required.
        }
    }
    public func resume() {
        guard paused, current != nil else { return }
        paused = false
        continuityAllowed = true
        if let clip {
            maintainContinuity()
            armCompletion(clip, serial: generation)
            transport.resume()
            drain()
        }
    }
    public func seek(by seconds: TimeInterval) async { await requestSeek(by: seconds)?.value }
    @discardableResult func requestSeek(by seconds: TimeInterval) -> Task<Void, Never>? {
        guard let clip, clip.seekable, seconds.isFinite,
              let duration = clip.duration, duration.isFinite, duration >= 0 else { return nil }
        seekGeneration += 1
        transport.seek(by: seconds, revision: seekGeneration)
        drain()
        return drainTask
    }

    private func replace(keepPreload: Bool = false) {
        playbackObservation?.cancel(); playbackObservation = nil
        cancelNext()
        if !keepPreload { cancelPreload() }
        generation += 1; seekGeneration += 1; callbackGeneration += 1
        resetReadiness()
        loading?.cancel(); loading = nil
        clip?.onEnd = nil; clip = nil
        current = nil; paused = false; queue.removeAll()
        transport.stop(keepSession: false)
        drain()
    }
    private func cancelPreload() {
        for update in preparationOrder { cancelPreparation(update) }
    }
    public func stop() {
        audioRevision += 1
        continuityAllowed = false
        session.releaseContinuity(continuityOwner)
        replace()
    }
    public func close() {
        guard !closed else { return }
        closed = true; stop()
        onPlaybackObservation = nil
        if let sessionObserver, let coordinator = session as? AudioSessionCoordinator {
            coordinator.removeObserver(sessionObserver)
        }
        sessionObserver = nil
    }
}

/// One physical clip, one drain, one latest seek. The drain task retains this
/// resource state. Its callbacks use weak references to the controller.
private final class AudioTransport {
    private enum Intent { case playing, paused, stopped }
    private final class OwnedClip {
        let clip: any CardAudioClip
        let entry: CardAudioController.Entry
        let serial: UInt64
        var intent: Intent
        var playing = false
        var hasStarted = false
        var playPermit: CardAudioPlayPermit?
        var readinessStage: CardAudioController.Readiness.Stage?
        var pauseRequired = false
        var keepSession = false
        var seek: (seconds: TimeInterval, revision: UInt64)?
        var seekRevision: UInt64 = 0
        init(_ clip: any CardAudioClip, entry: CardAudioController.Entry, serial: UInt64, paused: Bool) {
            self.clip = clip; self.entry = entry; self.serial = serial
            intent = paused ? .paused : .playing
        }
    }
    private let session: any CardAudioSession
    private var lease: UUID?
    private var owned: OwnedClip?
    private var running = false
    private var playAttempt: Task<Void, Error>?
    // Submission is published inside the scheduling lock, before the async
    // play return reaches MainActor. Entering play alone proves nothing.
    private var hasSubmittedOutput: Bool { owned.map { $0.hasStarted || $0.playPermit?.hasSubmitted == true } == true }
    var isEmpty: Bool { owned == nil }
    func canPreserve(_ clip: any CardAudioClip, serial: UInt64) -> Bool {
        guard let owned else { return false }
        return owned.clip === clip && owned.serial == serial && owned.intent != .stopped && hasSubmittedOutput
    }
    var onStopped: (() -> Void)?
    var onStarted: (((any CardAudioClip), CardAudioController.Entry, UInt64) -> Void)?
    var onFailure: ((UInt64, Bool) -> Void)?
    var onSeekEnd: ((UInt64) -> Void)?
    init(session: any CardAudioSession) { self.session = session }

    func readiness(serial: UInt64) -> (stage: CardAudioController.Readiness.Stage?, ownerCurrent: Bool, playingIntent: Bool) {
        guard let owned, owned.serial == serial else { return (nil, false, false) }
        return (owned.readinessStage, true, owned.intent == .playing)
    }
    func install(_ clip: any CardAudioClip, entry: CardAudioController.Entry, serial: UInt64, paused: Bool,
                 diagnosticEnabled: Bool) {
        precondition(owned == nil)
        owned = OwnedClip(clip, entry: entry, serial: serial, paused: paused)
        if diagnosticEnabled { owned?.readinessStage = .ready }
    }
    func pause() {
        guard let owned, owned.intent != .stopped else { return }
        owned.intent = .paused
        owned.playPermit?.invalidateForPause()
        playAttempt?.cancel()
        // Even a following resume must cross this barrier after a held play.
        owned.pauseRequired = true
    }
    func resume() {
        guard let owned, owned.intent != .stopped else { return }
        owned.intent = .playing
    }
    func seek(by seconds: TimeInterval, revision: UInt64) {
        guard let owned, owned.intent != .stopped else { return }
        owned.seekRevision = revision
        owned.seek = (seconds, revision)
    }
    func stop(keepSession: Bool) {
        guard let owned else { if !keepSession { releaseIfIdle() }; return }
        owned.intent = .stopped
        owned.playPermit?.revoke()
        playAttempt?.cancel()
        owned.keepSession = keepSession
        owned.seek = nil
        owned.clip.onEnd = nil
    }
    func revokePendingOutput() {
        owned?.playPermit?.revoke()
        playAttempt?.cancel()
        if !hasSubmittedOutput { release() }
    }
    func releaseIfIdle() {
        guard owned == nil else { return }
        release()
    }
    private func release() {
        if let lease { self.lease = nil; session.release(lease) }
    }
    func run() -> Task<Void, Never>? {
        guard !running, owned != nil else { return nil }
        running = true
        // Only the controller stores the task, so close/deinit can release its
        // controller while the task finishes a held native stop and file close.
        return Task { await self.drain() }
    }
    private func drain() async {
        defer { running = false }
        while let item = owned {
            if item.intent == .stopped {
                await item.clip.stop()
                owned = nil
                if !item.keepSession { release() }
                onStopped?()
                // onStopped may synchronously install the next prepared clip.
                continue
            }
            if item.pauseRequired || (item.intent == .paused && item.playing) {
                item.pauseRequired = false
                await item.clip.pause()
                item.playing = false
                release()
                continue
            }
            // A paused activation that never played still relinquishes its lease.
            if item.intent == .paused { release() }
            if let seek = item.seek {
                item.seek = nil
                let sample = await item.clip.sample()
                guard item.intent != .stopped else { continue }
                if item.pauseRequired {
                    if item.seekRevision == seek.revision { item.seek = seek }
                    continue
                }
                guard item.seekRevision == seek.revision, sample.position.isFinite,
                      let duration = item.clip.duration, duration.isFinite, duration >= 0 else { continue }
                let target = min(duration, max(0, sample.position + seek.seconds))
                do { try await item.clip.seek(to: target) } catch { continue }
                guard item.intent != .stopped, item.seekRevision == seek.revision else { continue }
                if target == duration { onSeekEnd?(item.serial) }
                continue
            }
            guard item.intent == .playing, !item.playing else { return }
            if lease == nil {
                let owner = UUID()
                lease = owner
                if item.readinessStage != nil { item.readinessStage = .activating }
                do { try await session.activate(owner) }
                catch {
                    release()
                    if item.intent == .playing { onFailure?(item.serial, true) }
                    continue
                }
                // Re-evaluate pause/stop/seek intent after activation.
                continue
            }
            if item.readinessStage != nil { item.readinessStage = .playPending }
            let permit = CardAudioPlayPermit()
            item.playPermit = permit
            let attempt = Task { @MainActor in
                try Task.checkCancellation()
                guard item.intent == .playing, !item.pauseRequired else { throw CancellationError() }
                try await item.clip.play(permit: permit)
                // Publish before this attempt finishes, without a parent-task hop.
                // Cancellation can arrive after native scheduling succeeded.
                item.playing = true; item.hasStarted = true
                if item.readinessStage != nil { item.readinessStage = .playReturned }
            }
            playAttempt = attempt
            do {
                try await attempt.value
                if item.intent == .playing, !item.pauseRequired {
                    onStarted?(item.clip, item.entry, item.serial)
                }
            } catch is CancellationError {
                // A revoked/cancelled attempt leaves previously submitted audio
                // safe to pause and explicitly resume.
            } catch {
                // Cancellation can race an ordinary native scheduling failure.
                // That failure stops the backend, even if this clip played before.
                if item.intent != .stopped { onFailure?(item.serial, false) }
            }
            playAttempt = nil
        }
    }
}
