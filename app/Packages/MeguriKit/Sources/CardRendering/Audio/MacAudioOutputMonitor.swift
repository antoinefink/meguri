#if os(macOS)
import CoreAudio
import Foundation

/// The media default is distinct from the system-alert output and from the
/// inventory of connected devices. A UID survives CoreAudio object replacement.
nonisolated struct MacAudioOutputDevice: Sendable {
    let id: AudioObjectID
    let uid: String?
    let transport: UInt32?
    let alive: Bool

    var bluetoothIdentity: String? {
        guard alive, let uid, !uid.isEmpty, let transport,
              transport == kAudioDeviceTransportTypeBluetooth || transport == kAudioDeviceTransportTypeBluetoothLE else { return nil }
        return "\(transport):\(uid)"
    }

    static func readDefault() -> Self? {
        let system = AudioObjectID(kAudioObjectSystemObject)
        guard let id = readUInt32(system, kAudioHardwarePropertyDefaultOutputDevice),
              id != kAudioObjectUnknown else { return nil }
        let alive = readUInt32(id, kAudioDevicePropertyDeviceIsAlive) == 1
        let transport = readUInt32(id, kAudioDevicePropertyTransportType)
        var address = Self.address(kAudioDevicePropertyDeviceUID)
        var uid: Unmanaged<CFString>?
        var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        let status = withUnsafeMutablePointer(to: &uid) {
            AudioObjectGetPropertyData(id, &address, 0, nil, &size, $0)
        }
        let retainedUID = status == noErr ? uid?.takeRetainedValue() : nil
        // Consume the retained property even when the default changed mid-read.
        guard readUInt32(system, kAudioHardwarePropertyDefaultOutputDevice) == id else { return nil }
        return Self(id: id, uid: retainedUID as String?, transport: transport, alive: alive)
    }

    private static func readUInt32(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector) -> UInt32? {
        var address = Self.address(selector)
        var value: UInt32 = 0
        var size = UInt32(MemoryLayout<UInt32>.size)
        guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, &value) == noErr else { return nil }
        return value
    }

    static func address(_ selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal,
                                   mElement: kAudioObjectPropertyElementMain)
    }
}

/// All registration, callbacks and removal run on the main actor. No polling,
/// input-device access, focus observation or changes to the system route.
final class MacAudioOutputMonitor {
    typealias Change = @MainActor @Sendable () -> Void
    typealias Listen = @MainActor (AudioObjectID, AudioObjectPropertySelector, @escaping Change) -> (() -> Void)?
    private let read: () -> MacAudioOutputDevice?
    private let listen: Listen
    private var systemCancellation: (() -> Void)?
    private var deviceCancellations: [() -> Void] = []
    private var deviceID: AudioObjectID?
    private(set) var bluetoothIdentity: String?
    /// Validate admission without refreshing listeners or reporting a loss.
    var isCurrentBluetoothOutput: Bool {
        guard let bluetoothIdentity else { return false }
        return read()?.bluetoothIdentity == bluetoothIdentity
    }
    private var onLoss: ((String) -> Void)?
    private static let deviceSelectors: [AudioObjectPropertySelector] = [
        kAudioDevicePropertyDeviceIsAlive, kAudioDevicePropertyTransportType, kAudioDevicePropertyDeviceUID,
    ]

    init(read: @escaping () -> MacAudioOutputDevice? = { MacAudioOutputDevice.readDefault() },
         listen: @escaping Listen = MacAudioOutputMonitor.listen) {
        self.read = read
        self.listen = listen
    }

    func start(onLoss: @escaping (String) -> Void) {
        stop()
        self.onLoss = onLoss
        systemCancellation = listen(AudioObjectID(kAudioObjectSystemObject), kAudioHardwarePropertyDefaultOutputDevice) { [weak self] in
            self?.refresh()
        }
        refresh()
    }

    /// Reconcile before activation and configuration checks. Callers must allow
    /// synchronous revocation of pending work when this returns true.
    @discardableResult func refresh() -> Bool {
        guard onLoss != nil, systemCancellation != nil else { return false }
        var device = read()
        if device?.id != deviceID || deviceCancellations.count != Self.deviceSelectors.count {
            for cancel in deviceCancellations { cancel() }
            deviceCancellations.removeAll()
            deviceID = device?.id
            if let deviceID {
                for selector in Self.deviceSelectors {
                    if let cancel = listen(deviceID, selector, { [weak self] in self?.refresh() }) {
                        deviceCancellations.append(cancel)
                    }
                }
            }
            // Reconcile changes that happened before the listeners were bound.
            let current = read()
            device = current?.id == deviceID ? current : nil
        }
        let previous = bluetoothIdentity
        bluetoothIdentity = systemCancellation != nil && deviceCancellations.count == Self.deviceSelectors.count
            ? device?.bluetoothIdentity : nil
        if let previous, previous != bluetoothIdentity {
            onLoss?(previous)
            return true
        }
        return false
    }

    func stop() {
        onLoss = nil
        bluetoothIdentity = nil
        deviceID = nil
        systemCancellation?()
        systemCancellation = nil
        for cancel in deviceCancellations { cancel() }
        deviceCancellations.removeAll()
    }

    isolated deinit { stop() }

    private static func listen(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector,
                               _ changed: @escaping Change) -> (() -> Void)? {
        var address = MacAudioOutputDevice.address(selector)
        let listener: @convention(block) (UInt32, UnsafePointer<AudioObjectPropertyAddress>) -> Void = { _, _ in
            MainActor.assumeIsolated { changed() }
        }
        guard AudioObjectAddPropertyListenerBlock(object, &address, .main, listener) == noErr else { return nil }
        // Keep the exact block and queue used at registration for removal.
        return {
            var address = MacAudioOutputDevice.address(selector)
            _ = AudioObjectRemovePropertyListenerBlock(object, &address, .main, listener)
        }
    }
}
#endif
