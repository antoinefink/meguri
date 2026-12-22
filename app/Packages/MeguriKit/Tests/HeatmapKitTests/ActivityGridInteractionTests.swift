import CoreGraphics
import HeatmapKit
import Testing

@Suite struct ActivityGridInteractionTests {
    private let grid = ActivityGrid(counts: [], weeks: 3, todayWeekday: 4, firstWeekday: 2)
    private let geometry = ActivityGrid.Geometry(width: 34, square: .mac)

    @Test func pointsAndGapsNameThePrecedingSquare() {
        #expect(grid.daysAgo(at: CGPoint(x: 0, y: 0), geometry: geometry) == 16)
        #expect(grid.daysAgo(at: CGPoint(x: 10.5, y: 10.5), geometry: geometry) == 16)
        #expect(grid.daysAgo(at: CGPoint(x: 12, y: 12), geometry: geometry) == 8)
        #expect(grid.daysAgo(at: CGPoint(x: 25, y: 25), geometry: geometry) == 0)
    }

    @Test func mirroredPointsNameTheSameDays() {
        for day in 0...grid.oldestDaysAgo {
            let rect = grid.rect(daysAgo: day, geometry: geometry)
            let mirrored = grid.rect(daysAgo: day, geometry: geometry, rightToLeft: true)
            #expect(grid.daysAgo(at: CGPoint(x: rect.midX, y: rect.midY), geometry: geometry) == day)
            #expect(grid.daysAgo(at: CGPoint(x: mirrored.midX, y: mirrored.midY), geometry: geometry, rightToLeft: true) == day)
        }
        #expect(grid.daysAgo(at: CGPoint(x: geometry.width - 10.5, y: 10.5), geometry: geometry, rightToLeft: true) == 16)
    }

    @Test func futureAndOutsidePointsHaveNoDay() {
        for point in [CGPoint(x: -1, y: 0), CGPoint(x: 34, y: 0), CGPoint(x: 0, y: 82),
                      CGPoint(x: 25, y: 36), CGPoint(x: CGFloat.infinity, y: 0)] {
            #expect(grid.daysAgo(at: point, geometry: geometry) == nil)
        }
        #expect(grid.daysAgo(at: CGPoint(x: 1, y: 36), geometry: geometry, rightToLeft: true) == nil)
    }

    @Test func keysMoveWeeksAndDaysAndStayInsideTheWindow() {
        #expect(grid.moved(nil, key: .left) == 0)
        #expect(grid.moved(3, key: .left) == 10)
        #expect(grid.moved(3, key: .right) == 0)
        #expect(grid.moved(3, key: .up) == 4)
        #expect(grid.moved(3, key: .down) == 2)
        #expect(grid.moved(15, key: .left) == 16)
        #expect(grid.moved(0, key: .down) == 0)
        #expect(grid.moved(3, key: .right, rightToLeft: true) == 10)
        #expect(grid.moved(10, key: .left, rightToLeft: true) == 3)
    }

    @Test(arguments: [ActivityGrid.Key.left, .right, .up, .down], [false, true])
    func theFirstArrowSelectsToday(key: ActivityGrid.Key, rightToLeft: Bool) {
        #expect(grid.moved(nil, key: key, rightToLeft: rightToLeft) == 0)
    }
}
