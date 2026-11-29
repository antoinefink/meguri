import AppModel
import CoreBridge
import Foundation
import SwiftUI

/// The page's formatted strings (`decks/deck-options-strings` K2 to K7 and K10).
public enum DeckOptionsStrings {
    /// The DeckOptions String Catalog's bundle.
    static var bundle: Bundle { .module }

    /// A deck path as the interface shows it, its components joined with " › " (N20.3).
    public static func path(_ name: String) -> String {
        name.components(separatedBy: "::").joined(separator: " \u{203A} ")
    }

    /// A row's label: K10's title case for the main page's three, K3's names on the section pages.
    static func optionCatalogKey(_ row: DeckOptionsPageRow) -> String {
        switch row {
        case .newPerDay: "deckOptions.v1.newPerDay"
        case .reviewsPerDay: "deckOptions.v1.reviewsPerDay"
        case .desiredRetention: "deckOptions.v1.desiredRetention"
        default: "deckOptions.option." + row.rawValue
        }
    }
    static func optionKey(_ row: DeckOptionsPageRow) -> LocalizedStringKey { LocalizedStringKey(optionCatalogKey(row)) }
    static func optionName(_ row: DeckOptionsPageRow, locale: Locale) -> String {
        String(localized: String.LocalizationValue(optionCatalogKey(row)), bundle: .module, locale: locale)
    }

    /// K2's section name.
    static func sectionKey(_ section: DeckOptionsSection) -> LocalizedStringKey {
        LocalizedStringKey("deckOptions.section." + section.rawValue)
    }

    /// K10's line under an Advanced option's label, saying what it does (the
    /// owner's pick of 2026-11-29); nil for the options of the other pages.
    static func descriptionCatalogKey(_ row: DeckOptionsPageRow) -> String? {
        DeckOptionsSection.advanced.rows.contains(row) ? "deckOptions.description." + row.rawValue : nil
    }

    /// The unit after a field, chosen by the draft's value: "days" or "day" for Maximum interval (K10).
    static func unit(_ row: DeckOptionsPageRow, value: Double?, locale: Locale) -> String? {
        guard row == .maximumInterval else { return nil }
        // Any value but exactly 1 takes "days"; a value too large for Int does too.
        let count = value.flatMap { Int(exactly: $0.rounded(.towardZero)) } ?? 0
        return String(localized: "deckOptions.unit.days", defaultValue: "\(count)", bundle: .module, locale: locale)
    }

    /// Only label mapping lives here; the core supplies values and menu order.
    static func choiceKey(_ row: DeckOptionsPageRow, value: Int32) -> LocalizedStringKey {
        LocalizedStringKey(choiceCatalogKey(row, value: value))
    }

    static func choiceCatalogKey(_ row: DeckOptionsPageRow, value: Int32) -> String {
        choiceName(row, value: value).map { "deckOptions." + $0 } ?? "deckOptions.displayOrder.unavailable"
    }

    static func choiceLabel(_ row: DeckOptionsPageRow, value: Int32, locale: Locale) -> String {
        String(localized: String.LocalizationValue(choiceCatalogKey(row, value: value)), bundle: .module, locale: locale)
    }

    /// The help's sentence on what a choice row does (N20.9).
    static func helpIntroKey(_ row: DeckOptionsPageRow) -> String {
        "deckOptions.help." + row.rawValue
    }

    /// The help's explanation of one choice, per row: the two mix rows share
    /// their choice labels but not their explanations. Nil for a value with
    /// no label, which the help leaves out.
    static func helpChoiceKey(_ row: DeckOptionsPageRow, value: Int32) -> String? {
        guard let name = choiceName(row, value: value), let choice = name.split(separator: ".").last else { return nil }
        return "deckOptions.help.\(row.rawValue).\(choice)"
    }

