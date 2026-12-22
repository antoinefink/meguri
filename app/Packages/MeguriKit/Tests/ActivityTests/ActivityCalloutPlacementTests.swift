import Activity
import CoreGraphics
import Testing

@Suite struct ActivityCalloutPlacementTests {
    private let grid = CGRect(x: 20, y: 180, width: 360, height: 82)
    private let day = CGRect(x: 180, y: 216, width: 10, height: 10)
    private let callout = CGSize(width: 220, height: 120)
    private let container = CGSize(width: 400, height: 500)

    @Test func thePreferredSideIsOutsideTheWholeGrid() {
        let below = ActivityCalloutPlacement.origin(day: day, grid: grid, callout: callout, container: container,
                                                    preferred: .below, margin: 8)
        let above = ActivityCalloutPlacement.origin(day: day, grid: grid, callout: callout, container: container,
                                                    preferred: .above, margin: 8)
        #expect(below == CGPoint(x: 75, y: 270))
        #expect(above == CGPoint(x: 75, y: 52))
    }

    @Test func onlyTheOtherSideFits() {
        let origin = ActivityCalloutPlacement.origin(day: day, grid: grid, callout: callout,
                                                     container: CGSize(width: 400, height: 310), preferred: .below, margin: 8)
        #expect(origin.y == 52)
    }

    @Test func shortPagesUseTheSideWithMoreRoomWithoutCoveringTheDay() {
        let panel = CGSize(width: 220, height: 200)
        let origin = ActivityCalloutPlacement.origin(day: day, grid: grid, callout: panel,
                                                     container: CGSize(width: 400, height: 310), preferred: .below, margin: 8)
        let rect = CGRect(origin: origin, size: panel)
        #expect(origin.y == 8)
        #expect(!rect.intersects(day))
        #expect(rect.minY >= 0 && rect.maxY <= 310)
    }

    @Test(arguments: [CGFloat(0), CGFloat(390)])
    func horizontalEdgesClampIntoThePage(x: CGFloat) {
        let rect = CGRect(x: x, y: day.minY, width: 10, height: 10)
        let origin = ActivityCalloutPlacement.origin(day: rect, grid: grid, callout: callout, container: container,
                                                     preferred: .below, margin: 8)
        #expect(origin.x >= 8 && origin.x + callout.width <= container.width - 8)
    }
}
