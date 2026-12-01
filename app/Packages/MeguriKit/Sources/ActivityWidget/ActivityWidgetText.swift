import Foundation
import SwiftUI

/// Every text the widget shows, from its String Catalog (`stats/widget-families` F0, F6).
nonisolated struct ActivityWidgetText {
    let locale: Locale

    private func text(_ value: String.LocalizationValue) -> String {
        String(localized: value, bundle: .module, locale: locale)
    }

    /// The current streak's value, "23 days" (`activity.streak.current.value`'s English).
    func streak(_ days: Int) -> String {
        text("widget.streak.value \(days) \(days.formatted(.number.locale(locale)))")
    }
    func currentStreak(_ value: String) -> String { text("widget.accessibility.currentStreak \(value)") }
    /// Today's reviews on the streak line, "48 today".
    func today(_ reviews: Int) -> String {
        text("widget.today \(reviews) \(reviews.formatted(.number.locale(locale)))")
    }
    /// The longest streak on the streak line, "best 61".
    func best(_ days: Int) -> String { text("widget.best \(days.formatted(.number.locale(locale)))") }
    /// The streak line's parts, "23 days · 48 today · best 61".
    func line(_ parts: [String]) -> String {
        parts.dropFirst().reduce(parts.first ?? "") { text("widget.line.separated \($0) \($1)") }
    }
    /// What VoiceOver reads for the widget with data: the streak, today's reviews and, when the
    /// file has it, the longest streak.
    func activityValue(streak: Int, today: Int, best: Int?) -> String {
        var parts = [currentStreak(self.streak(streak)),
                     text("widget.accessibility.today \(today) \(today.formatted(.number.locale(locale)))")]
        if let best { parts.append(text("widget.accessibility.longest \(self.streak(best))")) }
        return parts.joined(separator: ", ")
    }
    var label: String { text("widget.accessibility.label") }
    var noReviews: String { text("widget.state.noReviews") }
    var openMeguri: String { text("widget.state.openMeguri") }
}

/// The widget's name and description in the widget gallery.
public enum ActivityWidgetGallery {
    public static var name: Text { Text("widget.gallery.name", bundle: .module) }
    public static var description: Text { Text("widget.gallery.description", bundle: .module) }
}