    /// The help button's accessibility label and Mac tooltip, naming its row.
    static func helpLabel(_ row: DeckOptionsPageRow, locale: Locale) -> String {
        let name = optionName(row, locale: locale)
        return String(localized: "deckOptions.help.label", defaultValue: "Help: \(name)", bundle: .module, locale: locale)
    }

    private static func choiceName(_ row: DeckOptionsPageRow, value: Int32) -> String? {
        let keys: [Int32: String]
        switch row {
        case .insertOrder: keys = [0: "insertOrder.sequential", 1: "insertOrder.random"]
        case .leechAction: keys = [0: "leechAction.suspend", 1: "leechAction.tagOnly"]
        case .newGatherPriority:
            keys = [0: "gather.deck", 5: "gather.deckThenRandomNotes", 1: "gather.ascendingPosition",
                    2: "gather.descendingPosition", 3: "gather.randomNotes", 4: "gather.randomCards"]
        case .newSortOrder:
            keys = [0: "newSort.cardTypeThenGathered", 1: "newSort.gathered", 2: "newSort.cardTypeThenRandom",
                    3: "newSort.randomNoteThenCardType", 4: "newSort.random"]
        case .newMix, .interdayLearningMix:
            keys = [0: "mix.mixWithReviews", 1: "mix.afterReviews", 2: "mix.beforeReviews"]
        case .reviewOrder:
            keys = [0: "reviewSort.dueThenRandom", 1: "reviewSort.dueThenDeck", 2: "reviewSort.deckThenDue",
                    3: "reviewSort.ascendingIntervals", 4: "reviewSort.descendingIntervals", 6: "reviewSort.easyFirst",
                    5: "reviewSort.difficultFirst", 7: "reviewSort.ascendingRetrievability",
                    11: "reviewSort.descendingRetrievability", 12: "reviewSort.relativeOverdueness",
                    8: "reviewSort.random", 9: "reviewSort.added", 10: "reviewSort.latestAddedFirst"]
        case .questionAction: keys = [0: "questionAction.showAnswer", 1: "questionAction.showReminder"]
        case .answerAction:
            keys = [0: "answerAction.buryCard", 1: "answerAction.answerAgain", 2: "answerAction.answerGood",
                    3: "answerAction.answerHard", 4: "answerAction.showReminder"]
        default: return nil
        }
        return keys[value]
    }

    /// K6: "Default (used by 6 decks)", the count grouped in the locale's format.
    public static func usedBy(name: String, count: UInt64, locale: Locale) -> String {
        let grouped = count.formatted(.number.locale(locale))
        let plural = Int(clamping: count)
        return String(localized: "deckOptions.preset.usedBy", defaultValue: "\(name) (used by \(plural) \(grouped))",
            bundle: .module, locale: locale)
    }

    /// K10: "Used by N decks. Changes apply to all of them.", or "Used by this deck only." when N is 1.
    public static func presetFooter(count: UInt64, locale: Locale) -> String {
        let grouped = count.formatted(.number.locale(locale))
        let plural = Int(clamping: count)
        return String(localized: "deckOptions.v1.presetFooter", defaultValue: "\(plural) \(grouped)",
            bundle: .module, locale: locale)
    }

    /// 2C's caption under a scoped row's label, naming the preset's value when the deck's own differs.
    public static func scopeCaption(_ scope: DeckOptionsScope, value: Double?, presetValue: Double?,
                                    kind: DeckOptionsPageRow.Kind, locale: Locale) -> String {
        let differs = value.flatMap { own in presetValue.map { Float($0) != Float(own) } } ?? false
        let preset = presetValue.map { DeckOptionsPageModel.format($0, kind: kind, locale: locale) } ?? ""
        switch scope {
        case .preset: return String(localized: "deckOptions.scope.preset", bundle: .module, locale: locale)
        case .thisDeck:
            return differs
                ? String(localized: "deckOptions.scope.thisDeck.differs", defaultValue: "This deck only · preset is \(preset)",
                         bundle: .module, locale: locale)
                : String(localized: "deckOptions.scope.thisDeck", bundle: .module, locale: locale)
        case .todayOnly:
            return differs
                ? String(localized: "deckOptions.scope.todayOnly.differs", defaultValue: "Today only · preset is \(preset)",
                         bundle: .module, locale: locale)
                : String(localized: "deckOptions.scope.todayOnly", bundle: .module, locale: locale)
        }
    }

