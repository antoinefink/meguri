import Testing
@testable import HeatmapKit

@Suite struct ActivityStreakTests {
    private func studied(_ days: Set<Int>) -> (Int) -> Bool { { days.contains($0) } }

    @Test func todayAndTheDaysBeforeMakeTheStreak() {
        #expect(ActivityStreak.current(studied(Set(0...22))) == 23)
        #expect(ActivityStreak.current(studied([0])) == 1)
    }

    @Test func todayWithoutReviewsEndsTheStreakYesterday() {
        #expect(ActivityStreak.current(studied([1, 2, 3, 4, 5])) == 5)
        #expect(ActivityStreak.current(studied([2, 3])) == 0)
        #expect(ActivityStreak.current(studied([])) == 0)
    }

    @Test func aGapEndsTheStreak() {
        #expect(ActivityStreak.current(studied([0, 1, 3, 4])) == 2)
    }

    @Test func aStreakLongerThanAYearIsCountedWhole() {
        #expect(ActivityStreak.current(studied(Set(0..<400))) == 400)
    }

    /// The longest run of days with reviews anywhere in history, whatever the order given.
    @Test func longestStreakIsTheLongestRunOfConsecutiveDays() {
        #expect(ActivityStreak.longest([]) == 0)
        #expect(ActivityStreak.longest([4]) == 1)
        #expect(ActivityStreak.longest([9, 0, 1, 2, 30, 31, 32, 33, 8]) == 4)
        #expect(ActivityStreak.longest(Array(-300 ... -280) + [-1]) == 21)
        #expect(ActivityStreak.longest([5, 5, 6]) == 2)
    }

    /// The streak after `n` day boundaries with no more reviews.
    @Test(arguments: [
        (23, true, 0, 23), (23, true, 1, 23), (23, true, 2, 0),
        (5, false, 0, 5), (5, false, 1, 0), (0, false, 1, 0), (9, true, 5, 0),
    ] as [(Int, Bool, Int, Int)])
    func streakAfterDayBoundaries(current: Int, studiedToday: Bool, boundaries: Int, expected: Int) {
        #expect(ActivityStreak.after(boundaries: boundaries, current: current, studiedToday: studiedToday) == expected)
    }
}
