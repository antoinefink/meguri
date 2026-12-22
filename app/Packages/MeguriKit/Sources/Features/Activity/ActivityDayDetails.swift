import Foundation

/// AH10's day, formatted independently of the view and the device's time zone.
public nonisolated struct ActivityDayDetails: Hashable, Sendable {
    public let title: String
    public let headline: String
    public let total: Int
    public let new: Int
    public let learning: Int
    public let review: Int
    public let summary: String
    public let spoken: String
    public let locale: Locale

    public init(date: Date, daysAgo: Int, total: Int, new: Int, learning: Int, locale: Locale) {
        self.locale = locale
        self.total = max(0, total)
        self.new = max(0, new)
        self.learning = max(0, learning)
        review = max(0, self.total - self.new - self.learning)
        title = daysAgo == 0 ? String(localized: "activity.day.today", bundle: .module, locale: locale)
            : Self.dateTitle(date, locale: locale)
        if self.total == 0 {
            headline = String(localized: "activity.day.empty", bundle: .module, locale: locale)
            summary = headline
        } else {
            let count = self.total.formatted(.number.locale(locale))
            headline = String(localized: "activity.day.reviews \(self.total) \(count)", bundle: .module, locale: locale)
            let newCount = self.new.formatted(.number.locale(locale))
            let learningCount = self.learning.formatted(.number.locale(locale))
            let reviewCount = review.formatted(.number.locale(locale))
            summary = String(localized: "activity.day.summary \(headline) \(newCount) \(learningCount) \(reviewCount)",
                             bundle: .module, locale: locale)
        }
        spoken = String(localized: "activity.day.spoken \(title) \(summary)", bundle: .module, locale: locale)
    }

    public static func dateTitle(_ date: Date, locale: Locale) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .gmt
        return date.formatted(Date.FormatStyle(locale: locale, calendar: calendar, timeZone: .gmt)
            .weekday().day().month().year())
    }

    public static func date(year: Int, month: Int, day: Int, daysAgo: Int) -> Date? {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .gmt
        return calendar.date(from: DateComponents(year: year, month: month, day: day))
            .flatMap { calendar.date(byAdding: .day, value: -daysAgo, to: $0) }
    }
}
