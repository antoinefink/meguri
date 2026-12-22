@testable import AppModel
import CoreBridge
import Foundation
import Testing
@testable import Editor
#if os(macOS)
import AppKit
#endif

// U273 on the real core, through ReviewCollection: the inspector reads the
// selected row's note and its cards, a save writes only the field changed,
// to that note, as one step Edit › Undo names "Edit Note" (V8.3), the row's
// cell changes in place and stays selected, and Undo and Redo bring the
// fields back into the page. A save with nothing changed writes nothing
// (W4). The field page is the test's own (no WebKit); the rest is the app's.
extension ReviewCollectionStartupTests {
    /// The production More dispatch over a real result set. Only B's pure
    /// inspector note read is held; the Core command backend stays live.
    @Test func browseNoteMenuHeldNextReadCannotDeleteEitherSingleCardNoteOnTheRealCore() async throws {
        try await withInspectorOwner(singleCardOnly: true) { owner in
            let held = HeldNoteInspectorBackend()
            let browse = BrowseModel(backend: CoreBrowseBackend(), inspectorBackend: held)
            let inspector = browse.inspector, results = browse.results, commands = browse.commands
            let page = FakePage(), notes = CoreNoteService(), undo = owner.collectionUndo
            // Runs on throws from #require or the bounded barrier as well.
            // Release the read before the outer fixture closes its Core host.
            defer { held.release(); browse.collectionReplaced() }
            inspector.makeRuntime = { draft, _ in FakeFieldRuntime(draft: draft, page: page) }
            commands.stepRecorded = { seq, title in undo.name(step: seq, title) }
            results.run(FilterQuery(text: "kerrow"), mode: .cards)
            try await pollUntil { results.list?.count == 2 && results.row(at: 1) != nil }
            results.select([0])
            try await pollUntil { inspector.noteActionTarget() != nil && inspector.note?.runtime?.editable == true }
            let first = try #require(inspector.noteActionTarget()), shownA = try #require(inspector.note)
            let a = try await notes.readNote(id: shownA.noteID)
            let bID = try #require(results.row(at: 1)?.noteID)
            let b = try await notes.readNote(id: bID)
            #expect(a.fields == ["kerrow a", "x"] && b.fields == ["kerrow b", "x"])
            #expect(try await notes.noteCards(noteId: a.id).count == 1)
            #expect(try await notes.noteCards(noteId: b.id).count == 1)
            held.hold = bID
            results.step(by: 1)
            // Explicit test-controlled barrier, bounded by pollUntil; no yield
            // loop guesses whether the inspector has entered B's read.
            try await pollUntil { held.entered }
            #expect(results.currentIndex == 1 && results.selection == [1] && inspector.note === shownA)
            #expect(results.list?.handle == first.target.handle && results.list?.revision == first.target.revision)
            #expect(inspector.noteActionTarget() == nil && !inspector.admitsNoteAction(first))
            #expect(!inspector.performNoteAction(.delete, on: first))
            #expect(!inspector.performNoteAction(.delete, on: inspector.noteActionTarget()))
            #expect(commands.deleteQuestion == nil && !commands.busy)
            #expect(try await notes.readNote(id: a.id) == a)
            #expect(try await notes.readNote(id: b.id) == b)

            held.release()
            try await pollUntil { inspector.note?.noteID == bID && inspector.noteActionTarget() != nil
                                  && inspector.note?.runtime?.editable == true }
            #expect(!inspector.performNoteAction(.delete, on: first) && !inspector.admitsNoteAction(first))
            #expect(commands.deleteQuestion == nil && !commands.busy)
            #expect(try await notes.readNote(id: a.id) == a)
            #expect(try await notes.readNote(id: b.id) == b)

            // Positive control: fresh B uses that very same admission/dispatch,
            // deletes only B without a question (V8.2), and real Undo restores B.
            let fresh = try #require(inspector.noteActionTarget())
            let bCardID = try #require(inspector.note?.card?.id)
            try #require(inspector.performNoteAction(.delete, on: fresh))
            try await pollUntil { !commands.busy }
            #expect(commands.deleteQuestion == nil && commands.failed == nil)
            #expect(try await notes.readNote(id: a.id) == a)
            do {
                _ = try await notes.readNote(id: b.id)
                Issue.record("fresh B capture should delete B")
            } catch let error as BridgeError {
                #expect(error == .noteNotFound(id: b.id))
            }
            await undo.refreshNow()
            try #require(undo.canUndo && undo.undoName == "Delete Note")
            undo.undo()
            try await pollUntil { !undo.busy && undo.redoName == "Delete Note" }
            #expect(try await notes.readNote(id: a.id) == a)
            #expect(try await notes.readNote(id: b.id) == b)
            #expect(try await notes.noteCards(noteId: b.id).map(\.id) == [bCardID])
        }
    }