    /// 2C's menu item "Use Preset Value (20)".
    public static func usePreset(_ presetValue: Double?, kind: DeckOptionsPageRow.Kind, locale: Locale) -> String {
        let preset = presetValue.map { DeckOptionsPageModel.format($0, kind: kind, locale: locale) } ?? ""
        return String(localized: "deckOptions.scope.usePreset", defaultValue: "Use Preset Value (\(preset))",
                      bundle: .module, locale: locale)
    }

    /// 4A's row.
    public static func blocker(_ blocker: DeckOptionsSaveBlocker, locale: Locale) -> String {
        switch blocker {
        case .errors: String(localized: "deckOptions.blocked.errors", bundle: .module, locale: locale)
        case .sync: String(localized: "deckOptions.blocked.sync", bundle: .module, locale: locale)
        case .collection: String(localized: "deckOptions.blocked.collection", bundle: .module, locale: locale)
        case .review: String(localized: "deckOptions.blocked.review", bundle: .module, locale: locale)
        case .undo: String(localized: "deckOptions.blocked.undo", bundle: .module, locale: locale)
        case .export: String(localized: "deckOptions.blocked.export", bundle: .module, locale: locale)
        case .transfer: String(localized: "deckOptions.blocked.transfer", bundle: .module, locale: locale)
        case .otherChange: String(localized: "deckOptions.blocked.otherChange", bundle: .module, locale: locale)
        }
    }

    /// A section row's short summary on the main page (3B). Advanced has none:
    /// one of its six values says little about the page (owner, 2026-11-29).
    @MainActor public static func summary(_ section: DeckOptionsSection, model: DeckOptionsPageModel, locale: Locale) -> String {
        func on() -> String { String(localized: "deckOptions.summary.on", bundle: .module, locale: locale) }
        func off() -> String { String(localized: "deckOptions.summary.off", bundle: .module, locale: locale) }
        func steps(_ row: DeckOptionsPageRow) -> String {
            let text = model.formatted(row)
            return text.isEmpty ? String(localized: "deckOptions.summary.none", bundle: .module, locale: locale) : text
        }
        switch section {
        case .newCards: return steps(.learnSteps)
        case .lapses: return steps(.relearnSteps)
        case .displayOrder: return model.choice(.reviewOrder).map { choiceLabel(.reviewOrder, value: $0, locale: locale) } ?? ""
        case .burying:
            let count = section.rows.filter(model.isOn).count
            if count == 0 { return off() }
            if count == section.rows.count { return on() }
            return String(localized: "deckOptions.summary.some", bundle: .module, locale: locale)
        case .audio: return model.isOn(.disableAutoplay) ? off() : on()
        case .autoAdvance:
            let off = [DeckOptionsPageRow.secondsToShowQuestion, .secondsToShowAnswer].allSatisfy { (model.value($0) ?? 0) == 0 }
            return off ? DeckOptionsStrings.summaryOff(locale) : on()
        case .advanced: return ""
        }
    }
    private static func summaryOff(_ locale: Locale) -> String {
        String(localized: "deckOptions.summary.off", bundle: .module, locale: locale)
    }

    static func hasError(locale: Locale) -> String {
        String(localized: "deckOptions.summary.hasError", bundle: .module, locale: locale)
    }

