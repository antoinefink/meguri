internal import MeguriCoreBindings
import Instrumentation

/// One scope's review counts for the activity heatmap (`stats/activity-heatmap` AH6).
public struct ActivityDays: Sendable, Hashable {
    /// A calendar date (proleptic Gregorian) and its weekday, 1 Sunday to 7 Saturday as `Calendar` numbers them.
    public struct Day: Sendable, Hashable {
        public let year: Int
        public let month: Int
        public let day: Int
        public let weekday: Int
        public init(year: Int, month: Int, day: Int, weekday: Int) {
            self.year = year; self.month = month; self.day = day; self.weekday = weekday
        }
    }

    /// AH10: the rest of the day's count is review.
    public struct Split: Sendable, Hashable {
        public let new: UInt32
        public let learning: UInt32
        public init(new: UInt32, learning: UInt32) {
            self.new = new; self.learning = learning
        }
        public static let none = Split(new: 0, learning: 0)
    }

    public let generation: UInt64
    /// The scheduler day number the counts were taken for.
    public let schedulerDay: UInt32
    /// The instant the next scheduler day starts, epoch seconds.
    public let nextDayAt: Int64
    /// The date of day 0.
    public let today: Day
    /// Reviews per day; index = days ago, 0 (today) to 370.
    public let counts: [UInt32]
    /// All studied days when requested by Mac Home. Missing days are zero only
    /// when this is non-nil; a bounded result does not claim older coverage.
    public let history: [Int: UInt32]?
    /// Days ago → split; missing days have no new or learning reviews.
    public let splits: [Int: Split]

    public init(generation: UInt64, schedulerDay: UInt32, nextDayAt: Int64, today: Day, counts: [UInt32], history: [Int: UInt32]? = nil, splits: [Int: Split] = [:]) {
        self.generation = generation; self.schedulerDay = schedulerDay; self.nextDayAt = nextDayAt
        self.today = today; self.counts = counts; self.history = history; self.splits = splits
    }

    init(_ raw: MeguriCoreBindings.ActivityCounts) {
        self.init(generation: raw.generation, schedulerDay: raw.schedulerDay, nextDayAt: raw.boundarySecs,
                  today: Day(year: Int(raw.dayZeroYear), month: Int(raw.dayZeroMonth), day: Int(raw.dayZeroDay),
                             weekday: Int(raw.dayZeroWeekday) + 1),
                  counts: raw.perDay, splits: Dictionary(raw.splits.compactMap { day in
                      Int(exactly: day.daysAgo).map { ($0, Split(new: day.new, learning: day.learning)) }
                  }, uniquingKeysWith: { _, last in last }))
    }

    init(_ raw: MeguriCoreBindings.ActivityHistoryCounts) {
        let window = ActivityDays(raw.window)
        let history = Dictionary(raw.history.compactMap { day in
            Int(exactly: day.daysAgo).map { ($0, day.count) }
        }, uniquingKeysWith: { _, last in last })
        self.init(generation: window.generation, schedulerDay: window.schedulerDay, nextDayAt: window.nextDayAt,
                  today: window.today, counts: window.counts, history: history, splits: window.splits)
    }
}

public protocol ActivityService: Sendable {
    /// The whole collection (`deckID` nil) or a deck and its subdecks.
    func heatmap(deckID: Int64?) async throws(BridgeError) -> ActivityDays
    /// Optional all-history capability for Mac Home. Older conformers remain bounded.
    func heatmapHistory(deckID: Int64?) async throws(BridgeError) -> ActivityDays
    /// AH10.1: existing cards answered on this day of the displayed result, ascending.
    func dayCards(deckID: Int64?, daysAgo: Int, nextDayAt: Int64) async throws(BridgeError) -> [Int64]
}

extension ActivityService {
    public func dayCards(deckID: Int64?, daysAgo: Int, nextDayAt: Int64) async throws(BridgeError) -> [Int64] {
        []
    }

    public func heatmapHistory(deckID: Int64?) async throws(BridgeError) -> ActivityDays {
        try await heatmap(deckID: deckID)
    }
}

/// Reads on the query lane and the core's query reader, never the interactive lane or the
/// writer's ops (only the day clock's own rollover check, when the day has changed, may
/// wait for the writer, as the deck counts do). A request cancelled while it waits for
/// the lane never reaches the core.
public struct CoreActivityService: ActivityService {
    public init() {}
    public func heatmap(deckID: Int64?) async throws(BridgeError) -> ActivityDays {
        if Task.isCancelled { throw .cancelled }
        return try await QueryLane.shared.call(.activityHeatmap) {
            if Task.isCancelled { throw BridgeError.cancelled }
            return ActivityDays(try activityHeatmap(deckId: deckID))
        }
    }
    public func heatmapHistory(deckID: Int64?) async throws(BridgeError) -> ActivityDays {
        if Task.isCancelled { throw .cancelled }
        return try await QueryLane.shared.call(.activityHeatmapHistory) {
            if Task.isCancelled { throw BridgeError.cancelled }
            return ActivityDays(try activityHeatmapHistory(deckId: deckID))
        }
    }
    public func dayCards(deckID: Int64?, daysAgo: Int, nextDayAt: Int64) async throws(BridgeError) -> [Int64] {
        if Task.isCancelled { throw .cancelled }
        guard let day = Int64(exactly: daysAgo), day >= 0 else { return [] }
        return try await QueryLane.shared.call(.activityDayCards) {
            if Task.isCancelled { throw BridgeError.cancelled }
            return try activityDayCards(deckId: deckID, daysAgo: day, nextDayAt: nextDayAt)
        }
    }
}

/// Today's answers for the Today page (`stats/studied-today` T12): N6's
/// answers and time for today, and for the seven scheduler days ending today.
public struct StudiedToday: Sendable, Hashable {
    public let answers: UInt64
    /// The different cards today's answers are for.
    public let cards: UInt64
    public let timeMilliseconds: Int64
    public let recentAnswers: UInt64
    public let recentTimeMilliseconds: Int64
    public let generation: UInt64

    public init(answers: UInt64, cards: UInt64, timeMilliseconds: Int64, recentAnswers: UInt64,
                recentTimeMilliseconds: Int64, generation: UInt64 = 0) {
        self.answers = answers; self.cards = cards; self.timeMilliseconds = timeMilliseconds
        self.recentAnswers = recentAnswers; self.recentTimeMilliseconds = recentTimeMilliseconds
        self.generation = generation
    }

    init(_ raw: MeguriCoreBindings.StudiedTodayNumbers) {
        self.init(answers: raw.answers, cards: raw.cards, timeMilliseconds: raw.timeMs, recentAnswers: raw.recentAnswers,
                  recentTimeMilliseconds: raw.recentTimeMs, generation: raw.generation)
    }
}

public protocol StudiedTodayService: Sendable {
    func numbers() async throws(BridgeError) -> StudiedToday
}

/// Reads on the query lane and the core's query reader, as the heatmap does.
public struct CoreStudiedTodayService: StudiedTodayService {
    public init() {}
    public func numbers() async throws(BridgeError) -> StudiedToday {
        if Task.isCancelled { throw .cancelled }
        return try await QueryLane.shared.call(.studiedTodayNumbers) {
            if Task.isCancelled { throw BridgeError.cancelled }
            return StudiedToday(try studiedTodayNumbers())
        }
    }
}
