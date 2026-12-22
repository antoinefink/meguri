import AppModel
import Foundation
import Testing

@Suite struct SyncTurnTests {
    private let start = Date(timeIntervalSinceReferenceDate: 0)

    @Test(arguments: [0.05, 0.5])
    func shortSyncCompletesOneFullTurn(elapsed: TimeInterval) throws {
        var turn = SyncTurn(start: start)
        #expect(turn.steadyHalves == nil && turn.end == nil)
        turn.finish(at: start + elapsed)
        #expect(turn.steadyHalves == 1)
        let end = try #require(turn.end)
        #expect(abs(end.timeIntervalSince(start) - 1.08) < 0.000001)
        #expect(turn.degrees(at: end) == 360)
        #expect(turn.degrees(at: end + 1) == 360)
        let finishing = turn
        turn.finish(at: end + 1)
        #expect(turn == finishing)
    }

    @Test(arguments: [2.4, 8.37, 30.01])
    func longSyncSettlesAtAHalfTurnSoonAfterItStops(elapsed: TimeInterval) throws {
        var turn = SyncTurn(start: start)
        let stopped = start + elapsed
        turn.finish(at: stopped)
        let end = try #require(turn.end)
        let halves = try #require(turn.steadyHalves)
        #expect(end >= stopped)
        #expect(end.timeIntervalSince(stopped) <= SyncTurn.half + SyncTurn.settling)
        #expect(turn.degrees(at: end) == Double(halves + 1) * 180)
        #expect(turn.degrees(at: end + 5) == turn.degrees(at: end))
    }

    @Test(arguments: [0.96, 1.17, 1.01])
    func finishingNeverReversesOrJumps(elapsed: TimeInterval) throws {
        var turn = SyncTurn(start: start)
        #expect(turn.degrees(at: start - 1) == 0)
        let stopped = start + elapsed
        let before = turn.degrees(at: stopped)
        turn.finish(at: stopped)
        let jump = turn.degrees(at: stopped) - before
        #expect(jump >= 0 && jump <= 2)
        let end = try #require(turn.end)
        let steadyStep = 180 * 0.01 / SyncTurn.half
        var sampled = SyncTurn(start: start)
        var previous = sampled.degrees(at: stopped - 0.03)
        let steps = Int(ceil((end.timeIntervalSince(stopped) + 0.06) / 0.01))
        for step in 1...steps {
            let now = stopped + Double(step) * 0.01 - 0.03
            if now >= stopped { sampled.finish(at: stopped) }
            let angle = sampled.degrees(at: now)
            #expect(angle >= previous)
            #expect(angle - previous <= steadyStep + 2)
            previous = angle
        }
    }

    @Test func resumeBeforeEasingContinuesTheSteadyTurn() {
        var turn = SyncTurn(start: start)
        turn.finish(at: start + 0.05)
        let now = start + 0.2
        let before = turn.degrees(at: now)
        turn.resume(at: now)
        #expect(turn.steadyHalves == nil && turn.end == nil)
        #expect(turn.degrees(at: now) == before)
        #expect(turn.degrees(at: start + 2) > 360)
        turn.finish(at: start + 2)
        #expect(turn.end != nil)
    }

    @Test(arguments: [0.48, 0.7, 1.2])
    func resumeAfterEasingBeginsKeepsTheFinish(elapsed: TimeInterval) {
        var turn = SyncTurn(start: start)
        turn.finish(at: start + 0.05)
        let finishing = turn
        turn.resume(at: start + elapsed)
        #expect(turn == finishing)
    }
}
