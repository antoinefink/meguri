import Foundation
import HeatmapKit
import Testing
@testable import ActivityWidget

/// The widget's timeline (`stats/widget-families` F0): today comes from the clock, so a
/// timeline built any time after the file was written still draws the right day.
@Suite struct ActivityWidgetTimelineTests {
    private let file = ActivityWidgetSamples.typical
    private var boundary: Date { Date(timeIntervalSince1970: TimeInterval(file.nextDayAt)) }
    private let day: TimeInterval = 86_400

    private func shift(_ entry: ActivityWidgetTimeline.Entry) -> (today: WidgetActivitySnapshot.Day, streak: Int)? {
        guard case .activity(let snapshot) = entry.content else { return nil }
        return (snapshot.today, snapshot.streak)
    }

    @Test func beforeTheNextDayTheFileIsTodayThenTwoBoundariesFollow() {
        let now = boundary.addingTimeInterval(-1)
        let timeline = ActivityWidgetTimeline(snapshot: file, now: now)
        #expect(timeline.entries.map(\.date) == [now, boundary, boundary.addingTimeInterval(day)])
        #expect(timeline.entries.compactMap { shift($0)?.today.day } == [30, 1, 2])
        // Studied today: the streak lasts one more day, then breaks.
        #expect(timeline.entries.compactMap { shift($0)?.streak } == [23, 23, 0])
        #expect(timeline.reloadAt == boundary.addingTimeInterval(day))
    }

    @Test func aTimelineBuiltAfterTheBoundaryNeverShowsTheOldDay() {
        let now = boundary.addingTimeInterval(3_600)
        let timeline = ActivityWidgetTimeline(snapshot: file, now: now)
        #expect(timeline.entries.first?.date == now)
        #expect(shift(timeline.entries[0])?.today == .init(year: 2026, month: 12, day: 1, weekday: 3))
        #expect(timeline.entries.dropFirst().allSatisfy { $0.date > now })
        #expect(timeline.reloadAt.map { $0 > now } == true)
    }

    @Test func fiveDaysLaterTheGridMovesFiveDaysAndTheStreakIsBroken() throws {
        let now = boundary.addingTimeInterval(4 * day + 60)
        let timeline = ActivityWidgetTimeline(snapshot: file, now: now)
        guard case .activity(let first) = timeline.entries[0].content else { Issue.record("no activity"); return }
        #expect(first.today == .init(year: 2026, month: 12, day: 5, weekday: 7))
        #expect(first.counts[0..<5].allSatisfy { $0 == 0 })
        #expect(first.counts[5] == file.counts[0])
        #expect(first.streak == 0)
        #expect(try #require(timeline.reloadAt) > now)
    }

    @Test func statesWithoutAGridHaveOneEntryAndWaitForTheApp() {
        let now = Date(timeIntervalSince1970: 1_000)
        var none = file
        none.state = .noHistory
        #expect(ActivityWidgetTimeline(snapshot: none, now: now).entries == [.init(date: now, content: .noHistory)])
        #expect(ActivityWidgetTimeline(snapshot: none, now: now).reloadAt == nil)
        #expect(ActivityWidgetTimeline(snapshot: nil, now: now).entries.map(\.content) == [.missing])
        #expect(ActivityWidgetTimeline(snapshot: nil, now: now).reloadAt == nil)
    }

    /// The square: as tall as seven rows allow, at most 14 pt; the weeks that fit the width.
    @Test func theGridFillsTheWidgetsContentArea() {
        // A 6.1-inch iPhone's medium widget: 306 × 126 pt inside the margins, about 105 pt
        // left for the grid above the streak line.
        let iPhone = ActivityWidgetSquare.geometry(for: CGSize(width: 306, height: 105))
        #expect(iPhone.weeks == 22 && iPhone.pitch == 14 && iPhone.side == 11)
        let short = ActivityWidgetSquare.geometry(for: CGSize(width: 306, height: 84))
        #expect(short.pitch == 12)
        let wide = ActivityWidgetSquare.geometry(for: CGSize(width: 900, height: 105))
        #expect(wide.weeks == 53 && wide.pitch == 14)
    }

    @Test func streakTextsAndVoiceOverValues() {
        let text = ActivityWidgetText(locale: Locale(identifier: "en_US"))
        #expect(text.streak(1) == "1 day")
        #expect(text.streak(23) == "23 days")
        #expect(text.streak(0) == "0 days")
        #expect(text.streak(1_234) == "1,234 days")
        #expect(text.currentStreak(text.streak(23)) == "Current streak: 23 days")
        #expect(text.label == "Review activity")
        #expect(text.noReviews == "No reviews yet")
        #expect(text.openMeguri == "Open Meguri to get started")
    }

    /// The streak line's two short figures and what VoiceOver reads for the whole widget.
    @Test func todayAndBestTexts() {
        let text = ActivityWidgetText(locale: Locale(identifier: "en_US"))
        #expect(text.today(48) == "48 today")
        #expect(text.today(0) == "0 today")
        #expect(text.today(1_204) == "1,204 today")
        #expect(text.best(61) == "best 61")
        #expect(text.activityValue(streak: 23, today: 48, best: 61)
                == "Current streak: 23 days, 48 reviews today, longest streak: 61 days")
        #expect(text.activityValue(streak: 1, today: 1, best: nil) == "Current streak: 1 day, 1 review today")
    }
}