    @Test func browseInspectorSavesAnEditAsOneEditNoteStepOnTheRealCore() async throws {
        try await withInspectorOwner { owner in
            let browse = owner.browse, results = browse.results, inspector = browse.inspector, undo = owner.collectionUndo
            let page = FakePage()
            inspector.makeRuntime = { draft, _ in FakeFieldRuntime(draft: draft, page: page) }
            @MainActor func sortField(_ index: Int) -> String? {
                guard let row = results.row(at: index), let column = results.list?.columns.firstIndex(of: "noteFld"),
                      row.cells.indices.contains(column), case .text(let text) = row.cells[column] else { return nil }
                return text
            }

            // The second card of the two-card note, in Cards mode: its note, both cards, this one shown.
            results.select([2])
            await waitUntil { inspector.note?.runtime?.editable == true }
            let note = try #require(inspector.note)
            #expect(note.draft.values == ["kerrow c", "x"] && note.cards.count == 2 && note.cards.map(\.ord) == [0, 1])
            let shown = try #require(results.row(at: 2)?.id)
            #expect(note.card?.id == shown)

            // Nothing typed: leaving the row writes nothing (W4).
            let before = try await CoreNoteService().readNote(id: note.noteID), stepBefore = undo.undoName
            results.select([0])
            await waitUntil { inspector.note?.noteID != note.noteID && inspector.note?.runtime?.editable == true }
            #expect(try await CoreNoteService().readNote(id: note.noteID) == before)
            #expect(undo.undoName == stepBefore, "no step was recorded")

            // A field edited, then the focus leaves: one "Edit Note" step; the row's cell follows, still selected.
            let first = try #require(inspector.note)
            let runtime = try #require(first.runtime as? FakeFieldRuntime)
            try await runtime.type(0, "kerrow a, edited")
            runtime.blur()
            await waitUntil { undo.undoName == "Edit Note" && undo.canUndo }
            await waitUntil { sortField(0) == "kerrow a, edited" }
            #expect(results.selection == [0] && inspector.note === first)
            #expect(try await CoreNoteService().readNote(id: first.noteID).fields == ["kerrow a, edited", "x"])

            // Undo puts the stored field back, and the page takes it (W5.2).
            undo.undo(); await undo.waitForCompletion()
            await waitUntil { first.draft.values[0] == "kerrow a" && sortField(0) == "kerrow a" }
            await waitUntil { undo.redoName == "Edit Note" }
            #expect(page.reloads.contains([0]))
            undo.redo(); await undo.waitForCompletion()
            await waitUntil { first.draft.values[0] == "kerrow a, edited" && undo.undoName == "Edit Note" }
        }
    }

