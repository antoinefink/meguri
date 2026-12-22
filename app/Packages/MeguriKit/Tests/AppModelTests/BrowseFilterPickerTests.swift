@testable import AppModel
@testable import CoreBridge
import Foundation
import Testing

/// The touch filter picker and the Filter menu's short kinds (`browser/workspace`
/// V14.3, option D of 2026-11-29; `search/filter-tokens` T2, T10): what Done, Cancel,
/// Is / Is Not and Untagged do to the query, and the deck and tag trees.
@MainActor @Suite struct BrowseFilterPickerTests {
    private static let languages = FilterValue.deck(id: 1, native: "Languages", tree: [1, 10, 11])
    private static let spanish = FilterValue.deck(id: 10, native: "Languages\u{1F}Español", tree: [10, 11])
    private static let vocabulary = FilterValue.deck(id: 11, native: "Languages\u{1F}Español\u{1F}Vocabulary", tree: [11])
    private static let japanese = FilterValue.deck(id: 20, native: "Languages\u{1F}日本語", tree: [20])
    private static let chemistry = FilterValue.deck(id: 31, native: "Science\u{1F}Chemistry", tree: [31])

    private func token(_ values: FilterValue..., negated: Bool = false) -> FilterToken {
        .value(values, negated: negated)
    }

    private func makeModel() async -> (BrowseModel, FakeBrowseBackend) {
        let core = FakeBrowseBackend()
        core.pickerValues[.decks] = [.value(.currentDeck)] + [Self.languages, Self.spanish, Self.vocabulary, Self.japanese,
                                                              Self.chemistry].map { .value($0) }
        core.pickerValues[.tags] = [.value(.untagged), .value(.tag("brask")), .value(.tag("brask::oddly"))]
        core.pickerValues[.fields] = [.field(name: "Back", notetypes: [8]), .field(name: "Front", notetypes: [8, 7])]
        let model = BrowseModel(backend: core)
        model.appear()
        await until { !model.deckValues.isEmpty && core.openCalls == 1 }
        return (model, core)
    }

    private func open(_ model: BrowseModel, _ section: FilterSection) async -> BrowseFilterPicker? {
        model.startFilterPicker(section)
        await until { model.filterPicker?.loaded == true }
        return model.filterPicker
    }

    // MARK: Done and Cancel

