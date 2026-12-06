import Foundation
import SwiftUI

/// The app's source of the current instant (KTD18 clock seam). Views and
/// stores read time through it, never through `Date()`, so the test hooks can
/// stop the clock at a fixed instant (R1963).
nonisolated public struct AppClock: Sendable {
    private let source: @Sendable () -> Date
    private let monotonicSource: (@Sendable () -> TimeInterval)?
    public let isFixed: Bool

    public init(_ source: @escaping @Sendable () -> Date,
                monotonic: (@Sendable () -> TimeInterval)? = nil) {
        self.source = source
        self.monotonicSource = monotonic
        isFixed = false
    }

    public func now() -> Date {
        source()
    }

    public func uptime() -> TimeInterval {
        monotonicSource?() ?? source().timeIntervalSinceReferenceDate
    }

    private init(instant: Date) {
        source = { instant }
        monotonicSource = nil
        isFixed = true
    }

    /// The wall clock paired with system monotonic uptime.
    public static let system = AppClock({ Date() }, monotonic: { ProcessInfo.processInfo.systemUptime })

    /// A clock that stays at `instant`.
    public static func fixed(_ instant: Date) -> AppClock {
        AppClock(instant: instant)
    }
}

extension EnvironmentValues {
    /// The clock views read the current instant from; the root view injects
    /// the launch configuration's.
    @Entry public var appClock: AppClock = .system
}
