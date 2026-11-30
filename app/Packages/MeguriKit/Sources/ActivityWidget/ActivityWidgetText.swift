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
    var label: String { text("widget.accessibility.label") }
    var noReviews: String { text("widget.state.noReviews") }
    var openMeguri: String { text("widget.state.openMeguri") }
}

/// The widget's name and description in the widget gallery.
public enum ActivityWidgetGallery {
    public static var name: Text { Text("widget.gallery.name", bundle: .module) }
    public static var description: Text { Text("widget.gallery.description", bundle: .module) }
}
