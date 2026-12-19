#if os(macOS)
@testable import CardRendering
import AVFoundation
import CoreAudio
import CoreBridge
import Dispatch
import Foundation
import Synchronization
import Testing

@Suite struct MacAudioOutputMonitorTests {
    final class Routes {
        struct Registration {
            let object: AudioObjectID
            let selector: AudioObjectPropertySelector
            let changed: MacAudioOutputMonitor.Change
        }
        var current: MacAudioOutputDevice? = Routes.device()
        var registrations: [UUID: Registration] = [:]
        var removed: [Registration] = []
        var reject: AudioObjectPropertySelector?
        var onListen: ((AudioObjectID, AudioObjectPropertySelector) -> Void)?

        static func device(id: AudioObjectID = 10, uid: String? = "headset-A",
                           transport: UInt32? = kAudioDeviceTransportTypeBluetooth, alive: Bool = true) -> MacAudioOutputDevice {
            MacAudioOutputDevice(id: id, uid: uid, transport: transport, alive: alive)
        }
        func listen(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector,
                    _ changed: @escaping MacAudioOutputMonitor.Change) -> (() -> Void)? {
            guard selector != reject else { return nil }
            let token = UUID()
            registrations[token] = Registration(object: object, selector: selector, changed: changed)
            onListen?(object, selector)
            return { [weak self] in
                if let registration = self?.registrations.removeValue(forKey: token) { self?.removed.append(registration) }
            }
        }
        func monitor() -> MacAudioOutputMonitor {
            MacAudioOutputMonitor(read: { self.current }, listen: listen)
        }
        func notify(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector) {
            for entry in Array(registrations.values) where entry.object == object && entry.selector == selector {
                entry.changed()
            }
        }
        func select(_ device: MacAudioOutputDevice?) {
            current = device
            notify(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyDefaultOutputDevice)
        }
    }

    private nonisolated final class Output: Sendable {
        nonisolated struct State: Sendable {
            var operations: [SessionHardware.Operation] = []
            var rendering = false
        }
        let state = Mutex(State())
        func perform(_ operation: SessionHardware.Operation) {
            state.withLock {
                $0.operations.append(operation)
                if operation == .startSilence { $0.rendering = true }
                if operation == .stopSilence { $0.rendering = false }
            }
        }
        var operations: [SessionHardware.Operation] { state.withLock { $0.operations } }
        var rendering: Bool { state.withLock { $0.rendering } }
    }

    private func session(_ monitor: MacAudioOutputMonitor, _ output: Output,
                         notifications: NotificationCenter = NotificationCenter()) -> AudioSessionCoordinator {
        let hardware = SessionHardware(perform: output.perform, isRendering: { output.rendering })
        let session = AudioSessionCoordinator(hardware: hardware, continuityEligible: { monitor.isCurrentBluetoothOutput },
                                              routeIdentity: { monitor.bluetoothIdentity }, notifications: notifications)
        session.observeMacOutput(monitor)
        return session
    }

