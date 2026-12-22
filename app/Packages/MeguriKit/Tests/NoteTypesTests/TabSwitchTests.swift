#if os(macOS)
import AppKit
@_spi(MeguriTestHooks) @testable import AppModel
import Testing
@testable import NoteTypes

/// Switching Fields and Cards on the Mac only shows the other tab (N22.2):
/// neither tab nor the toolbar is built again, and the control stays put.
@MainActor @Suite(.serialized) struct TabSwitchTests {
    @Test func switchingKeepsBothTabsAndTheToolbar() async throws {
        let hosted = HostedNoteTypes()
        defer { hosted.close() }
        try await hosted.open()
        let table = try #require(fieldsTable(hosted))
        let items = try toolbar(hosted)
        #expect(items.count == 2, "Fields | Cards, and the shown tab's toggle")

        hosted.model.tab = .cards
        try await hosted.settle()
        let editor = try #require(hosted.views(CodeTextView.self).first)
        #expect(fieldsTable(hosted) == nil && table.window == nil, "The tab off screen is out of the window: no keys, drops or VoiceOver")
        try expectSame(toolbar(hosted), items)

        hosted.model.tab = .fields
        try await hosted.settle()
        #expect(fieldsTable(hosted) === table)
        #expect(editor.window == nil && hosted.views(CodeTextView.self).isEmpty)
        try expectSame(toolbar(hosted), items)

        hosted.model.tab = .cards
        try await hosted.settle()
        #expect(hosted.views(CodeTextView.self).first === editor)
    }

    /// What changed while a tab was off screen shows in it.
    @Test func theTabOffScreenFollowsTheModel() async throws {
        let hosted = HostedNoteTypes()
        defer { hosted.close() }
        try await hosted.open()
        hosted.model.tab = .cards
        try await hosted.settle()
        hosted.model.tab = .fields
        try await hosted.settle()
        hosted.model.setText(3, card: 0, part: .front, "{{Typed while away}}")
        hosted.model.tab = .cards
        try await hosted.settle()
        #expect(hosted.views(CodeTextView.self).first?.string == "{{Typed while away}}")
        try await hosted.open(1)
        #expect(hosted.views(CodeTextView.self).first?.string == hosted.model.draft(1)?.text(0, .front))
    }

    /// The preview reads and renders only on the Cards tab, though its page is kept.
    @Test func thePreviewRestsBehindTheFieldsTab() async throws {
        let hosted = HostedNoteTypes(size: CGSize(width: 1_800, height: 800))
        defer { hosted.close() }
        hosted.model.preview.requested = true
        try await hosted.open()
        #expect(!hosted.model.preview.visible)
        hosted.model.tab = .cards
        try await hosted.settle()
        #expect(hosted.model.preview.visible)
        hosted.model.tab = .fields
        try await hosted.settle()
        #expect(!hosted.model.preview.visible)
        hosted.model.tab = .cards
        try await hosted.settle()
        #expect(hosted.model.preview.visible)
        hosted.model.hasCollection = { false }
        hosted.model.invalidate()
        try await hosted.settle()
        #expect(!hosted.model.preview.visible, "The section closed")
    }

