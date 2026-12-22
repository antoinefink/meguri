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

    @Test(arguments: [ActivityCalloutPlacement.Side.above, .below, .beside], [false, true])
    func horizontalEdgesStayInsideAnInsetGrid(preferred: ActivityCalloutPlacement.Side, trailing: Bool) {
        let insetGrid = CGRect(x: 32, y: 180, width: 326, height: 82)
        let selected = CGRect(x: trailing ? insetGrid.maxX - 10 : insetGrid.minX, y: 216, width: 10, height: 10)
        let origin = ActivityCalloutPlacement.origin(day: selected, grid: insetGrid, callout: callout,
                                                     container: container, preferred: preferred, margin: 8)
        let panel = CGRect(origin: origin, size: callout)
        #expect(panel.minX >= insetGrid.minX && panel.maxX <= insetGrid.maxX)
        #expect(!panel.intersects(selected))
    }

    @Test func aPanelWiderThanTheGridUsesThePageBounds() {
        let narrowGrid = CGRect(x: 140, y: 180, width: 70, height: 82)
        let selected = CGRect(x: 200, y: 216, width: 10, height: 10)
        let origin = ActivityCalloutPlacement.origin(day: selected, grid: narrowGrid, callout: callout,
                                                     container: container, preferred: .below, margin: 8)
        #expect(origin.x >= 8 && origin.x + callout.width <= container.width - 8)
        #expect(!CGRect(origin: origin, size: callout).intersects(selected))
    }

    @Test func aCalloutWiderThanTheContainerStillClearsTheDay() {
        let narrow = CGSize(width: 180, height: 500)
        let rect = CGRect(x: 80, y: 216, width: 10, height: 10)
        let origin = ActivityCalloutPlacement.origin(day: rect, grid: grid, callout: callout, container: narrow,
                                                     preferred: .below, margin: 8)
        #expect(origin.x == 0)
        #expect(!CGRect(origin: origin, size: callout).intersects(rect))
        #expect(origin.y >= 8 && origin.y + callout.height <= narrow.height - 8)
    }

    @Test func aScrolledGridUsesTheRoomAboveTheDayWhenItsBottomIsPastThePage() {
        let scrolled = CGRect(x: 20, y: -80, width: 360, height: 650)
        let rect = CGRect(x: 180, y: 430, width: 10, height: 10)
        let origin = ActivityCalloutPlacement.origin(day: rect, grid: scrolled, callout: callout, container: container,
                                                     preferred: .below, margin: 8)
        let panel = CGRect(origin: origin, size: callout)
        #expect(panel.minY >= 8 && panel.maxY <= container.height - 8)
        #expect(panel.maxY <= rect.minY - 8)
    }

    @Test(arguments: [ActivityCalloutPlacement.Side.above, .below, .beside])
    func horizontalRoomIsUsedWhenNeitherVerticalSideFits(preferred: ActivityCalloutPlacement.Side) {
        let rect = CGRect(x: 195, y: 240, width: 10, height: 10)
        let size = CGSize(width: 120, height: 300)
        let origin = ActivityCalloutPlacement.origin(day: rect, grid: grid, callout: size, container: container,
                                                     preferred: preferred, margin: 8)
        let panel = CGRect(origin: origin, size: size)
        #expect(!panel.intersects(rect))
        #expect(panel.minX >= 8 && panel.maxX <= container.width - 8)
        #expect(panel.minY >= 8 && panel.maxY <= container.height - 8)
    }

    @Test func everyAvailableSideKeepsTheDayClear() {
        for width in [CGFloat(80), 220, 440] {
            for height in [CGFloat(60), 220, 540] {
                let size = CGSize(width: width, height: height)
                for x in [CGFloat(8), 90, 195, 300, 382] {
                    for y in [CGFloat(8), 120, 240, 370, 482] {
                        let rect = CGRect(x: x, y: y, width: 10, height: 10)
                        for side in [ActivityCalloutPlacement.Side.above, .below, .beside] {
                            let origin = ActivityCalloutPlacement.origin(day: rect, grid: grid, callout: size,
                                                                         container: container, preferred: side, margin: 8)
                            #expect(!CGRect(origin: origin, size: size).intersects(rect))
                        }
                    }
                }
            }
        }
    }
}