    @Test(arguments: [kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE,
                      kAudioDeviceTransportTypeBuiltIn, kAudioDeviceTransportTypeUSB,
                      kAudioDeviceTransportTypeAirPlay, kAudioDeviceTransportTypeAggregate])
    func onlyActualBluetoothMediaDefaultIsEligible(_ transport: UInt32) async {
        let routes = Routes(), output = Output(), keeper = UUID()
        routes.current = Routes.device(transport: transport)
        let monitor = routes.monitor(), session = session(monitor, output)
        let eligible = transport == kAudioDeviceTransportTypeBluetooth || transport == kAudioDeviceTransportTypeBluetoothLE
        session.maintainContinuity(keeper)
        await session.hardwareSettled()
        #expect((monitor.bluetoothIdentity != nil) == eligible)
        #expect(output.operations.contains(.startSilence) == eligible)
        // Never observe the inventory, input device or system-alert default.
        #expect(routes.registrations.count == 4)
        #expect(routes.registrations.values.filter { $0.object == kAudioObjectSystemObject }.map(\.selector)
                == [kAudioHardwarePropertyDefaultOutputDevice])
        session.releaseContinuity(keeper)
        await session.hardwareSettled()
    }

    @Test func missingDeadOrUnobservableDefaultCannotStartContinuity() async {
        let routes = Routes(), output = Output(), keeper = UUID()
        let monitor = routes.monitor(), session = session(monitor, output)
        for device in [nil, Routes.device(uid: nil), Routes.device(uid: ""),
                       Routes.device(transport: nil), Routes.device(alive: false)] {
            routes.select(device)
            session.maintainContinuity(keeper)
            await session.hardwareSettled()
            #expect(monitor.bluetoothIdentity == nil && output.operations.isEmpty)
        }
        routes.reject = kAudioDevicePropertyDeviceIsAlive
        routes.select(Routes.device(id: 20))
        session.maintainContinuity(keeper)
        await session.hardwareSettled()
        #expect(monitor.bluetoothIdentity == nil && output.operations.isEmpty)
        monitor.stop()
        routes.reject = kAudioHardwarePropertyDefaultOutputDevice
        session.observeMacOutput(monitor)
        session.maintainContinuity(keeper)
        await session.hardwareSettled()
        #expect(monitor.bluetoothIdentity == nil && output.operations.isEmpty)
        #expect(routes.registrations.isEmpty)
    }

    @Test(arguments: [false, true])
    func defaultChangingWhileBindingIsIneligible(_ replacing: Bool) {
        let routes = Routes(), monitor = routes.monitor()
        routes.onListen = { [weak routes] object, selector in
            if object == 10 && selector == kAudioDevicePropertyDeviceUID {
                routes?.current = replacing ? Routes.device(id: 20) : Routes.device(alive: false)
            }
        }
        monitor.start { _ in Issue.record("Binding an initially ineligible route must not report a loss") }
        defer { monitor.stop() }
        #expect(monitor.bluetoothIdentity == nil)
        #expect(routes.registrations.count == 4)
    }

    @Test func stableUIDSurvivesObjectReplacementAndListenersAreBalanced() throws {
        let routes = Routes(), monitor = routes.monitor()
        var losses: [String] = []
        monitor.start { losses.append($0) }
        let identity = try #require(monitor.bluetoothIdentity)
        #expect(routes.registrations.count == 4)
        routes.select(Routes.device(id: 20)) // CoreAudio object changed, same physical route.
        #expect(monitor.bluetoothIdentity == identity && losses.isEmpty)
        #expect(routes.registrations.count == 4 && routes.removed.count == 3)
        #expect(!routes.registrations.values.contains { $0.object == 10 })
        for old in routes.removed { old.changed() } // Queued callbacks read current facts.
        #expect(losses.isEmpty && routes.registrations.count == 4)
        routes.current = Routes.device(id: 20, alive: false)
        routes.notify(20, kAudioDevicePropertyDeviceIsAlive)
        #expect(losses == [identity])
        let queued = Array(routes.registrations.values)
        monitor.stop()
        monitor.stop()
        #expect(routes.registrations.isEmpty && routes.removed.count == 7)
        routes.current = Routes.device(uid: "headset-B")
        for callback in queued { callback.changed() }
        #expect(losses.count == 1 && routes.registrations.isEmpty && monitor.bluetoothIdentity == nil)
    }

    @Test func coordinatorDestructionRemovesListenersEvenWhenMonitorIsRetained() {
        let routes = Routes(), monitor = routes.monitor(), output = Output()
        var coordinator: AudioSessionCoordinator? = session(monitor, output)
        weak let weakCoordinator = coordinator
        #expect(routes.registrations.count == 4)
        coordinator = nil
        #expect(weakCoordinator == nil && routes.registrations.isEmpty)
        routes.select(Routes.device(uid: "headset-B"))
        #expect(monitor.bluetoothIdentity == nil)
    }

    @Test func sameUIDRebindBeforeNotificationAllowsContinuity() async {
        let routes = Routes(), monitor = routes.monitor(), output = Output(), keeper = UUID()
        let session = session(monitor, output)
        var events: [AudioSessionCoordinator.Event] = []
        let observer = session.observe { events.append($0) }
        defer { session.removeObserver(observer) }
        routes.current = Routes.device(id: 20)
        session.maintainContinuity(keeper)
        await session.hardwareSettled()
        #expect(output.operations.last == .startSilence && events.isEmpty)
        let started = output.operations
        routes.select(routes.current)
        await session.hardwareSettled()
        #expect(output.operations == started && events.isEmpty)
        #expect(!routes.registrations.values.contains { $0.object == 10 })
        session.releaseContinuity(keeper)
        await session.hardwareSettled()
    }

    @Test func differentUIDBeforeNotificationPreventsContinuity() async {
        let routes = Routes(), monitor = routes.monitor(), output = Output(), keeper = UUID(), word = UUID()
        let session = session(monitor, output)
        var events: [AudioSessionCoordinator.Event] = []
        let observer = session.observe { events.append($0) }
        defer { session.removeObserver(observer) }
        routes.current = Routes.device(id: 20, uid: "headset-B")
        session.maintainContinuity(keeper)
        #expect(events.isEmpty)
        await session.hardwareSettled()
        #expect(output.operations.isEmpty && events.isEmpty)
        await #expect(throws: CancellationError.self) { try await session.activate(word) }
        await session.hardwareSettled()
        #expect(events == [.pause])
    }

    @Test func configurationBeforeStableRebindRepairsButReplacementAndReturnCannotRestart() async throws {
        let routes = Routes(), monitor = routes.monitor(), output = Output(), keeper = UUID()
        let notifications = NotificationCenter()
        let session = session(monitor, output, notifications: notifications), engine = NSObject()
        var events: [AudioSessionCoordinator.Event] = []
        let observer = session.observe { events.append($0) }
        defer { session.removeObserver(observer) }
        session.maintainContinuity(keeper)
        await session.hardwareSettled()
        let initial = output.operations
        routes.select(Routes.device())
        session.configurationChanged(engine: ObjectIdentifier(engine))
        await session.hardwareSettled()
        #expect(events.isEmpty && output.operations == initial)
        output.state.withLock { $0.rendering = false }
        // The engine notification can precede CoreAudio's default notification.
        routes.current = Routes.device(id: 20)
        session.configurationChanged(engine: ObjectIdentifier(engine))
        await session.hardwareSettled()
        #expect(output.operations == initial + [.stopSilence, .startSilence])
        #expect(!routes.registrations.values.contains { $0.object == 10 })
        routes.select(routes.current)
        await session.hardwareSettled()
        #expect(events.isEmpty && output.operations == initial + [.stopSilence, .startSilence])
        routes.select(Routes.device(id: 20, uid: "headset-B"))
        await session.hardwareSettled()
        let stopped = output.operations
        #expect(events == [.pause] && stopped.suffix(2) == [.stopSilence, .deactivate])
        routes.select(Routes.device())
        session.configurationChanged(engine: ObjectIdentifier(engine))
        session.emit(.available)
        await session.hardwareSettled()
        #expect(output.operations == stopped)
        session.maintainContinuity(keeper) // A fresh admitted event may start a new lifetime.
        await session.hardwareSettled()
        #expect(output.operations.last == .startSilence)
        session.releaseContinuity(keeper)
        await session.hardwareSettled()
        withExtendedLifetime(engine) {}
    }

    @Test(arguments: [false, true])
    func defaultChangedBeforeActivationRevokesWordBeforeRegistration(_ keepContinuity: Bool) async throws {
        let routes = Routes(), monitor = routes.monitor(), output = Output(), keeper = UUID(), word = UUID()
        let session = session(monitor, output)
        var events: [AudioSessionCoordinator.Event] = []
        let observer = session.observe { events.append($0) }
        defer { session.removeObserver(observer) }
        routes.current = Routes.device(id: 20, transport: kAudioDeviceTransportTypeBuiltIn)
        if keepContinuity {
            // This call must not synchronously reenter a controller installing a clip.
            session.maintainContinuity(keeper)
            #expect(events.isEmpty)
        }
        await session.hardwareSettled()
        #expect(output.operations.isEmpty && events.isEmpty)
        #expect(monitor.bluetoothIdentity != nil) // Admission did not refresh or revoke pending work.
        await #expect(throws: CancellationError.self) { try await session.activate(word) }
        await session.hardwareSettled()
        #expect(events == [.pause])
        #expect(!output.operations.contains(.category(ducking: true)))
        #expect(monitor.bluetoothIdentity == nil)

        // Explicit fresh playback still works on the speaker. The late route
        // notification must not pause it a second time.
        try await session.activate(word)
        let playing = output.operations
        routes.select(routes.current)
        await session.hardwareSettled()
        #expect(events == [.pause] && output.operations == playing)
        session.release(word)
        await session.hardwareSettled()
        #expect(output.operations.last == .deactivate)
    }

    @Test(arguments: [false, true])
    func defaultReplacementDuringActivationRefusesPendingWord(_ notifyBeforeReturn: Bool) async throws {
        let gate = DispatchSemaphore(value: 0)
        let entered = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingOldest(1))
        defer {
            gate.signal()
            entered.continuation.finish()
        }
        let routes = Routes(), monitor = routes.monitor(), output = Output(), word = UUID()
        let hardware = SessionHardware(perform: { operation in
            if operation == .activate {
                entered.continuation.yield(())
                gate.wait()
            }
            output.perform(operation)
        })
        let session = AudioSessionCoordinator(hardware: hardware, continuityEligible: { monitor.isCurrentBluetoothOutput },
                                              routeIdentity: { monitor.bluetoothIdentity }, notifications: NotificationCenter())
        session.observeMacOutput(monitor)
        var events: [AudioSessionCoordinator.Event] = []
        let observer = session.observe { events.append($0) }
        defer { session.removeObserver(observer) }
        let activation = Task { try await session.activate(word) }
        try await Spike.deadline("Mac activation held", timeout: .seconds(3)) {
            for await _ in entered.stream { return }
            throw Spike.Failure("Mac activation did not enter")
        }
        routes.current = Routes.device(id: 20, uid: "headset-B")
        if notifyBeforeReturn { routes.select(routes.current) }
        gate.signal()
        await #expect(throws: CancellationError.self) { try await activation.value }
        await session.hardwareSettled()
        #expect(events == [.pause] && output.operations.last == .deactivate)
    }

    @Test(arguments: [false, true])
    func routeLossRevokesHeldPreparationBeforeContinuityExists(_ replacing: Bool) async throws {
        let fixture = MediaFixture()
        fixture.add("/word.mp3", Data([1]), "audio/mpeg")
        let routes = Routes(), monitor = routes.monitor(), output = Output()
        let session = session(monitor, output), backend = CardAudioControllerTests.Backend()
        let audio = CardAudioController(resolver: try await fixture.resolved(), backend: backend, session: session)
        let payload = CardPayload(cardID: 1, question: "", answer: "", questionAudio: [.sound(name: "word.mp3")])
        let update = CardUpdate(card: 1, generation: 1, side: .question)
        audio.admitReview()
        backend.hold = true
        var preparation: Task<Void, Never>?
        try await Spike.within("Mac preparation held", timeout: .seconds(3)) { (finish: @escaping (Result<Void, any Error>) -> Void) in
            backend.onHold = { finish(.success(())) }
            preparation = audio.prepare(payload: payload, update: update)
        }
        let held = try #require(backend.held)
        defer { audio.close() }
        #expect(output.operations.isEmpty)
        let intent = audio.audioIntent
        routes.select(replacing ? Routes.device(id: 20, uid: "headset-B") : Routes.device(id: 20, transport: kAudioDeviceTransportTypeBuiltIn))
        #expect(audio.audioIntent != intent) // Revocation occurs in the listener's turn.
        routes.select(Routes.device())
        backend.hold = false
        backend.onHold = nil
        backend.held = nil
        held.resume()
        await preparation?.value
        audio.present(payload: payload, update: update, intent: intent)
        audio.resume()
        await audio.transportSettled()
        await session.hardwareSettled()
        #expect(backend.events.isEmpty && output.operations.isEmpty)
        let allStopped = backend.clips.allSatisfy { $0.stopped }
        #expect(allStopped)
    }

    @Test func routeLossPausesSubmittedClipAndOwnerCloseEndsIdleOutput() async throws {
        let fixture = MediaFixture()
        fixture.add("/word.mp3", Data([1]), "audio/mpeg")
        let routes = Routes(), monitor = routes.monitor(), output = Output()
        let session = session(monitor, output), backend = CardAudioControllerTests.Backend()
        let audio = CardAudioController(resolver: try await fixture.resolved(), backend: backend, session: session)
        defer { audio.close() }
        let payload = CardPayload(cardID: 1, question: "", answer: "", questionAudio: [.sound(name: "word.mp3")])
        let update = CardUpdate(card: 1, generation: 1, side: .question)
        audio.admitReview()
        audio.present(payload: payload, update: update)
        let first = try await Spike.deadline("Mac first clip submitted", timeout: .seconds(3)) { await backend.nextPlay() }
        #expect(first == "word.mp3")
        let clip = try #require(backend.clips.first)
        clip.time = 1
        routes.select(nil)
        await audio.transportSettled()
        await session.hardwareSettled()
        #expect(clip.isPaused && clip.time == 1 && audio.paused)
        #expect(output.operations.suffix(2) == [.stopSilence, .deactivate])
        routes.select(Routes.device())
        await session.hardwareSettled()
        #expect(backend.events == ["word.mp3"])
        audio.resume()
        let resumed = try await Spike.deadline("Mac resumed clip submitted", timeout: .seconds(3)) { await backend.nextPlay() }
        #expect(resumed == "word.mp3")
        clip.onEnd?(true)
        await audio.transportSettled()
        await session.hardwareSettled()
        #expect(output.rendering && audio.current == nil) // Thinking pause retains silence.
        audio.close()
        await audio.transportSettled()
        await session.hardwareSettled()
        #expect(!output.rendering && output.operations.suffix(2) == [.stopSilence, .deactivate])
    }
}
#endif
