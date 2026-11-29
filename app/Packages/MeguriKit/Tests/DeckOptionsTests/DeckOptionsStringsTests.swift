import AppModel
import Foundation
import Testing
@testable import DeckOptions

/// `decks/deck-options-strings` K6 and K10 (U232's String Catalog test for the page's keys).
@Suite struct DeckOptionsStringsTests {
    private let english = Locale(identifier: "en_US")

    @Test func presetMenuItemsAndFooterPluralizeOnTheCountAndGroupIt() {
        #expect(DeckOptionsStrings.usedBy(name: "Default", count: 1, locale: english) == "Default (used by 1 deck)")
        #expect(DeckOptionsStrings.usedBy(name: "Test", count: 0, locale: english) == "Test (used by 0 decks)")
        #expect(DeckOptionsStrings.usedBy(name: "Languages", count: 1234, locale: english) == "Languages (used by 1,234 decks)")
        #expect(DeckOptionsStrings.presetFooter(count: 1, locale: english) == "Used by this deck only.")
        #expect(DeckOptionsStrings.presetFooter(count: 3, locale: english) == "Used by 3 decks. Changes apply to all of them.")
        #expect(DeckOptionsStrings.presetFooter(count: 1234, locale: english)
            == "Used by 1,234 decks. Changes apply to all of them.")
    }

    @Test func pageTextsAreK10s() {
        let bundle = DeckOptionsStrings.bundle
        let expected = [
            "deckOptions.v1.title": "Deck Options", "deckOptions.v1.preset": "Preset",
            "deckOptions.v1.section.dailyLimits": "Daily Limits", "deckOptions.v1.newPerDay": "New Cards per Day",
            "deckOptions.v1.reviewsPerDay": "Maximum Reviews per Day", "deckOptions.v1.section.memory": "Memory",
            "deckOptions.v1.desiredRetention": "Desired Retention",
            "deckOptions.v1.desiredRetentionFooter": "How likely you are to remember a card when it comes back.",
            "deckOptions.v1.save": "Save", "deckOptions.discard.title": "Discard changes?",
            "deckOptions.discard.discard": "Discard", "deckOptions.discard.keepEditing": "Keep Editing",
        ]
        for (key, value) in expected {
            #expect(bundle.localizedString(forKey: key, value: "missing", table: nil) == value, "\(key)")
        }
        #expect(DeckOptionsStrings.path("Languages::Japanese::Kanji") == "Languages › Japanese › Kanji")
    }

    @Test func displayOrderLabelsAndChoiceMappingMatchK3AndK5() {
        let lists: [(DeckOptionsPageRow, [Int32], [String])] = [
            (.newGatherPriority, [0, 5, 1, 2, 3, 4],
             ["Deck", "Deck, then random notes", "Ascending position", "Descending position", "Random notes", "Random cards"]),
            (.newSortOrder, [0, 1, 2, 3, 4],
             ["Card type, then order gathered", "Order gathered", "Card type, then random", "Random note, then card type", "Random"]),
            (.newMix, [0, 1, 2], ["Mix with reviews", "Show after reviews", "Show before reviews"]),
            (.interdayLearningMix, [0, 1, 2], ["Mix with reviews", "Show after reviews", "Show before reviews"]),
            (.reviewOrder, [0, 1, 2, 3, 4, 6, 5, 7, 11, 12, 8, 9, 10],
             ["Due date, then random", "Due date, then deck", "Deck, then due date", "Ascending intervals", "Descending intervals",
              "Easy cards first", "Difficult cards first", "Ascending retrievability", "Descending retrievability",
              "Relative overdueness", "Random", "Order added", "Latest added first"]),
        ]
        #expect(lists.map { $0.0 } == DeckOptionsSection.displayOrder.rows)
        for (row, values, expected) in lists {
            let labels = values.map { value in
                DeckOptionsStrings.bundle.localizedString(forKey: DeckOptionsStrings.choiceCatalogKey(row, value: value),
                    value: "missing", table: nil)
            }
            #expect(labels == expected)
        }
        let expected = [
            "deckOptions.section.displayOrder": "Display Order",
            "deckOptions.option.newGatherPriority": "New card gather order", "deckOptions.option.newSortOrder": "New card sort order",
            "deckOptions.option.newMix": "New/review order", "deckOptions.option.interdayLearningMix": "Interday learning/review order",
            "deckOptions.option.reviewOrder": "Review sort order", "deckOptions.preset.new": "New Preset",
            "deckOptions.preset.newTitle": "New Preset", "deckOptions.preset.name": "Name", "deckOptions.preset.create": "Create",
            "deckOptions.preset.createFailed": "The preset could not be prepared. Cancel to return to your options.",
            "deckOptions.preset.validationFailed": "The preset was prepared, but its options could not be checked. Save to try again.",
        ]
        for (key, text) in expected {
            #expect(DeckOptionsStrings.bundle.localizedString(forKey: key, value: "missing", table: nil) == text)
        }
        // N20.9 (changed 2026-11-27 and 2026-11-29): the disclosure, its wrapper, the gathering
        // footer and the "own value" footers are gone.
        for key in ["deckOptions.disclosure.advanced", "deckOptions.displayOrder.footer", "deckOptions.disclosure.expanded",
                    "deckOptions.disclosure.collapsed", "deckOptions.v1.ownLimits", "deckOptions.v1.ownRetention"] {
            #expect(DeckOptionsStrings.bundle.localizedString(forKey: key, value: "missing", table: nil) == "missing", "\(key)")
        }
    }

    /// N20.9 (changed 2026-11-27): each row's help names the row, says what it
    /// does, and explains every choice of K5's list, in the menu's order.
    @Test func displayOrderHelpCoversEveryChoiceOfEveryRow() {
        let bundle = DeckOptionsStrings.bundle
        func text(_ key: String) -> String { bundle.localizedString(forKey: key, value: "missing", table: nil) }
        let intros: [DeckOptionsPageRow: String] = [
            .newGatherPriority: "Sets which new cards go into the daily limit. Cards added earlier usually have a lower position.",
            .newSortOrder: "Sets the order in which the gathered new cards appear.",
            .newMix: "Sets where new cards appear among the reviews. Interday learning cards count as reviews here.",
            .interdayLearningMix: "An interday learning card is a learning or relearning card whose current step ends on a later day. "
                + "This option sets where these cards appear among the reviews.",
            .reviewOrder: "Sets the order of the reviews. Interday learning cards use the same order.",
        ]
        let lines: [(DeckOptionsPageRow, [Int32: String])] = [
            (.newGatherPriority, [
                0: "Takes one deck at a time, in deck list order. In each deck, the lowest position comes first.",
                5: "Takes one deck at a time, in deck list order. In each deck, the notes are in random order.",
                1: "Takes the lowest position first, from the deck and all its subdecks together.",
                2: "Takes the highest position first, from the deck and all its subdecks together.",
                3: "Takes notes in random order from the deck and all its subdecks. The cards of one note stay together.",
                4: "Takes cards in random order from the deck and all its subdecks."]),
            (.newSortOrder, [
                0: "Shows the cards of the first card type, then of the second, and so on. Cards of one type keep the gather order.",
                1: "Shows the cards in the gather order.",
                2: "Shows the cards of the first card type, then of the second, and so on. Cards of one type are in random order.",
                3: "Shows the notes in random order. The cards of one note stay together, in card type order.",
                4: "Shows the gathered cards in random order."]),
            (.newMix, [
                0: "Spreads the new cards evenly between the reviews.",
                1: "Shows all reviews first, then the new cards.",
                2: "Shows all new cards first, then the reviews."]),
            (.interdayLearningMix, [
                0: "Spreads these cards evenly between the reviews.",
                1: "Shows all reviews first, then these cards.",
                2: "Shows these cards first, then the reviews."]),
            (.reviewOrder, [
                0: "Shows the earliest due date first. Cards due on the same day are in random order.",
                1: "Shows the earliest due date first. Cards due on the same day are in deck list order.",
                2: "Shows one deck at a time, in deck list order. In each deck, the earliest due date comes first.",
                3: "Shows the cards with the shortest interval first.",
                4: "Shows the cards with the longest interval first.",
                6: "Shows the cards with the lowest difficulty first.",
                5: "Shows the cards with the highest difficulty first.",
                7: "Shows first the cards that you are least likely to remember now.",
                11: "Shows first the cards that you are most likely to remember now.",
                12: "Shows first the cards that are most overdue relative to their interval.",
                8: "Shows the cards in random order.",
                9: "Shows the cards of the oldest notes first.",
                10: "Shows the cards of the newest notes first."]),
        ]
        #expect(lines.map { $0.0 } == DeckOptionsSection.displayOrder.rows)
        for (row, explanations) in lines {
            #expect(text(DeckOptionsStrings.helpIntroKey(row)) == intros[row], "\(row)")
            for (value, explanation) in explanations {
                let key = DeckOptionsStrings.helpChoiceKey(row, value: value)
                #expect(key.map(text) == explanation, "\(row) \(value)")
            }
        }
        // A value the core might add without a label has no help line.
        #expect(DeckOptionsStrings.helpChoiceKey(.reviewOrder, value: 99) == nil)
        #expect(text("deckOptions.help.choice %@ %@") == "%1$@: %2$@")
        #expect(DeckOptionsStrings.helpLabel(.newGatherPriority, locale: english) == "Help: New card gather order")
        #expect(DeckOptionsStrings.helpLabel(.interdayLearningMix, locale: english) == "Help: Interday learning/review order")
    }

    @Test func issueTextsNameTheRangeInTheRowsUnit() {
        let limit = DeckOptionsPageIssue(row: .newPerDay, preset: 1, code: .outOfRange, severity: .error)
        #expect(DeckOptionsStrings.issue(limit, range: 0...9999, locale: english) == "Enter a number from 0 to 9,999.")
        let retention = DeckOptionsPageIssue(row: .desiredRetention, preset: 1, code: .outOfRange, severity: .error)
        #expect(DeckOptionsStrings.issue(retention, range: 0.7...0.99, locale: english) == "Enter a percentage from 70% to 99%.")
        let reviews = DeckOptionsPageIssue(row: .reviewsPerDay, preset: 1, code: .reviewsBelowTenTimesNew,
            severity: .warning, params: ["expected": "500"])
        #expect(DeckOptionsStrings.issue(reviews, range: nil, locale: english)
            == "Use 500 or more reviews per day to keep up with your new cards.")
    }

    /// K10 (2026-11-29): the scope captions, status rows, summaries and the section pages' texts.
    @Test func redesignTextsAreK10sAndTheSectionPagesUseK2K3AndK5() {
        func text(_ key: String) -> String { DeckOptionsStrings.bundle.localizedString(forKey: key, value: "missing", table: nil) }
        #expect(DeckOptionsStrings.scopeCaption(.preset, value: 20, presetValue: 20, kind: .integer, locale: english) == "Preset value")
        #expect(DeckOptionsStrings.scopeCaption(.thisDeck, value: 20, presetValue: 20, kind: .integer, locale: english) == "This deck only")
        #expect(DeckOptionsStrings.scopeCaption(.thisDeck, value: 5, presetValue: 1234, kind: .integer, locale: english)
            == "This deck only · preset is 1,234")
        #expect(DeckOptionsStrings.scopeCaption(.todayOnly, value: 50, presetValue: 20, kind: .integer, locale: english)
            == "Today only · preset is 20")
        #expect(DeckOptionsStrings.scopeCaption(.thisDeck, value: 0.85, presetValue: 0.9, kind: .percent, locale: english)
            == "This deck only · preset is 90%")
        #expect(DeckOptionsStrings.usePreset(20, kind: .integer, locale: english) == "Use Preset Value (20)")
        #expect(text("deckOptions.scope.useThisDeck") == "This deck only")
        let blockers: [DeckOptionsSaveBlocker: String] = [.errors: "Correct the errors to save.", .sync: "Waiting for sync to finish.",
            .collection: "Waiting for the collection to be ready.", .review: "Waiting for the review to end.",
            .undo: "Waiting for Undo to finish.", .export: "Waiting for the export to finish.",
            .transfer: "Waiting for the transfer to finish.", .otherChange: "Waiting for another change to finish."]
        for (blocker, line) in blockers { #expect(DeckOptionsStrings.blocker(blocker, locale: english) == line) }
        let plain = ["deckOptions.scope.preset": "Preset value", "deckOptions.scope.todayOnly": "Today only",
            "deckOptions.changed.reload": "Reload", "deckOptions.changed.keepEditing": "Keep Editing",
            "deckOptions.saveFailed.invalid": "Some options are not valid, so nothing was saved.",
            "deckOptions.summary.on": "On", "deckOptions.summary.off": "Off", "deckOptions.summary.some": "Some",
            "deckOptions.summary.none": "None", "deckOptions.summary.hasError": "Contains an error",
            "deckOptions.seconds.off": "Off", "deckOptions.ignoreDate": "Date",
            "deckOptions.insertOrder.footer": "When you save a new insertion order, the new cards of every deck that uses this preset are sorted again.",
            "deckOptions.burying.footer": "Siblings are other cards made from the same note. A buried sibling returns the next day.",
            "deckOptions.issue.stepsOneDayOrMore": "A step of a day or more keeps the card in learning until a later day.",
            "deckOptions.issue.maxIntervalShort": "A short maximum interval brings cards back more often than needed.",
            "deckOptions.issue.maxIntervalShort.strong": "A maximum interval this short brings cards back much more often than needed.",
            "deckOptions.issue.invalidDate": "Choose a valid date.", "deckOptions.issue.dateInFuture": "Choose today or an earlier date.",
            "deckOptions.issue.invalidChoice": "Choose one of the listed options."]
        for (key, value) in plain { #expect(text(key) == value, "\(key)") }
        let zero = DeckOptionsPageIssue(row: .relearnSteps, preset: 1, code: .stepZero, severity: .error, params: ["token": "0m"])
        let negative = DeckOptionsPageIssue(row: .relearnSteps, preset: 1, code: .stepNegative, severity: .error, params: ["token": "-5"])
        let long = DeckOptionsPageIssue(row: .relearnSteps, preset: 1, code: .stepTooLong, severity: .error, params: ["token": "99999999d"])
        #expect(DeckOptionsStrings.issue(zero, range: nil, locale: english) == "“0m” is not a step: a step can’t be zero.")
        #expect(DeckOptionsStrings.issue(negative, range: nil, locale: english) == "“-5” is not a step: a step can’t be negative.")
        #expect(DeckOptionsStrings.issue(long, range: nil, locale: english) == "“99999999d” is too long for a step.")
        #expect(text("deckOptions.changed.title") == "These options were changed elsewhere.")
        #expect(text("deckOptions.preset.missing") == "This deck’s preset is missing. Saving gives it the selected preset.")
        #expect(DeckOptionsStrings.ignoreCount(.init(included: 1200, total: 4000, warning: false), locale: english)
            == "1,200 of 4,000 cards included")
        #expect(DeckOptionsStrings.ignoreCount(.init(included: 1, total: 1, warning: false), locale: english) == "1 of 1 card included")
        let sections: [DeckOptionsSection: String] = [.newCards: "New Cards", .lapses: "Lapses", .displayOrder: "Display Order",
            .burying: "Burying", .audio: "Audio", .autoAdvance: "Auto Advance", .advanced: "Advanced"]
        for (section, name) in sections { #expect(text("deckOptions.section." + section.rawValue) == name) }
        // Every option and choice of the section pages has its name, and every choice row its help.
        for section in DeckOptionsSection.allCases {
            for row in section.rows {
                #expect(text(DeckOptionsStrings.optionCatalogKey(row)) != "missing", "\(row)")
            }
        }
        #expect(text("deckOptions.option.disableAutoplay") == "Don’t play audio automatically")
        #expect(text("deckOptions.option.loadBalancer") == "Load balancer")
        let choices: [DeckOptionsPageRow: [Int32: String]] = [
            .insertOrder: [0: "Sequential (oldest cards first)", 1: "Random"], .leechAction: [0: "Suspend Card", 1: "Tag Only"],
            .questionAction: [0: "Show Answer", 1: "Show Reminder"],
            .answerAction: [0: "Bury Card", 1: "Answer Again", 2: "Answer Good", 3: "Answer Hard", 4: "Show Reminder"],
        ]
        for (row, labels) in choices {
            #expect(text(DeckOptionsStrings.helpIntroKey(row)) != "missing", "\(row)")
            for (value, label) in labels {
                #expect(text(DeckOptionsStrings.choiceCatalogKey(row, value: value)) == label)
                #expect(DeckOptionsStrings.helpChoiceKey(row, value: value).map(text).map { $0 != "missing" } == true, "\(row) \(value)")
            }
        }
        let steps = DeckOptionsPageIssue(row: .learnSteps, preset: 1, code: .stepMalformed, severity: .error, params: ["token": "5x"])
        #expect(DeckOptionsStrings.issue(steps, range: nil, locale: english)
            == "“5x” is not a step. Use a whole number with s, m, h or d, such as 10m.")
    }

    /// K10 (2026-11-29 follow-up): a line under each Advanced option, the unit
    /// after Maximum interval, the All Decks group, and the withdrawn keys.
    @Test func advancedDescriptionsUnitAndAllDecksGroupAreK10s() {
        func text(_ key: String) -> String { DeckOptionsStrings.bundle.localizedString(forKey: key, value: "missing", table: nil) }
        let descriptions: [DeckOptionsPageRow: String] = [
            .maximumInterval: "The longest time Meguri sets between two reviews of a card.",
            .historicalRetention: "The share of cards you remembered in the past. Meguri uses it only where a card’s early reviews are missing or ignored.",
            .ignoreRevlogsBefore: "Meguri ignores reviews from before this date when it works out how well you remember each card.",
            .newCardsIgnoreReviewLimit: "When off, new cards count toward Maximum Reviews per Day.",
            .applyAllParentLimits: "When on, the limits of parent decks also apply when you study a subdeck.",
            .loadBalancer: "Spreads your reviews more evenly over the days. When you answer a card, Meguri picks a nearby day with fewer cards due.",
        ]
        #expect(Set(descriptions.keys) == Set(DeckOptionsSection.advanced.rows), "Every Advanced option has its line")
        for (row, line) in descriptions {
            #expect(DeckOptionsStrings.descriptionCatalogKey(row).map(text) == line, "\(row)")
        }
        // The other pages keep their rows as they are.
        for section in DeckOptionsSection.allCases where section != .advanced {
            for row in section.rows { #expect(DeckOptionsStrings.descriptionCatalogKey(row) == nil, "\(row)") }
        }
        #expect(DeckOptionsStrings.unit(.maximumInterval, value: 1, locale: english) == "day")
        #expect(DeckOptionsStrings.unit(.maximumInterval, value: 36500, locale: english) == "days")
        #expect(DeckOptionsStrings.unit(.maximumInterval, value: 0, locale: english) == "days")
        #expect(DeckOptionsStrings.unit(.maximumInterval, value: nil, locale: english) == "days")
        #expect(DeckOptionsStrings.unit(.maximumInterval, value: 1e300, locale: english) == "days", "A value too large for Int")
        #expect(DeckOptionsStrings.unit(.minimumLapseInterval, value: 1, locale: english) == nil, "Only Maximum interval shows a unit")
        #expect(text("deckOptions.allDecks.header") == "All Decks")
        #expect(text("deckOptions.allDecks.footer") == "These three apply to every deck, not only to decks that use this preset.")
        #expect(text("deckOptions.allDecks.hint") == "Applies to every deck.")
        // Withdrawn 2026-11-29: the Advanced row's summary and the per-row "Global" text.
        for key in ["deckOptions.summary.days", "deckOptions.global", "deckOptions.option.global %@ %@"] {
            #expect(text(key) == "missing", "\(key) left the catalog")
        }
    }
}
