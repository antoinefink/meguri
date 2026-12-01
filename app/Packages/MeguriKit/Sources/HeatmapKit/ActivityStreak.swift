/// The current study streak (`stats/statistics-page` S7.5): days with reviews in a row,
/// ending today, or ending yesterday while today has no review yet. Shared by the
/// Statistics page and the Home Screen widget's file, so both count it alike.
public nonisolated enum ActivityStreak {
    /// - Parameter studied: whether the day `daysAgo` days before today has a review.
    public static func current(_ studied: (_ daysAgo: Int) -> Bool) -> Int {
        var day = studied(0) ? 0 : 1
        var streak = 0
        while studied(day) {
            streak += 1
            day += 1
        }
        return streak
    }

    /// The longest run of consecutive days among `days` (each a day number, in either
    /// direction), anywhere in history: the Statistics page's and the widget's longest streak.
    public static func longest(_ days: some Sequence<Int>) -> Int {
        var longest = 0, run = 0
        var previous: Int?
        for day in Set(days).sorted() {
            run = previous == day - 1 ? run + 1 : 1
            longest = max(longest, run)
            previous = day
        }
        return longest
    }

    /// The streak once `boundaries` more days have started, with no review meanwhile:
    /// unchanged on the first new day after a day with reviews, otherwise broken.
    static func after(boundaries: Int, current: Int, studiedToday: Bool) -> Int {
        switch boundaries {
        case ...0: current
        case 1: studiedToday ? current : 0
        default: 0
        }
    }
}
