import HeatmapKit

/// Sample files for the widget gallery's preview, the placeholder and the snapshot tests:
/// a year of made-up reviews, the same every time.
public nonisolated enum ActivityWidgetSamples {
    /// Reviews every day for the last `streak` days, most days before that, none on the day
    /// before the streak. Monday 30 November 2026, weeks from Sunday.
    public static func snapshot(streak: Int = 23, studiedToday: Bool = true) -> WidgetActivitySnapshot {
        var seed: UInt64 = 20_261_130
        func next() -> Double {
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Double(seed >> 11) / Double(1 << 53)
        }
        let first = studiedToday ? 0 : 1
        let counts: [UInt32] = (0..<WidgetActivitySnapshot.dayCount).map { day in
            let roll = next(), size = next()
            let studied: Bool
            if day < first { studied = false }
            else if day < first + streak { studied = true }
            else if day == first + streak { studied = false }
            else { studied = roll < 0.8 }
            return studied ? UInt32(12 + size * size * 170) : 0
        }
        return WidgetActivitySnapshot(state: .ready, today: .init(year: 2026, month: 11, day: 30, weekday: 2),
                                      firstWeekday: 1, nextDayAt: 1_796_097_600, counts: counts,
                                      streak: streak)
    }

    /// A 23-day streak that includes today.
    public static var typical: WidgetActivitySnapshot { snapshot() }
    /// Nothing today or yesterday: the streak is broken.
    public static var broken: WidgetActivitySnapshot { snapshot(streak: 0, studiedToday: false) }
}
