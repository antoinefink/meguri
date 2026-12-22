import Activity
import Foundation
import Testing

@Suite struct ActivityDayDetailsTests {
    private var date: Date { Date(timeIntervalSince1970: 1_794_614_400) } // 2026-11-14 UTC
    private let english = Locale(identifier: "en_GB")

    @Test func aDayHasTheCountAndSplitInItsSpokenText() throws {
        let date = try #require(ActivityDayDetails.date(year: 2026, month: 11, day: 14, daysAgo: 0))
        let details = ActivityDayDetails(date: date, daysAgo: 3, total: 212, new: 12, learning: 38, locale: english)
        #expect(details.title == "Sat, 14 Nov 2026")
        #expect(details.headline == "212 reviews")
        #expect(details.review == 162)
        #expect(details.spoken == "Sat, 14 Nov 2026: 212 reviews, 12 new, 38 learning, 162 review")
    }

    @Test(arguments: [(0, "No reviews"), (1, "1 review"), (1_234, "1,234 reviews")])
    func headlinesArePluralizedAndGrouped(count: Int, expected: String) {
        let details = ActivityDayDetails(date: date, daysAgo: 0, total: count, new: 0, learning: 0, locale: english)
        #expect(details.title == "Today so far")
        #expect(details.headline == expected)
        if count == 0 { #expect(details.spoken == "Today so far: No reviews") }
    }

    @Test func subtractionNeverProducesANegativeReviewCount() {
        let details = ActivityDayDetails(date: date, daysAgo: 1, total: 5, new: 4, learning: 3, locale: english)
        #expect(details.review == 0)
        #expect(details.new == 4 && details.learning == 3 && details.total == 5)
    }

    @Test func theDateFollowsTheLocalesOrderAndCalendarDaysUseGMT() throws {
        let date = try #require(ActivityDayDetails.date(year: 2026, month: 11, day: 15, daysAgo: 1))
        let enGB = ActivityDayDetails(date: date, daysAgo: 1, total: 1, new: 1, learning: 0, locale: english)
        let enUS = ActivityDayDetails(date: date, daysAgo: 1, total: 1, new: 1, learning: 0,
                                          locale: Locale(identifier: "en_US"))
        #expect(enGB.title == "Sat, 14 Nov 2026")
        #expect(enUS.title == "Sat, Nov 14, 2026")
        let japanese = ActivityDayDetails.dateTitle(date, locale: Locale(identifier: "ja_JP"))
        #expect(japanese.range(of: "2026")!.lowerBound < japanese.range(of: "11")!.lowerBound)
    }
}
