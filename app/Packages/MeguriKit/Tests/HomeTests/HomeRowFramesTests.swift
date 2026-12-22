import Foundation
import Observation
import Synchronization
import Testing
@testable import Home

@MainActor @Suite struct HomeRowFramesTests {
    @Test func geometryWritesAreUnobservedAndEventReadersSeeTheLatestFrames() {
        let frames = HomeRowFrames()
        let changes = Mutex(0)
        withObservationTracking { _ = frames.frames } onChange: { changes.withLock { $0 += 1 } }
        let atEventTime = { frames.frames[1] }
        frames.frames[1] = CGRect(x: 0, y: 80, width: 200, height: 40)
        #expect(atEventTime()?.minY == 80)
        frames.frames[1] = CGRect(x: 0, y: -10, width: 200, height: 40)
        #expect(atEventTime()?.minY == -10)
        frames.frames[1] = nil
        #expect(atEventTime() == nil)
        #expect(changes.withLock { $0 } == 0)
    }

    @Test func onePassOfReportsRunsOneUpdateFromARowStillShown() async {
        let frames = HomeRowFrames()
        var updates: [String] = []
        frames.report(1, CGRect(x: 0, y: 0, width: 200, height: 40), atTop: { false }) { updates.append("first") }
        frames.report(2, CGRect(x: 0, y: 40, width: 200, height: 40), atTop: { false }) { updates.append("second") }
        frames.report(1, nil, atTop: { false }) { updates.append("removed") }
        #expect(updates.isEmpty)
        await settle()
        #expect(updates == ["second"])
        #expect(frames.frames.count == 1)

        frames.report(2, CGRect(x: 0, y: 40, width: 200, height: 40), atTop: { false }) { updates.append("same") }
        await settle()
        #expect(updates == ["second"])
    }

    @Test func aScrollToTheTopAskedForDuringAPassIsNotOverwritten() async {
        let frames = HomeRowFrames()
        var atTop = false
        var updates = 0
        frames.report(1, CGRect(x: 0, y: -20, width: 200, height: 40), atTop: { atTop }) { updates += 1 }
        atTop = true
        await settle()
        #expect(updates == 0)

        // The list has seen the request: the next scroll saves its anchor again.
        frames.report(1, CGRect(x: 0, y: 0, width: 200, height: 40), atTop: { atTop }) { updates += 1 }
        await settle()
        #expect(updates == 1)
    }

    private func settle() async {
        for _ in 0..<5 { await Task.yield() }
    }
}