    /// The name being renamed has the keys with all of it selected, and the list has them back afterwards.
    @Test func renamingTakesTheKeysAndGivesThemBack() async throws {
        let hosted = HostedNoteTypes()
        defer { hosted.close() }
        try await hosted.open()
        hosted.model.startRenamingType(3)
        try await hosted.settle()
        var editor = try #require(hosted.window.firstResponder as? NSTextView)
        #expect(editor.string == "Vocabulary with a Long Name")
        #expect(editor.selectedRange() == NSRange(location: 0, length: (editor.string as NSString).length))
        editor.insertText("Dropped", replacementRange: editor.selectedRange())
        editor.doCommand(by: #selector(NSResponder.cancelOperation(_:)))
        try await hosted.settle()
        #expect(hosted.model.renamingType == nil && hosted.model.item(3)?.name == "Vocabulary with a Long Name")
        #expect(hosted.window.firstResponder is NSTableView, "Return on the row works again")

        hosted.model.startRenamingType(3)
        try await hosted.settle()
        editor = try #require(hosted.window.firstResponder as? NSTextView)
        editor.insertText("Words", replacementRange: editor.selectedRange())
        editor.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        try await hosted.settle()
        #expect(hosted.model.renamingType == nil && hosted.backend.renames == ["Words"])
        #expect(hosted.window.firstResponder is NSTableView)
    }

    @Test func aFieldNameBeingTypedIsKeptOnTheWayToCards() async throws {
        let hosted = HostedNoteTypes()
        defer { hosted.close() }
        try await hosted.open()
        let row = try #require(hosted.model.draft(3)?.rows[1].id)
        hosted.model.renaming = row
        try await hosted.settle()
        let editor = try #require(hosted.window.firstResponder as? NSTextView)
        editor.insertText("Kana", replacementRange: editor.selectedRange())
        try await hosted.settle()
        #expect(hosted.model.renaming == row && hosted.model.draft(3)?.rows[1].name == "Reading")
        hosted.model.tab = .cards
        try await hosted.settle()
        #expect(hosted.model.draft(3)?.rows[1].name == "Kana")
        #expect(hosted.model.renaming == nil)
    }

    @Test(arguments: [NoteTypesModel.Tab.fields, .cards]) func aRenameInsideATabTakesTheKeys(tab: NoteTypesModel.Tab) async throws {
        let hosted = HostedNoteTypes()
        defer { hosted.close() }
        try await hosted.open()
        hosted.model.tab = tab
        try await hosted.settle()
        let draft = try #require(hosted.model.draft(3))
        if tab == .fields { hosted.model.renaming = draft.rows[1].id } else { hosted.model.renamingCard = draft.keptCardRows[1].id }
        try await hosted.settle()
        let editor = try #require(hosted.window.firstResponder as? NSTextView)
        #expect(editor.string == (tab == .fields ? "Reading" : "Card 2"))
    }

    /// The inspector narrows the section on the Fields tab; the Cards page off
    /// screen does not follow, so its preview neither folds nor is built again.
    @Test func theInspectorDoesNotFoldTheCardsPage() async throws {
        let hosted = HostedNoteTypes(size: CGSize(width: 1_440, height: 800))
        defer { hosted.close() }
        hosted.model.preview.requested = true
        hosted.model.inspectorShown = true
        try await hosted.open()
        // The Cards page is built by now, off screen, beside the open inspector.
        try await hosted.settle()
        #expect(hosted.model.preview.fits)
        for tab in [NoteTypesModel.Tab.cards, .fields, .cards] {
            hosted.model.tab = tab
            for look in 0..<20 {
                // The first looks come before a layout asked for here.
                if look > 3 { hosted.window.layoutIfNeeded() }
                #expect(hosted.model.preview.fits, "on the way to \(tab)")
                try await Task.sleep(for: .milliseconds(5))
            }
        }
    }

    private struct Item: Equatable {
        let id: String
        let frame: CGRect
    }

    private func expectSame(_ now: [Item], _ before: [Item]) {
        #expect(now.map(\.id) == before.map(\.id))
        // The system measures the title again on the first switch: 2 points here.
        for (now, before) in zip(now, before) { #expect(abs(now.frame.minX - before.frame.minX) <= 2 && now.frame.size == before.frame.size) }
    }

    private func toolbar(_ hosted: HostedNoteTypes) throws -> [Item] {
        try #require(hosted.window.toolbar).items.compactMap { item in
            item.view.map { Item(id: item.itemIdentifier.rawValue, frame: $0.convert($0.bounds, to: nil)) }
        }
    }

    private func fieldsTable(_ hosted: HostedNoteTypes) -> NSTableView? {
        hosted.views(NSTableView.self).first { $0.tableColumns.count == 4 }
    }
}
#endif
