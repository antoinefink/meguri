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
}
