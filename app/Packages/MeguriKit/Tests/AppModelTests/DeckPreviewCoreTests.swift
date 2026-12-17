@testable import AppModel
import CoreBridge
import Foundation
import Testing

// Shares the production host with the serialized startup suite.
extension ReviewCollectionStartupTests {
    /// `package/deck-preview` D1 to D6 end to end on the real core: a deck
    /// package opened with Meguri shows a preview instead of the sheet; its
    /// rows, search, Notes mode, note and render answer from the package; its
    /// Import opens the sheet on the preview's own session, and the preview
    /// closes once the import is done.
    @Test func deckPackagePreviewsThenImportsItsOwnSession() async throws {
        let files = FileManager.default
        let directory = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: directory) }
        let collection = directory.appending(path: "Collection", directoryHint: .isDirectory)
        try files.createDirectory(at: collection, withIntermediateDirectories: true)
        try files.copyItem(at: #require(Bundle.module.url(forResource: "schema-18", withExtension: "anki2")),
                           to: collection.appending(path: "collection.anki2"))
        let package = directory.appending(path: "Shared Deck.apkg")
        try files.copyItem(at: #require(Bundle.module.url(forResource: "deck-tree", withExtension: "apkg")), to: package)
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: collection)
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        configuration.timeZone = TimeZone(secondsFromGMT: 0)
        let sync = SyncCoordinator(directory: collection, defaults: nil)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), sync: sync,
            providerDirectory: directory.appending(path: "synthetic-installation", directoryHint: .isDirectory))
        await owner.start()
        do {
            try #require(owner.state == .ready)
            owner.deckImport.progressDelay = .zero
            var released = false
            owner.intake.receive([package], opened: true, release: { released = true })
            for _ in 0..<500 where owner.deckPreviews.previews.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
            let model = try #require(owner.deckPreviews.previews.first)
            #expect(owner.navigation.sheet == nil, "an opened file shows its preview, not the sheet")
            #if os(macOS)
            #expect(owner.deckPreviews.pendingOpens == [model.id])
            #else
            #expect(owner.deckPreviews.shown == model.id)
            #endif
            for _ in 0..<500 where model.phase == .reading { try await Task.sleep(for: .milliseconds(10)) }
            try #require(model.phase == .ready, "\(model.phase)")
            #expect(released, "the intake's hold ends once the staging copy exists")
            let facts = try #require(model.facts)
            let overview = try #require(model.overview)
            #expect(!overview.decks.isEmpty && !overview.notetypes.isEmpty)
            #expect(!overview.sampleRows.isEmpty)
            #expect(model.fileName == "Shared Deck.apkg")

            // Opening the same file again brings its preview forward.
            owner.intake.receive([package], opened: true)
            for _ in 0..<300 where owner.deckPreviews.focusRequest == nil { try await Task.sleep(for: .milliseconds(10)) }
            #expect(owner.deckPreviews.focusRequest == model.id && owner.deckPreviews.previews.count == 1)

            // All Cards, then a search that matches nothing, then Notes mode.
            model.scope = .all
            for _ in 0..<300 where UInt64(model.rows.count) != facts.cards { try await Task.sleep(for: .milliseconds(10)) }
            #expect(UInt64(model.rows.count) == facts.cards)
            let first = try #require(model.selection, "the first row is selected")
            model.searchText = "zzz-no-such-word"
            for _ in 0..<300 where !model.rows.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
            #expect(model.rows.isEmpty && model.searched)
            model.searchText = ""
            model.notesMode = true
            for _ in 0..<300 where UInt64(model.rows.count) != facts.notes { try await Task.sleep(for: .milliseconds(10)) }
            #expect(UInt64(model.rows.count) == facts.notes)
            model.notesMode = false
            for _ in 0..<300 where UInt64(model.rows.count) != facts.cards { try await Task.sleep(for: .milliseconds(10)) }

            // A deck scope counts that deck's cards.
            let deck = try #require(overview.decks.first)
            model.scope = .deck(deck.id)
            for _ in 0..<300 where UInt64(model.rows.count) != deck.cards { try await Task.sleep(for: .milliseconds(10)) }
            #expect(UInt64(model.rows.count) == deck.cards)
            model.scope = .all

            // The selected note's fields, and its card as review renders it.
            model.selection = first
            for _ in 0..<300 where model.note == nil { try await Task.sleep(for: .milliseconds(10)) }
            let note = try #require(model.note)
            #expect(!note.fields.isEmpty && note.cards.contains(first))
            let payload = try await model.card.render(first)
            #expect(payload.cardID == first)

            // Import: the sheet opens on the preview's window with its session; nothing is read again.
            #expect(model.canImport)
            model.importDeck()
            await owner.deckImport.waitForWork()
            try #require(owner.deckImport.step == .options, "\(String(describing: owner.deckImport.refusal))")
            #expect(owner.navigation.sheet == .deckImport && owner.navigation.sheetHost == .deckPreview(model.id))
            #expect(owner.deckImport.facts == facts)
            owner.deckImport.importPackage()
            await owner.deckImport.waitForWork()
            try #require(owner.deckImport.step == .result, "\(String(describing: owner.deckImport.refusal))")
            #expect(owner.deckImport.result?.counts.notesAdded == facts.notes)
            owner.deckImport.done()
            #expect(owner.deckPreviews.closing[model.id] == true, "the preview closes once imported, main window first")
            #expect(owner.navigation.section == .home)
            owner.deckPreviews.windowClosed(model.id)
            #expect(owner.deckPreviews.previews.isEmpty)
            #expect(await owner.close())
        } catch {
            _ = await owner.close()
            throw error
        }
    }

    /// D6: cancelling the sheet keeps the preview and its session; Import can open again.
    @Test func cancellingThePreviewsImportKeepsItsSession() async throws {
        let files = FileManager.default
        let directory = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: directory) }
        let collection = directory.appending(path: "Collection", directoryHint: .isDirectory)
        try files.createDirectory(at: collection, withIntermediateDirectories: true)
        try files.copyItem(at: #require(Bundle.module.url(forResource: "schema-18", withExtension: "anki2")),
                           to: collection.appending(path: "collection.anki2"))
        let package = directory.appending(path: "Shared Deck.apkg")
        try files.copyItem(at: #require(Bundle.module.url(forResource: "deck-tree", withExtension: "apkg")), to: package)
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: collection)
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        configuration.timeZone = TimeZone(secondsFromGMT: 0)
        let sync = SyncCoordinator(directory: collection, defaults: nil)
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), sync: sync,
            providerDirectory: directory.appending(path: "synthetic-installation", directoryHint: .isDirectory))
        await owner.start()
        do {
            try #require(owner.state == .ready)
            owner.deckImport.progressDelay = .zero
            owner.intake.receive([package], opened: true)
            for _ in 0..<500 where owner.deckPreviews.previews.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
            let model = try #require(owner.deckPreviews.previews.first)
            for _ in 0..<500 where model.phase == .reading { try await Task.sleep(for: .milliseconds(10)) }
            try #require(model.phase == .ready)
            for attempt in 0..<2 {
                model.importDeck()
                await owner.deckImport.waitForWork()
                try #require(owner.deckImport.step == .options, "attempt \(attempt)")
                owner.deckImport.done()
                #expect(owner.deckImport.step == .idle && owner.navigation.sheet == nil)
                #expect(owner.deckPreviews.closing[model.id] == nil, "a cancelled import keeps the preview")
            }
            // The session is still open: the import commits on the second try's session.
            model.importDeck()
            await owner.deckImport.waitForWork()
            owner.deckImport.importPackage()
            await owner.deckImport.waitForWork()
            #expect(owner.deckImport.step == .result, "\(String(describing: owner.deckImport.refusal))")
            owner.deckImport.done()
            owner.deckPreviews.windowClosed(model.id)
            #expect(await owner.close())
        } catch {
            _ = await owner.close()
            throw error
        }
    }
}
