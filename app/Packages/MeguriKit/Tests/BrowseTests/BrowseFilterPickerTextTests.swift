import CoreBridge
import Foundation
import Testing
@testable import Browse

/// The filter picker's and Filter menu's identifiers (`area.screen.element.id`, R1964).
@Suite struct BrowseFilterPickerTextTests {
    @Test func rowIdentifiersKeepASCIINamesAndNeverShareOne() {
        #expect(BrowseFilterPickerText.rowIdentifier("deck:12") == "deck-12")
        #expect(BrowseFilterPickerText.rowIdentifier("currentDeck") == "currentDeck")
        #expect(BrowseFilterPickerText.rowIdentifier("tag:orrin::tavel") == "tag-orrin_3a__3a_tavel")
        // Names that differ only in letters outside ASCII, or in `::` and `-`, stay apart.
        let names = ["tag:日本", "tag:中文", "tag:é", "tag:è", "tag:a::b", "tag:a--b", "tag:a_b", "cardType:Card 1", "cardType:Card_1"]
        let identifiers = names.map(BrowseFilterPickerText.rowIdentifier)
        #expect(Set(identifiers).count == names.count)
        #expect(identifiers.allSatisfy { $0.unicodeScalars.allSatisfy { $0.isASCII && ($0.properties.isAlphabetic || ("0"..."9").contains($0) || $0 == "-" || $0 == "_") } })
    }

    @Test func theFilterMenusShortKindsListEveryValueInT3sOrder() {
        #expect(BrowseFilterMenuText.values(.flag) == (1...7).map { .flag(UInt8($0)) } + [.noFlag, .anyFlag])
        #expect(BrowseFilterMenuText.values(.cardState).count == 6)
        #expect(BrowseFilterMenuText.values(.decks).isEmpty)
        #expect(BrowseFilterMenuText.valueIdentifier(.noFlag) == "0" && BrowseFilterMenuText.valueIdentifier(.anyFlag) == "any")
        #expect(BrowseFilterMenuText.kindIdentifier(.cardState) == "cardState" && BrowseFilterMenuText.kindIdentifier(.decks) == "deck")
    }
}
