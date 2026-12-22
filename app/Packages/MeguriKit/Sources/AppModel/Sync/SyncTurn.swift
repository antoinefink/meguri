import Foundation

/// A steady turn followed by an easing half turn, ending at rest.
nonisolated public struct SyncTurn: Equatable, Sendable {
    public static let half: TimeInterval = 0.48
    public static let settling: TimeInterval = 0.6
    public static let lateFinish: TimeInterval = 0.1

    private let start: Date
    public private(set) var steadyHalves: Int?
    public var end: Date? {
        steadyHalves.map { start.addingTimeInterval(Double($0) * Self.half + Self.settling) }
    }

    public init(start: Date) { self.start = start }

    public mutating func finish(at now: Date) {
        guard steadyHalves == nil else { return }
        let elapsed = max(0, now.timeIntervalSince(start))
        steadyHalves = max(1, Int(ceil((elapsed - Self.lateFinish) / Self.half)))
    }

    public mutating func resume(at now: Date) {
        guard let halves = steadyHalves, now.timeIntervalSince(start) < Double(halves) * Self.half else { return }
        steadyHalves = nil
    }

    public func degrees(at now: Date) -> Double {
        let elapsed = max(0, now.timeIntervalSince(start))
        guard let halves = steadyHalves, elapsed >= Double(halves) * Self.half else {
            return elapsed / Self.half * 180
        }
        if elapsed >= Double(halves) * Self.half + Self.settling { return Double(halves + 1) * 180 }
        let t = min(1, (elapsed - Double(halves) * Self.half) / Self.settling)
        return Double(halves) * 180 + 180 * (1.25 * t + 0.5 * t * t - 0.75 * t * t * t)
    }
}
