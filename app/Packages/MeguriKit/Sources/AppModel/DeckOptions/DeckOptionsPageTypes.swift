import CoreBridge
import Foundation

/// Every option the Deck Options page shows (`sched/deck-options` O3 through
/// O17): the three rows a deck can override on the main page, then each
/// section page's options in O3's order.
public nonisolated enum DeckOptionsPageRow: String, Sendable, Hashable, CaseIterable, Codable {
    case newPerDay, reviewsPerDay, desiredRetention
    case learnSteps, insertOrder
    case relearnSteps, minimumLapseInterval, leechThreshold, leechAction
    case newGatherPriority, newSortOrder, newMix, interdayLearningMix, reviewOrder
    case buryNew, buryReviews, buryInterdayLearning
    case disableAutoplay, skipQuestionWhenReplayingAnswer
    case secondsToShowQuestion, secondsToShowAnswer, waitForAudio, questionAction, answerAction
    case maximumInterval, historicalRetention, ignoreRevlogsBefore
    case newCardsIgnoreReviewLimit, applyAllParentLimits, loadBalancer

    /// How a row is edited.
    public nonisolated enum Kind: Sendable, Hashable {
        /// A whole number typed in a field.
        case integer
        /// Seconds with a decimal, 0 meaning off (Auto Advance).
        case seconds
        /// A fraction typed and shown as a percentage.
        case percent
        /// O5's step text.
        case steps
        /// One of the core's ordered choices.
        case choice
        case toggle
        /// Ignore cards reviewed before: a date text, empty for none.
        case date
    }

    public var kind: Kind {
        switch self {
        case .newPerDay, .reviewsPerDay, .minimumLapseInterval, .leechThreshold, .maximumInterval: .integer
        case .secondsToShowQuestion, .secondsToShowAnswer: .seconds
        case .desiredRetention, .historicalRetention: .percent
        case .learnSteps, .relearnSteps: .steps
        case .insertOrder, .leechAction, .newGatherPriority, .newSortOrder, .newMix, .interdayLearningMix, .reviewOrder,
             .questionAction, .answerAction: .choice
        case .buryNew, .buryReviews, .buryInterdayLearning, .disableAutoplay, .skipQuestionWhenReplayingAnswer, .waitForAudio,
             .newCardsIgnoreReviewLimit, .applyAllParentLimits, .loadBalancer: .toggle
        case .ignoreRevlogsBefore: .date
        }
    }

    /// The core's field: the preset option, or the global key.
    public var field: OptionField {
        switch self {
        case .newPerDay: .newPerDay
        case .reviewsPerDay: .reviewsPerDay
        case .desiredRetention: .desiredRetention
        case .learnSteps: .learnSteps
        case .insertOrder: .newCardInsertOrder
        case .relearnSteps: .relearnSteps
        case .minimumLapseInterval: .minimumLapseInterval
        case .leechThreshold: .leechThreshold
        case .leechAction: .leechAction
        case .newGatherPriority: .newCardGatherPriority
        case .newSortOrder: .newCardSortOrder
        case .newMix: .newMix
        case .interdayLearningMix: .interdayLearningMix
        case .reviewOrder: .reviewOrder
        case .buryNew: .buryNew
        case .buryReviews: .buryReviews
        case .buryInterdayLearning: .buryInterdayLearning
        case .disableAutoplay: .disableAutoplay
        case .skipQuestionWhenReplayingAnswer: .skipQuestionWhenReplayingAnswer
        case .secondsToShowQuestion: .secondsToShowQuestion
        case .secondsToShowAnswer: .secondsToShowAnswer
        case .waitForAudio: .waitForAudio
        case .questionAction: .questionAction
        case .answerAction: .answerAction
        case .maximumInterval: .maximumReviewInterval
        case .historicalRetention: .historicalRetention
        case .ignoreRevlogsBefore: .ignoreRevlogsBeforeDate
        case .newCardsIgnoreReviewLimit: .newCardsIgnoreReviewLimit
        case .applyAllParentLimits: .applyAllParentLimits
        case .loadBalancer: .loadBalancerEnabled
        }
    }

    /// The three collection-wide options (R735), shown with "Global".
    public var global: Bool { self == .newCardsIgnoreReviewLimit || self == .applyAllParentLimits || self == .loadBalancer }

    /// The rows a deck can override with its own value (owner's pick 2C).
    public static let scoped: [Self] = [.newPerDay, .reviewsPerDay, .desiredRetention]
    public var isScoped: Bool { Self.scoped.contains(self) }

    /// The deck's own This-deck value of a scoped row (`sched/presets` D1).
    public var deckField: OptionField? {
        switch self {
        case .newPerDay: .newLimit
        case .reviewsPerDay: .reviewLimit
        case .desiredRetention: .deckDesiredRetention
        default: nil
        }
    }

    /// The deck's Today-only limit of a limit row; Desired Retention has none.
    public var todayField: OptionField? {
        switch self {
        case .newPerDay: .newLimitToday
        case .reviewsPerDay: .reviewLimitToday
        default: nil
        }
    }

    /// Rows whose value is typed in a text field.
    public var isTextual: Bool {
        switch kind {
        case .integer, .seconds, .percent, .steps: true
        case .choice, .toggle, .date: false
        }
    }
    public static var textual: [Self] { allCases.filter(\.isTextual) }

    /// The row an O4 issue of `field` shows under: a deck value's issues show
    /// under the row it overrides. Nil for a field the page does not show.
    public init?(issueField field: OptionField) {
        switch field {
        case .newLimit, .newLimitToday: self = .newPerDay
        case .reviewLimit, .reviewLimitToday: self = .reviewsPerDay
        case .deckDesiredRetention: self = .desiredRetention
        default:
            guard let row = Self.allCases.first(where: { $0.field == field }) else { return nil }
            self = row
        }
    }

    /// The section page that holds the row; nil for the main page's rows.
    public var section: DeckOptionsSection? { DeckOptionsSection.allCases.first { $0.rows.contains(self) } }
}

