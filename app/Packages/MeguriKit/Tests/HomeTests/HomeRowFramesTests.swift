import Foundation
import Observation
import Synchronization
import Testing
@testable import Home

@MainActor @Suite struct HomeRowFramesTests {
    @Test func readingFramesDoesNotSubscribeAViewToScrolling() {
        let frames = HomeRowFrames()
        let frameChanges = Mutex(0), revisionChanges = Mutex(0)
        withObservationTracking { _ = frames.frames } onChange: { frameChanges.withLock { $0 += 1 } }
        withObservationTracking { _ = frames.revision } onChange: { revisionChanges.withLock { $0 += 1 } }
        frames.report(1, CGRect(x: 0, y: 80, width: 200, height: 40))
        #expect(frames.frames[1]?.minY == 80)
        #expect(frameChanges.withLock { $0 } == 0)
        #expect(revisionChanges.withLock { $0 } == 1)
    }

    @Test func onlyAMovedOrRemovedRowIsAChange() {
        let frames = HomeRowFrames()
        let frame = CGRect(x: 0, y: 0, width: 200, height: 40)
        frames.report(1, frame)
        let first = frames.revision
        frames.report(1, frame)
        frames.report(2, nil)
        #expect(frames.revision == first)
        frames.report(1, frame.offsetBy(dx: 0, dy: -10))
        let moved = frames.revision
        #expect(moved != first && frames.frames[1]?.minY == -10)
        frames.report(1, nil)
        #expect(frames.revision != moved && frames.frames.isEmpty)
    }
}
