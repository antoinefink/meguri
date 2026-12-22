import Activity
import Testing

@Suite struct ActivitySlideSelectionTests {
    @Test func leavingTheGridKeepsTheLastDayUntilTheSlideEnds() {
        var slide = ActivitySlideSelection()
        #expect(slide.changed(4, current: nil) == 4)
        #expect(slide.changed(3, current: 4) == 3)
        #expect(slide.changed(nil, current: 3) == 3)
        #expect(slide.changed(nil, current: nil) == 3)
        #expect(slide.finish(nil, current: nil) == 3)
        #expect(slide.finish(current: nil) == nil, "the next gesture has no stale day")
    }

    @Test func endingOnAnotherDayUsesTheFinalHit() {
        var slide = ActivitySlideSelection()
        #expect(slide.changed(4, current: nil) == 4)
        #expect(slide.finish(2, current: 4) == 2)
    }

    @Test func cancellationAndFailureKeepTheLastDayAndResetTracking() {
        var slide = ActivitySlideSelection()
        #expect(slide.changed(-4, current: nil) == -4)
        #expect(slide.changed(-3, current: -4) == -3)
        #expect(slide.finish(current: -3) == -3)
        #expect(slide.finish(current: nil) == nil)
    }

    @Test func aSlideStartsOnThePinnedDayAndCanLeaveIt() {
        var slide = ActivitySlideSelection()
        #expect(slide.changed(7, current: 7) == 7)
        #expect(slide.changed(6, current: 7) == 6)
        #expect(slide.finish(current: 6) == 6)
        // The finger can leave its initial day before recognition begins.
        #expect(slide.changed(nil, current: 2) == 2)
        #expect(slide.finish(current: 2) == 2)
    }
}