/// The section pages, in the order of their rows on the main page (owner's
/// pick 3B: Anki's sections, K2's names).
public nonisolated enum DeckOptionsSection: String, Sendable, Hashable, CaseIterable, Codable {
    case newCards, lapses, displayOrder, burying, audio, autoAdvance, advanced

    public var rows: [DeckOptionsPageRow] {
        switch self {
        case .newCards: [.learnSteps, .insertOrder]
        case .lapses: [.relearnSteps, .minimumLapseInterval, .leechThreshold, .leechAction]
        case .displayOrder: [.newGatherPriority, .newSortOrder, .newMix, .interdayLearningMix, .reviewOrder]
        case .burying: [.buryNew, .buryReviews, .buryInterdayLearning]
        case .audio: [.disableAutoplay, .skipQuestionWhenReplayingAnswer]
        case .autoAdvance: [.secondsToShowQuestion, .secondsToShowAnswer, .waitForAudio, .questionAction, .answerAction]
        case .advanced: [.maximumInterval, .historicalRetention, .ignoreRevlogsBefore,
                         .newCardsIgnoreReviewLimit, .applyAllParentLimits, .loadBalancer]
        }
    }
}

/// Where a scoped row's value in force comes from (2C).
public nonisolated enum DeckOptionsScope: Sendable, Hashable {
    /// The selected preset's value; editing it changes the shared preset.
    case preset
    /// The deck's own value; editing it leaves the preset as it is.
    case thisDeck
    /// A Today-only limit stored for today (another client set it): shown, never edited.
    case todayOnly
}

/// Why Save is unavailable while the draft has changes (owner's pick 4A),
/// from the first condition that holds.
public nonisolated enum DeckOptionsSaveBlocker: Sendable, Hashable {
    case errors, sync, collection, review, undo, export, transfer, otherChange
}

/// `sched/memory-state` M5's count for an ignore date.
public nonisolated struct DeckOptionsIgnoreCount: Sendable, Hashable {
    public let included: UInt64
    public let total: UInt64
    public let warning: Bool
    public init(included: UInt64, total: UInt64, warning: Bool) {
        self.included = included; self.total = total; self.warning = warning
    }
}

/// One preset as the page shows it.
public nonisolated struct DeckOptionsPagePreset: Sendable, Hashable, Identifiable {
    public let id: Int64
    public let name: String
    /// Normal decks whose stored preset this is (O2 item 1).
    public let storedUseCount: UInt64
    /// The preset's options as the core reads them (O2), with the draft's edits.
    public var values: [OptionField: OptionValue]
    /// O5.2's text of each steps field, written by the core.
    public var stepsText: [OptionField: String]

    public init(id: Int64, name: String, storedUseCount: UInt64, values: [OptionField: OptionValue],
                stepsText: [OptionField: String] = [:]) {
        self.id = id; self.name = name; self.storedUseCount = storedUseCount
        self.values = values; self.stepsText = stepsText
    }

    /// The main page's three values and the Display Order choices; any other
    /// option goes in `values`.
    public init(id: Int64, name: String, storedUseCount: UInt64, newPerDay: Double, reviewsPerDay: Double,
                desiredRetention: Double, displayOrder: [DeckOptionsPageRow: Int32] = [:],
                values other: [OptionField: OptionValue] = [:], stepsText: [OptionField: String] = [:]) {
        var values = other
        values[.newPerDay] = .number(newPerDay); values[.reviewsPerDay] = .number(reviewsPerDay)
        values[.desiredRetention] = .number(desiredRetention)
        for (row, value) in displayOrder { values[row.field] = .number(Double(value)) }
        self.init(id: id, name: name, storedUseCount: storedUseCount, values: values, stepsText: stepsText)
    }

    public func number(_ row: DeckOptionsPageRow) -> Double? {
        if case .number(let value)? = values[row.field] { value } else { nil }
    }
    public var newPerDay: Double { number(.newPerDay) ?? 0 }
    public var reviewsPerDay: Double { number(.reviewsPerDay) ?? 0 }
    public var desiredRetention: Double { number(.desiredRetention) ?? 0 }
    /// A choice row's value.
    public func choice(_ row: DeckOptionsPageRow) -> Int32? { number(row).flatMap(Int32.init(exactly:)) }
}

