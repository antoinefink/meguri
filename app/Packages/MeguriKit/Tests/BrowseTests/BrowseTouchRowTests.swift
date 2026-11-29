import AppModel
import CoreBridge
import Foundation
import Testing
@testable import Browse

/// The touch list's two-line rows (`browser/workspace` V14.3): what each line shows.
@Suite struct BrowseTouchRowTests {
    private static let cards = BrowseTouchColumns.rows[.cards]!
    private static let notes = BrowseTouchColumns.rows[.notes]!

    private static func row(_ cells: [BrowseShownCell], suspended: Bool = false) -> BrowseShownRow {
        BrowseShownRow(status: .row, id: 1, noteID: 10,
                       state: BrowseRowState(flag: 0, marked: false, leech: false, suspended: suspended, buried: false, filtered: false),
                       font: nil, sortFieldRightToLeft: false, cells: cells)
    }

    private static func counted(_ n: Int) -> String { n == 1 ? "1 card" : "\(n) cards" }

    @Test func aCardsRowShowsTheSortFieldThenTheAnswerAndCardTypeThenTheDueDate() {
        let text = BrowseTouchRowText(row: Self.row([.text("Front A"), .text("Back A"), .text("Card 1"), .value("Today")]),
                                      columns: Self.cards, mode: .cards, cardCount: Self.counted)
        #expect(text == BrowseTouchRowText.expected(title: "Front A", subtitle: "Back A · Card 1", trailing: "Today", dimmed: false))
    }

    @Test func anAnswerNotReadYetLeavesTheCardTypeAlone() {
        let text = BrowseTouchRowText(row: Self.row([.text("Front A"), .pending, .text("Card 1"), .value("3 Dec")]),
                                      columns: Self.cards, mode: .cards, cardCount: Self.counted)
        #expect(text.subtitle == "Card 1")
        #expect(text.trailing == "3 Dec")
    }

    @Test func aNotesRowShowsTheNoteTypeAndItsNumberOfCards() {
        let text = BrowseTouchRowText(row: Self.row([.text("Front A"), .text("Basic"), .value("2"), .value("Tomorrow")]),
                                      columns: Self.notes, mode: .notes, cardCount: Self.counted)
        #expect(text.subtitle == "Basic · 2 cards")
        let one = BrowseTouchRowText(row: Self.row([.text("Front A"), .text("Basic"), .value("1"), .empty]),
                                     columns: Self.notes, mode: .notes, cardCount: Self.counted)
        #expect(one.subtitle == "Basic · 1 card" && one.trailing.isEmpty)
    }

    @Test func aSuspendedRowIsDimmed() {
        let text = BrowseTouchRowText(row: Self.row([.text("Front A"), .empty, .text("Card 1"), .empty], suspended: true),
                                      columns: Self.cards, mode: .cards, cardCount: Self.counted)
        #expect(text.dimmed)
    }

    @Test func aRowReadWithOtherColumnsShowsWhatItHas() {
        // While the list still carries the set's columns (before the touch columns are read), the row
        // shows its Sort Field and due date and leaves out what it does not have.
        let text = BrowseTouchRowText(row: Self.row([.text("Front A"), .text("Card 1"), .deck(name: "Deck", parent: nil, full: "Deck"),
                                                     .value("Today"), .value("1 Dec")]),
                                      columns: ["noteFld", "template", "deck", "cardDue", "cardMod"], mode: .cards, cardCount: Self.counted)
        #expect(text.title == "Front A" && text.subtitle == "Card 1" && text.trailing == "Today")
    }

    /// R15: a row's swipe starts with Unsuspend when only Unsuspend applies, Suspend otherwise.
    @Test func theSwipeOffersUnsuspendOnlyForASuspendedRow() {
        func state(_ shown: Bool) -> BrowseCommandState { BrowseCommandState(shown: shown, enabled: shown, count: 1, asks: false) }
        #expect(BrowseTouchSwipe.suspendCommand(suspend: state(false), unsuspend: state(true)) == .unsuspend)
        #expect(BrowseTouchSwipe.suspendCommand(suspend: state(true), unsuspend: state(false)) == .suspend)
        #expect(BrowseTouchSwipe.suspendCommand(suspend: state(true), unsuspend: state(true)) == .suspend)
    }
}

private extension BrowseTouchRowText {
    static func expected(title: String, subtitle: String, trailing: String, dimmed: Bool) -> BrowseTouchRowText {
        var text = BrowseTouchRowText(row: BrowseShownRow(status: .row, id: nil, noteID: nil, state: nil, font: nil,
                                                          sortFieldRightToLeft: false, cells: []),
                                      columns: [], mode: .cards, cardCount: { _ in "" })
        text.title = title; text.subtitle = subtitle; text.trailing = trailing; text.dimmed = dimmed
        return text
    }
}