    /// O2 item 7: "12 of 40 cards included".
    public static func ignoreCount(_ count: DeckOptionsIgnoreCount, locale: Locale) -> String {
        let included = count.included.formatted(.number.locale(locale)), total = count.total.formatted(.number.locale(locale))
        let plural = Int(clamping: count.total)
        return String(localized: "deckOptions.ignoreCount", defaultValue: "\(included) \(plural) \(total)",
                      bundle: .module, locale: locale)
    }

    /// Meguri's wording of an O4 issue (K7).
    public static func issue(_ issue: DeckOptionsPageIssue, range: ClosedRange<Double>?, locale: Locale) -> String {
        let percent = issue.row.kind == .percent
        func bound(_ value: Double) -> String {
            percent ? value.formatted(.percent.precision(.fractionLength(0...2)).locale(locale))
                : value.formatted(.number.locale(locale))
        }
        let token = issue.params["token"] ?? ""
        switch issue.code {
        case .outOfRange:
            let low = bound(range?.lowerBound ?? issue.params["min"].flatMap(Double.init) ?? 0)
            let high = bound(range?.upperBound ?? issue.params["max"].flatMap(Double.init) ?? 0)
            return percent
                ? String(localized: "deckOptions.issue.outOfRange.percent", defaultValue: "\(low) \(high)", bundle: .module, locale: locale)
                : String(localized: "deckOptions.issue.outOfRange.number", defaultValue: "\(low) \(high)", bundle: .module, locale: locale)
        case .notWhole:
            return String(localized: "deckOptions.issue.notWhole", bundle: .module, locale: locale)
        case .invalidChoice:
            return String(localized: "deckOptions.issue.invalidChoice", bundle: .module, locale: locale)
        case .stepMalformed:
            return String(localized: "deckOptions.issue.stepMalformed", defaultValue: "\(token)", bundle: .module, locale: locale)
        case .stepZero:
            return String(localized: "deckOptions.issue.stepZero", defaultValue: "\(token)", bundle: .module, locale: locale)
        case .stepNegative:
            return String(localized: "deckOptions.issue.stepNegative", defaultValue: "\(token)", bundle: .module, locale: locale)
        case .stepTooLong:
            return String(localized: "deckOptions.issue.stepTooLong", defaultValue: "\(token)", bundle: .module, locale: locale)
        case .stepsOneDayOrMore:
            return String(localized: "deckOptions.issue.stepsOneDayOrMore", bundle: .module, locale: locale)
        case .invalidDate:
            return String(localized: "deckOptions.issue.invalidDate", bundle: .module, locale: locale)
        case .dateInFuture:
            return String(localized: "deckOptions.issue.dateInFuture", bundle: .module, locale: locale)
        case .maxIntervalShort:
            return issue.severity == .strongWarning
                ? String(localized: "deckOptions.issue.maxIntervalShort.strong", bundle: .module, locale: locale)
                : String(localized: "deckOptions.issue.maxIntervalShort", bundle: .module, locale: locale)
        case .reviewsBelowTenTimesNew:
            let expected = issue.params["expected"].flatMap(Double.init).map { $0.formatted(.number.locale(locale)) } ?? ""
            return String(localized: "deckOptions.issue.reviewsBelowTenTimesNew", defaultValue: "\(expected)", bundle: .module, locale: locale)
        case .retentionLow:
            return issue.severity == .strongWarning
                ? String(localized: "deckOptions.issue.retentionLow.strong", bundle: .module, locale: locale)
                : String(localized: "deckOptions.issue.retentionLow", bundle: .module, locale: locale)
        case .retentionHigh:
            return issue.severity == .strongWarning
                ? String(localized: "deckOptions.issue.retentionHigh.strong", bundle: .module, locale: locale)
                : String(localized: "deckOptions.issue.retentionHigh", bundle: .module, locale: locale)
        case .answerSecondsHigh:
            // Maximum answer seconds is hidden (O17); a refusal naming it shows the save's alert.
            return String(localized: "deckOptions.saveFailed.invalid", bundle: .module, locale: locale)
        }
    }
}