/// What the core read gives the page (O2), as plain values.
public nonisolated struct DeckOptionsPageSnapshot: Sendable, Hashable {
    public let deckID: Int64
    /// The deck's name in human form (`A::B`); views join its components with " › ".
    public let deckName: String
    /// The deck's stored `config_id` (O1), which may name no preset.
    public let assignedPreset: Int64
    public let openingPreset: Int64
    /// O2 item 2: `config_id` names no preset; the page opened on Default.
    public let presetMissing: Bool
    /// O2's order.
    public let presets: [DeckOptionsPagePreset]
    /// The three global options (O2 item 4).
    public let globals: [OptionField: OptionValue]
    /// The deck's This-deck values of the scoped rows (O2 item 3).
    public let deckValues: [DeckOptionsPageRow: Double]
    /// The deck's Today-only limits that are active today (O2 item 3).
    public let todayValues: [DeckOptionsPageRow: Double]
    /// Each numeric row's editor range (O3), from the core's metadata.
    public let ranges: [DeckOptionsPageRow: ClosedRange<Double>]
    /// Each choice row's values in menu order (O2 item 5).
    public let choices: [DeckOptionsPageRow: [Int32]]
    /// Today's date as the core writes it (O1), the ignore date's upper bound.
    public let todayDate: String
    /// O2 item 7: the count for the opening preset's stored ignore date.
    public let ignoreCount: DeckOptionsIgnoreCount?

    public init(deckID: Int64, deckName: String, assignedPreset: Int64, openingPreset: Int64, presetMissing: Bool = false,
                presets: [DeckOptionsPagePreset], globals: [OptionField: OptionValue] = [:],
                deckValues: [DeckOptionsPageRow: Double] = [:], todayValues: [DeckOptionsPageRow: Double] = [:],
                ranges: [DeckOptionsPageRow: ClosedRange<Double>], choices: [DeckOptionsPageRow: [Int32]] = [:],
                todayDate: String = "", ignoreCount: DeckOptionsIgnoreCount? = nil) {
        self.deckID = deckID; self.deckName = deckName; self.assignedPreset = assignedPreset
        self.openingPreset = openingPreset; self.presetMissing = presetMissing; self.presets = presets
        self.globals = globals; self.deckValues = deckValues; self.todayValues = todayValues
        self.ranges = ranges; self.choices = choices; self.todayDate = todayDate; self.ignoreCount = ignoreCount
    }
}

/// An O4 issue under one of the page's rows.
public nonisolated struct DeckOptionsPageIssue: Sendable, Hashable {
    public let row: DeckOptionsPageRow
    /// The preset the issue belongs to; nil for a deck value's or a row's shared warning (O4.3).
    public let preset: Int64?
    public let code: OptionIssueCode
    public let severity: OptionSeverity
    public let params: [String: String]

    public init(row: DeckOptionsPageRow, preset: Int64?, code: OptionIssueCode, severity: OptionSeverity, params: [String: String] = [:]) {
        self.row = row; self.preset = preset; self.code = code; self.severity = severity; self.params = params
    }

    /// Maps a core issue to its row; nil for a field the page does not show.
    public init?(_ issue: OptionIssue) {
        guard let row = DeckOptionsPageRow(issueField: issue.field) else { return nil }
        self.init(row: row, preset: issue.preset, code: issue.code, severity: issue.severity, params: issue.params)
    }
}

extension OptionValue {
    /// O1's equality: numbers as `f32`, step lists element by element.
    nonisolated func same(as other: OptionValue?) -> Bool {
        switch (self, other) {
        case (.number(let a), .number(let b)?): Float(a) == Float(b)
        case (.steps(let a), .steps(let b)?): a == b
        case (.boolean(let a), .boolean(let b)?): a == b
        case (.text(let a), .text(let b)?): a == b
        case (.none, .none?), (.none, nil): true
        default: false
        }
    }
}
