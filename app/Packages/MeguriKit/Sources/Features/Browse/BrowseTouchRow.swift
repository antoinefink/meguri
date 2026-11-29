import AppModel
import CoreBridge
import Foundation

/// The touch list's columns (V14.3): the Sort Field, then what the second line
/// shows, then the due date. Cards: the Answer and the card type; Notes: the
/// note type and the number of cards (`browser/columns` C8's Cards column).
enum BrowseTouchColumns {
    static let rows: [BrowseMode: [String]] = [.cards: ["noteFld", "answer", "template", "cardDue"],
                                               .notes: ["noteFld", "note", "template", "cardDue"]]
}

/// What one two-line row of the touch list shows (V14.3): the Sort Field as
/// its title; under it the Answer and the card type joined with " · " (Notes:
/// the note type and "<k> cards"); trailing, the due date. A cell not read
/// yet is left out, so the line never shows a dangling separator.
nonisolated struct BrowseTouchRowText: Equatable {
    var title: String
    var subtitle: String
    var trailing: String
    /// A suspended or buried row reads in the secondary colour.
    var dimmed: Bool

    init(row: BrowseShownRow, columns: [String], mode: BrowseMode, cardCount: (Int) -> String) {
        func cell(_ key: String) -> BrowseShownCell? {
            guard let index = columns.firstIndex(of: key), row.cells.indices.contains(index) else { return nil }
            return row.cells[index]
        }
        title = Self.text(cell("noteFld")) ?? ""
        var parts: [String] = []
        if mode == .cards {
            if let answer = Self.text(cell("answer")), !answer.isEmpty { parts.append(answer) }
            if let type = Self.text(cell("template")), !type.isEmpty { parts.append(type) }
        } else {
            if let type = Self.text(cell("note")), !type.isEmpty { parts.append(type) }
            if let count = Self.text(cell("template")), let n = Int(count.filter(\.isNumber)) { parts.append(cardCount(n)) }
        }
        subtitle = parts.joined(separator: " · ")
        trailing = Self.text(cell("cardDue")) ?? ""
        dimmed = row.isDimmed
    }

    /// A cell's words: text and values as they are shown; nothing for a cell
    /// with no words (media, pending, empty, no field).
    static func text(_ cell: BrowseShownCell?) -> String? {
        switch cell {
        case .text(let text), .value(let text): text
        case .deck(let name, _, _): name
        default: nil
        }
    }
}
