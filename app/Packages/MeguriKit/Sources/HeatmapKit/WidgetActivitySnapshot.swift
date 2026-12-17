import Foundation
#if os(macOS)
import Security
#endif

/// The file the app writes to the App Group for the Home Screen widget
/// (`stats/widget-families` F0, the interim file noted in `stats/widget-snapshot`):
/// the Home scope's review counts, today's date, the current and the longest streak. Integers only and
/// no wall-clock field, so unchanged data always gives the same bytes.
public nonisolated struct WidgetActivitySnapshot: Codable, Sendable, Equatable {
    public static let schemaVersion = 1
    public static let fileName = "widget-activity.json"
    public static let widgetKind = "ReviewActivity"
    /// 52 full weeks and the current one.
    public static let dayCount = 53 * 7
    public static let dayLength: Int64 = 86_400

    /// The App Group the app and the widget share. Mac ad hoc builds still name it in
    /// Info.plist but have no entitlement, so neither process may look up its container.
    public static func appGroupIdentifier(bundle: Bundle = .main) -> String? {
        let configured = (bundle.object(forInfoDictionaryKey: "MeguriAppGroupIdentifier") as? String).flatMap { $0.isEmpty ? nil : $0 }
        #if os(macOS)
        guard configured != nil, let task = SecTaskCreateFromSelf(nil) else { return nil }
        let groups = SecTaskCopyValueForEntitlement(task, "com.apple.security.application-groups" as CFString, nil) as? [String]
        return macAppGroupIdentifier(configured: configured, entitledGroups: groups)
        #else
        return configured
        #endif
    }

    #if os(macOS)
    /// Pure eligibility decision, shared by app publishing and extension reads.
    static func macAppGroupIdentifier(configured: String?, entitledGroups: [String]?) -> String? {
        guard let configured, !configured.isEmpty, entitledGroups?.contains(configured) == true else { return nil }
        return configured
    }
    #endif

    /// Where the file lives in the shared App Group container, or nil without one.
    public static func appGroupFile(bundle: Bundle = .main) -> URL? {
        appGroupIdentifier(bundle: bundle)
            .flatMap { FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: $0) }?
            .appending(path: fileName)
    }

    public nonisolated enum State: String, Codable, Sendable {
        case ready
        /// The Home scope has no review at all.
        case noHistory = "no-history"
    }

    /// A Gregorian date and its weekday, 1 Sunday to 7 Saturday as `Calendar` numbers them.
    public nonisolated struct Day: Codable, Sendable, Equatable {
        public var year: Int
        public var month: Int
        public var day: Int
        public var weekday: Int
        public init(year: Int, month: Int, day: Int, weekday: Int) {
            self.year = year; self.month = month; self.day = day; self.weekday = weekday
        }
    }

    public var schema: Int
    public var state: State
    /// The heatmap's today when the file was written.
    public var today: Day
    /// The locale's first weekday, as `Calendar` numbers weekdays.
    public var firstWeekday: Int
    /// Epoch seconds at which the next day starts.
    public var nextDayAt: Int64
    /// Reviews per day; index = days before `today`.
    public var counts: [UInt32]
    /// The current streak on `today`.
    public var streak: Int
    /// The longest streak in the whole history; absent from a file written before it was added.
    public var longestStreak: Int?

    public init(state: State, today: Day, firstWeekday: Int, nextDayAt: Int64, counts: [UInt32], streak: Int,
                longestStreak: Int? = nil) {
        schema = Self.schemaVersion
        self.state = state; self.today = today; self.firstWeekday = firstWeekday
        self.nextDayAt = nextDayAt; self.counts = counts; self.streak = streak; self.longestStreak = longestStreak
    }

    /// Compact JSON with sorted keys: the same snapshot always gives the same bytes.
    public func encoded() -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        return (try? encoder.encode(self)) ?? Data()
    }

    /// The snapshot in `data`, or nil for a file this version cannot read.
    public static func decode(_ data: Data) -> Self? {
        guard let snapshot = try? JSONDecoder().decode(Self.self, from: data),
              snapshot.schema == schemaVersion else { return nil }
        return snapshot
    }

    /// How many days have started since the file was written, at `instant` (epoch seconds):
    /// 0 before `nextDayAt`, then one more every `dayLength`.
    public func boundariesPassed(at instant: Int64) -> Int {
        guard instant >= nextDayAt else { return 0 }
        return Int((instant - nextDayAt) / Self.dayLength) + 1
    }

    /// The snapshot as it reads `days` days later with no review meanwhile: the counts move
    /// back, today and the next boundary move on, and the streak lasts as far as it can.
    public func shifted(by days: Int) -> Self {
        guard days > 0 else { return self }
        var next = self
        let kept = counts.prefix(max(0, Self.dayCount - days))
        next.counts = [UInt32](repeating: 0, count: min(days, Self.dayCount)) + kept
        next.today = today.adding(days)
        next.nextDayAt = nextDayAt + Int64(days) * Self.dayLength
        next.streak = ActivityStreak.after(boundaries: days, current: streak, studiedToday: (counts.first ?? 0) > 0)
        return next
    }
}

extension WidgetActivitySnapshot.Day {
    /// The date `days` later, by the proleptic Gregorian calendar.
    nonisolated func adding(_ days: Int) -> Self {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .gmt
        let weekday = ((weekday - 1 + days) % 7 + 7) % 7 + 1
        guard let start = calendar.date(from: DateComponents(year: year, month: month, day: day)),
              let later = calendar.date(byAdding: .day, value: days, to: start) else {
            return Self(year: year, month: month, day: day, weekday: weekday)
        }
        let parts = calendar.dateComponents([.year, .month, .day], from: later)
        return Self(year: parts.year ?? year, month: parts.month ?? month, day: parts.day ?? day, weekday: weekday)
    }
}