    @Test func doneWritesTheKindsTokenWhereItStoodKeepingItsOrderAndIsNot() async throws {
        let (model, _) = await makeModel()
        let presented = PresentCount()
        model.presentFilterPicker = { presented.count += 1 }
        model.setFieldTokensForTests(FilterQuery(tokens: [token(.state(.new)), token(Self.spanish), token(.flag(1))], text: "plimb"))
        let picker = try #require(await open(model, .decks))
        #expect(presented.count == 1)
        #expect(picker.selected == [Self.spanish] && !picker.negated)
        picker.toggle(Self.chemistry)
        picker.toggle(Self.japanese)
        picker.toggle(Self.chemistry)
        picker.setNegated(true)
        // Nothing changes before Done.
        #expect(model.query.tokens[1] == token(Self.spanish))
        model.finishFilterPicker(picker)
        #expect(model.query == FilterQuery(tokens: [token(.state(.new)), token(Self.spanish, Self.japanese, negated: true),
                                                    token(.flag(1))], text: "plimb"))
        #expect(model.filterPicker == nil)
    }

    @Test func aKindWithNoTokenGoesAfterTheOthersAndNothingChosenRemovesIt() async throws {
        let (model, _) = await makeModel()
        model.setFieldTokensForTests(FilterQuery(tokens: [token(.state(.new))]))
        var picker = try #require(await open(model, .decks))
        picker.toggle(.currentDeck)
        model.finishFilterPicker(picker)
        #expect(model.query.tokens == [token(.state(.new)), token(.currentDeck)])
        // Unchecking every value removes the token.
        picker = try #require(await open(model, .decks))
        picker.toggle(.currentDeck)
        model.finishFilterPicker(picker)
        #expect(model.query.tokens == [token(.state(.new))])
    }

    @Test func cancelChangesNothing() async throws {
        let (model, _) = await makeModel()
        model.setFieldTokensForTests(FilterQuery(tokens: [token(Self.spanish)]))
        let picker = try #require(await open(model, .decks))
        picker.toggle(Self.spanish)
        picker.toggle(Self.japanese)
        picker.setNegated(true)
        model.cancelFilterPicker(picker)
        #expect(model.query.tokens == [token(Self.spanish)] && model.filterPicker == nil)
        // A late Done after Cancel writes nothing either.
        model.finishFilterPicker(picker)
        #expect(model.query.tokens == [token(Self.spanish)])
    }

    // MARK: Is / Is Not and Untagged (T10)

    @Test func untaggedIsNeverInAnIsNotToken() async throws {
        let (model, _) = await makeModel()
        let picker = try #require(await open(model, .tags))
        picker.toggle(.untagged)
        // Is Not is disabled while Untagged is chosen.
        #expect(!picker.canNegate)
        picker.setNegated(true)
        #expect(!picker.negated)
        // With Is Not chosen, Untagged cannot be.
        picker.toggle(.untagged)
        picker.setNegated(true)
        #expect(picker.negated && !picker.canSelect(.untagged))
        picker.toggle(.untagged)
        #expect(!picker.isSelected(.untagged))
        picker.toggle(.tag("brask"))
        model.finishFilterPicker(picker)
        #expect(model.query.tokens == [token(.tag("brask"), negated: true)])
    }

    // MARK: Trees and search

    @Test func decksAndTagsShowAsTreesWithTheChosenValuesInSight() async throws {
        let (model, _) = await makeModel()
        model.setFieldTokensForTests(FilterQuery(tokens: [token(Self.vocabulary)]))
        let picker = try #require(await open(model, .decks))
        #expect(picker.fixedRows.map(\.value) == [.currentDeck])
        // Names only; Chemistry has no Science deck above it, so its row keeps that level.
        #expect(picker.rows.map(\.name) == ["Languages", "Español", "Vocabulary", "日本語", "Science::Chemistry"])
        #expect(picker.rows.map(\.depth) == [0, 1, 2, 1, 0])
        #expect(picker.rows.map(\.hasChildren) == [true, true, false, false, false])
        // The chosen subdeck's parents start open.
        #expect(picker.visibleRows.map(\.name) == ["Languages", "Español", "Vocabulary", "日本語", "Science::Chemistry"])
        picker.setExpanded(picker.rows[0], false)
        #expect(picker.visibleRows.map(\.name) == ["Languages", "Science::Chemistry"])
        // Searching lists every match flat, its path in full.
        picker.searchText = "esp"
        #expect(picker.matches(label: { _ in "Current Deck" }).map(\.path) == [["Languages", "Español"],
                                                                                ["Languages", "Español", "Vocabulary"]])
        picker.searchText = "current"
        #expect(picker.matches(label: { _ in "Current Deck" }).map(\.value) == [.currentDeck])
        let tags = try #require(await open(model, .tags))
        #expect(tags.fixedRows.map(\.value) == [.untagged] && tags.rows.map(\.name) == ["brask", "oddly"])
        #expect(tags.visibleRows.map(\.name) == ["brask"])
    }

    // MARK: Field

    @Test func aFieldsPageEditsItsTokenOnDone() async throws {
        let (model, _) = await makeModel()
        model.setFieldTokensForTests(FilterQuery(tokens: [token(.field("Back", .contains("pear")), .field("Back", .empty),
                                                                negated: true)]))
        let picker = try #require(await open(model, .fields))
        #expect(picker.rows.map(\.field) == ["Back", "Front"] && !picker.canFinish)
        model.openPickerField("Back")
        #expect(picker.containsText == "pear" && picker.isEmpty && !picker.hasContent && picker.negated && picker.canFinish)
        picker.containsText = "apple"
        picker.isEmpty = false
        picker.hasContent = true
        model.finishFilterPicker(picker)
        #expect(model.query.tokens == [token(.field("Back", .contains("apple")), .field("Back", .hasContent), negated: true)])
        // Another field gets a token of its own; an empty Contains adds nothing.
        let next = try #require(await open(model, .fields))
        model.openPickerField("Front")
        #expect(next.containsText.isEmpty && !next.negated)
        next.containsText = " "
        next.isEmpty = true
        model.finishFilterPicker(next)
        #expect(model.query.tokens.last == token(.field("Front", .empty)) && model.query.tokens.count == 2)
    }

    @Test func aFieldsSeveralContainsValuesShowJoinedAndAnEditReplacesThemAll() async throws {
        let (model, _) = await makeModel()
        let both = FilterQuery(tokens: [token(.field("Back", .contains("pear")), .field("Back", .empty),
                                              .field("Back", .contains("plum")))])
        model.setFieldTokensForTests(both)
        var picker = try #require(await open(model, .fields))
        model.openPickerField("Back", joiner: " or ")
        #expect(picker.containsText == "pear or plum" && picker.isEmpty)
        // Unedited, Done keeps both values as they are.
        model.finishFilterPicker(picker)
        #expect(model.query == both)
        picker = try #require(await open(model, .fields))
        model.openPickerField("Back", joiner: " or ")
        picker.containsText = "fig"
        model.finishFilterPicker(picker)
        #expect(model.query.tokens == [token(.field("Back", .contains("fig")), .field("Back", .empty))])
    }

    /// Opened again before the first read lands: only the newer picker takes rows.
    @Test func aPickerOpenedAgainBeforeItsRowsLandTakesOnlyItsOwn() async throws {
        let (model, core) = await makeModel()
        core.holdSidebarNames = true
        model.startFilterPicker(.decks)
        let first = try #require(model.filterPicker)
        model.startFilterPicker(.tags)
        let second = try #require(model.filterPicker)
        await until { core.heldSidebarNameCount == 2 }
        core.releaseSidebarNames()
        await until { second.loaded }
        #expect(!first.loaded && first.rows.isEmpty)
        #expect(model.filterPicker === second && second.fixedRows.map(\.value) == [.untagged])
    }

    /// The collection changing while the rows are read: the late read is the old collection's,
    /// so the rows are read again for the new one and the sheet leaves its loading state.
    @Test func aPickerWhoseReadOutlivesTheCollectionReadsAgain() async throws {
        let (model, core) = await makeModel()
        core.holdSidebarNames = true
        model.startFilterPicker(.decks)
        let picker = try #require(model.filterPicker)
        await until { core.heldSidebarNameCount >= 1 }
        let reads = core.sidebarNameReads
        model.collectionReady()
        core.releaseSidebarNames()
        await until { picker.loaded }
        #expect(core.sidebarNameReads > reads && !picker.failed && model.filterPicker === picker)
        #expect(picker.fixedRows.map(\.value) == [.currentDeck] && !picker.rows.isEmpty)
    }

    /// A deck chosen is written as the core reads it now: a token's value read before its
    /// subdecks changed takes the reloaded row's, by id; one no row offers stays as it was.
    @Test func chosenDecksTakeTheReloadedRowsValues() async throws {
        let (model, _) = await makeModel()
        let staleSpanish = FilterValue.deck(id: 10, native: "Languages\u{1F}Español", tree: [10])
        let gone = FilterValue.deck(id: 99, native: "Gone", tree: [99])
        model.setFieldTokensForTests(FilterQuery(tokens: [token(staleSpanish, gone)]))
        let picker = try #require(await open(model, .decks))
        #expect(picker.selected == [Self.spanish, gone])
        model.finishFilterPicker(picker)
        #expect(model.query.tokens == [token(Self.spanish, gone)])
    }

    /// Done or Cancel on a sheet whose picker the model no longer holds acts on nothing.
    @Test func aStaleSheetsDoneOrCancelLeavesTheCurrentPickerAlone() async throws {
        let (model, _) = await makeModel()
        let stale = try #require(await open(model, .decks))
        stale.toggle(Self.japanese)
        let current = try #require(await open(model, .tags))
        model.finishFilterPicker(stale)
        model.cancelFilterPicker(stale)
        #expect(model.query.isEmpty && model.filterPicker === current)
        current.toggle(.tag("brask"))
        model.finishFilterPicker(current)
        #expect(model.query.tokens == [token(.tag("brask"))] && model.filterPicker == nil)
    }

    /// V8.1 on touch: in Select mode a selected row's menu acts on the selection.
    @Test func aTouchAndHoldInSelectModeActsOnTheSelection() async {
        let (model, _) = await makeModel()
        #expect(model.menuRows(pressed: 2) == [2])
        model.startSelecting()
        model.results.select([1, 3])
        #expect(model.menuRows(pressed: 3) == [1, 3])
        #expect(model.menuRows(pressed: 2) == [2])
    }

    // MARK: The Filter menu's short kinds

    @Test func aShortKindsMenuValueJoinsOrLeavesItsKindsToken() async {
        let (model, _) = await makeModel()
        model.toggleMenuValue(.flag(1))
        #expect(model.query.tokens == [token(.flag(1))] && model.menuValueChecked(.flag(1)))
        model.toggleMenuValue(.flag(3))
        #expect(model.query.tokens == [token(.flag(1), .flag(3))])
        model.toggleMenuValue(.flag(1))
        model.toggleMenuValue(.flag(3))
        #expect(model.query.isEmpty && !model.menuValueChecked(.flag(1)))
        // A value of an is-not token shows checked; No Flag never joins one (T10).
        model.setFieldTokensForTests(FilterQuery(tokens: [token(.flag(2), negated: true)]))
        #expect(model.menuValueChecked(.flag(2)))
        model.toggleMenuValue(.noFlag)
        #expect(model.query.tokens == [token(.noFlag)])
        model.toggleMenuValue(.state(.new))
        #expect(model.query.tokens == [token(.noFlag), token(.state(.new))])
    }
}

@MainActor private final class PresentCount {
    var count = 0
}

// Real collection ownership must stay inside the serialized startup suite.
extension ReviewCollectionStartupTests {
    /// The production wiring: the collection's Browse model presents the picker's sheet
    /// through its navigation.
    @Test func theCollectionsBrowsePresentsThePickerThroughItsNavigation() async throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? files.removeItem(at: root) }
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: root.appending(path: "Collection"))
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
                                     providerDirectory: root.appending(path: "synthetic-installation"))
        await owner.start()
        owner.browse.startFilterPicker(.decks)
        #expect(owner.navigation.sheet == .browseFilterPicker && owner.browse.filterPicker?.section == .decks)
        _ = await owner.close()
    }
}