    #if os(macOS)
    @Test(arguments: [false, true])
    func browseRichReturnsAndPicturePastePersistThroughTheRealCollectionAndSelection(copiedFile: Bool) async throws {
        try await withInspectorOwner { owner in
            let browse = owner.browse, inspector = browse.inspector
            inspector.makeRuntime = { draft, current in
                let host = try FieldEditorHost(draft: draft, isCurrent: current)
                host.browsing = true
                host.show(media: inspector.media)
                host.webView.frame = CGRect(x: 0, y: 0, width: 500, height: 600)
                BrowseFieldEditingTests.installProbe(host)
                return host
            }
            browse.results.select([0])
            await waitUntil { inspector.note?.runtime?.editable == true }
            let note = try #require(inspector.note)
            let host = try #require(note.runtime as? FieldEditorHost)
            try await BrowseFieldEditingTests.edit(host, """
                select(rich.firstChild, 4);
                key('insertParagraph'); key('insertParagraph'); key('insertParagraph');
                """)
            // The actual idle timer commits these Returns; no source-mode edit
            // or injected draft commit stands in for the field runtime.
            await waitUntil { note.draft.values[0].contains("<div><br></div><div><br></div><div>ow a</div>") }
            #expect(await inspector.flushForBackground())
            let returns = try await CoreNoteService().readNote(id: note.noteID).fields[0]
            #expect(returns == "kerr<div><br></div><div><br></div><div>ow a</div>")

            let bitmap = try BrowseFieldEditingTests.bitmap(.png)
            let asPNG = (try? await CoreEditorServices().pasteImagesAsPNG()) ?? false
            let sourceRoot = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
            try FileManager.default.createDirectory(at: sourceRoot, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: sourceRoot) }
            let sourceFile = sourceRoot.appending(path: "Synthetic & 100%.PNG")
            try bitmap.write(to: sourceFile)
            let encoded: FieldPicturePaste
            if copiedFile { encoded = FieldPicturePaste(name: "synthetic & 100%.png", bytes: bitmap) }
            else { encoded = try FieldPicturePaste.encode(bitmap, asPNG: asPNG) }
            let board = NSPasteboard(name: .init(UUID().uuidString))
            host.picturePasteboard = board
            if copiedFile { board.writeObjects([sourceFile as NSURL]) }
            else { board.setData(bitmap, forType: .png) }
            defer { board.clearContents() }
            try await BrowseFieldEditingTests.edit(host, "rich.dispatchEvent(new ClipboardEvent('paste', {bubbles:true, cancelable:true}));")
            await waitUntil { note.draft.values[0].contains("<img") }
            #expect(await inspector.flushForBackground())
            let saved = try await CoreNoteService().readNote(id: note.noteID)
            #expect(saved.fields[0] == "kerr<div><br></div><div><br></div><div><img src=\"\(encoded.name)\">ow a</div>")
            #expect(saved.fields[1] == "x")
            let tracked = try await CoreMediaService().trackedNames()
            #expect(tracked.names.contains { $0.name == encoded.name })
            #expect(try Data(contentsOf: tracked.root.appending(path: encoded.name)) == encoded.bytes,
                    "normal collection import, with exact media readback and sync tracking")
            browse.results.select([1])
            await waitUntil { inspector.note?.noteID != note.noteID && inspector.note?.runtime?.editable == true }
            #expect(try await CoreNoteService().readNote(id: try #require(inspector.note).noteID).fields == ["kerrow b", "x"])
            browse.results.select([0])
            await waitUntil { inspector.note?.noteID == note.noteID && inspector.note?.runtime?.editable == true }
            #expect(inspector.note?.draft.values == saved.fields)
            #expect(try await CoreNoteService().readNote(id: note.noteID).fields == saved.fields)
        }
    }
    #endif

    private func waitUntil(_ condition: () -> Bool, sourceLocation: SourceLocation = #_sourceLocation) async {
        for _ in 0..<1_000 where !condition() {
            try? await Task.sleep(for: .milliseconds(10))
        }
        #expect(condition(), sourceLocation: sourceLocation)
    }

    /// Three notes that only this test's search finds: "kerrow a" and
    /// "kerrow b" with one card each, "kerrow c" with two.
    private func withInspectorOwner(singleCardOnly: Bool = false, _ body: @MainActor (ReviewCollection) async throws -> Void) async throws {
        let files = FileManager.default, root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: root.appending(path: "Collection"))
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        // Suites run side by side in one process: its shared preferences hold their Browse mode.
        configuration.deviceDefaults = nil
        configuration.timeZone = TimeZone(secondsFromGMT: 0)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
            providerDirectory: root.appending(path: "synthetic-installation"))
        do {
            await owner.start()
            owner.entry.inspect(try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg")))
            await owner.entry.waitForCompletion()
            owner.entry.confirm(); await owner.entry.waitForCompletion(); await owner.studyPreparation.waitForJob()
            try #require(owner.state == .ready)
            if owner.policy != .ok { await owner.enableFsrs() }
            owner.navigation.dismissSheet()
            let types = CoreNotetypeService(), notes = CoreNoteService()
            let single = try await types.addNotetype(.init(name: "QI One \(UUID().uuidString)", cloze: false, fields: ["Front", "Back"],
                templates: [.init(name: "Forward", front: "{{Front}}", back: "{{Back}}", browserFront: "", browserBack: "")], css: nil))
            let double = try await types.addNotetype(.init(name: "QI Two \(UUID().uuidString)", cloze: false, fields: ["Front", "Back"],
                templates: [.init(name: "Forward", front: "{{Front}}", back: "{{Back}}", browserFront: "", browserBack: ""),
                            .init(name: "Reverse", front: "{{Back}}", back: "{{Front}}", browserFront: "", browserBack: "")],
                css: nil))
            let entries = [(single.id, "kerrow a"), (single.id, "kerrow b"), (double.id, "kerrow c")]
            for (type, front) in entries.prefix(singleCardOnly ? 2 : 3) {
                _ = try await notes.addNote(.init(notetypeId: type, fields: [front, "x"], tags: [], deckId: 1, guid: nil,
                                                  updateAddDefaults: false))
            }
            owner.navigation.select(.section(.browse))
            let browse = owner.browse
            browse.appear()
            await waitUntil { browse.opened && browse.results.list != nil }
            browse.setQuery(FilterQuery(text: "kerrow"))
            let count = singleCardOnly ? 2 : 4
            await waitUntil { browse.results.list?.count == count && browse.results.list?.isComplete == true
                             && browse.results.row(at: count - 1) != nil }
            try #require(browse.results.list?.mode == .cards)
            try await body(owner)
            #expect(await owner.close())
        } catch {
            _ = await owner.close()
            throw error
        }
    }
}

/// A decorator holding just one note read; every other read and every save
/// uses the production inspector backend. A defer always resumes its waiter.
@MainActor private final class HeldNoteInspectorBackend: BrowseInspectorBackend {
    private let base = CoreBrowseInspectorBackend()
    var hold: Int64?
    private(set) var entered = false
    private var waiting: CheckedContinuation<Void, Never>?

    func release() {
        hold = nil
        let waiter = waiting
        waiting = nil
        waiter?.resume()
    }

    func note(_ id: Int64) async throws -> NoteRecord {
        if id == hold {
            await withCheckedContinuation { waiting = $0; entered = true }
        }
        return try await base.note(id)
    }
    func notetype(_ id: Int64) async throws -> NotetypeRecord { try await base.notetype(id) }
    func cards(ofNote id: Int64) async throws -> [NoteCard] { try await base.cards(ofNote: id) }
    func deckNames() async throws -> [DeckNameEntry] { try await base.deckNames() }
    func save(_ patch: NoteFieldPatch) async throws -> NoteMutation { try await base.save(patch) }
}
