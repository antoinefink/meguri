@testable import AppModel
@testable import CoreBridge
import Foundation
import Testing

/// Browse's search field (U271): when the field changes the query
/// (`search/filter-tokens` T8), the token menus and keys (T10), accepting
/// suggestions (T12) and Save Search (T13), against a scripted core.
@MainActor @Suite struct BrowseSearchFieldTests {
    private static let spanish = FilterValue.deck(id: 10, native: "Languages\u{1F}Español", tree: [10, 11])
    private static let japanese = FilterValue.deck(id: 20, native: "Languages\u{1F}日本語", tree: [20])

    private func token(_ values: FilterValue..., negated: Bool = false) -> FilterToken {
        .value(values, negated: negated)
    }

    private func makeModel() async -> (BrowseModel, FakeBrowseBackend) {
        let core = FakeBrowseBackend()
        let model = BrowseModel(backend: core)
        model.appear()
        await until { !model.deckValues.isEmpty && !core.countCalls.isEmpty && core.openCalls == 1 }
        await until { !core.searchSession.starts.isEmpty }
        return (model, core)
    }

    private func started(_ core: FakeBrowseBackend) -> [String] { core.searchSession.starts.map(\.text) }

    /// Keystrokes: one character a change, after the text there is.
    private func type(_ model: BrowseModel, _ text: String) {
        for character in text { model.editText(model.query.text + String(character)) }
    }

    // MARK: T8

    @Test func everyEditOfTheTextRunsTheQueryWithoutReturn() async {
        let (model, core) = await makeModel()
        type(model, "plimb")
        await until { started(core).last == "run:0:plimb" }
        // A newer keystroke cancels the older run: the shorter texts never started.
        #expect(!started(core).contains("run:0:p") && !started(core).contains("run:0:pl"))
        #expect(model.query == FilterQuery(text: "plimb") && core.commits.isEmpty)
    }

    @Test func incompleteTextKeepsTheLastResults() async {
        let (model, core) = await makeModel()
        type(model, "plimb")
        await until { started(core).last == "run:0:plimb" }
        core.incomplete = ["plimb d", "plimb de", "plimb dec", "plimb deck", "plimb deck:"]
        type(model, " deck:")
        await until { core.incompleteChecks.contains("plimb deck:") }
        try? await Task.sleep(for: .milliseconds(150))
        #expect(started(core).last == "run:0:plimb")
        // The field still shows what was typed.
        #expect(model.query.text == "plimb deck:")
    }

    @Test func returnCommitsSyntaxIntoTokensAfterTheQuerysOwn() async {
        let (model, core) = await makeModel()
        model.activate(.deck(10))
        let typed = FilterQuery(tokens: [token(Self.spanish)], text: "deck:French plimb")
        core.committed[typed] = FilterQuery(tokens: [token(Self.spanish), .advanced("deck:French")], text: "plimb")
        type(model, "deck:French plimb")
        #expect(core.commits.isEmpty)
        model.commitText()
        await until { model.query.tokens.count == 2 }
        #expect(model.query == FilterQuery(tokens: [token(Self.spanish), .advanced("deck:French")], text: "plimb"))
        await until { started(core).last == "run:2:plimb" }
    }

    @Test func aPasteCommitsAndLosingTheFocusCommits() async {
        let (model, core) = await makeModel()
        core.committed[FilterQuery(text: "tag:brask")] = FilterQuery(tokens: [token(.tag("brask"))])
        // Two or more characters in one change are a paste.
        model.editText("tag:brask")
        await until { model.query == FilterQuery(tokens: [token(.tag("brask"))]) }
        core.committed[FilterQuery(tokens: [token(.tag("brask"))], text: "is:new")] =
            FilterQuery(tokens: [token(.tag("brask")), token(.state(.new))])
        model.setFieldFocused(true)
        type(model, "is:new")
        #expect(core.commits.count == 1)
        model.setFieldFocused(false)
        await until { model.query.tokens.count == 2 }
        #expect(model.query.tokens.last == token(.state(.new)) && model.query.text.isEmpty)
    }

    // MARK: T10

    @Test func theTokenMenuChecksValuesNegatesAndRemoves() async {
        let (model, _) = await makeModel()
        model.activate(.deck(10))
        model.activate(.tag("brask"))
        // Checking a value adds it; unchecking the last removes the token.
        model.toggle(Self.japanese, in: 0)
        #expect(model.query.tokens[0] == token(Self.spanish, Self.japanese))
        model.toggle(Self.spanish, in: 0)
        model.toggle(Self.japanese, in: 0)
        #expect(model.query.tokens == [token(.tag("brask"))])
        // Is Not, then Is.
        model.setNegated(0, true)
        #expect(model.query.tokens == [token(.tag("brask"), negated: true)])
        model.setNegated(0, false)
        #expect(model.query.tokens == [token(.tag("brask"))])
        model.removeToken(0)
        #expect(model.query.isEmpty)
    }

    @Test func isNotIsRefusedWhileTheTokenHoldsNoFlagAnyFlagOrUntagged() async {
        let (model, core) = await makeModel()
        model.activate(.flag(0))
        #expect(!model.query.tokens[0].canNegate)
        model.setNegated(0, true)
        #expect(model.query.tokens == [token(.noFlag)])
        // An is-not token never takes them: the menu offers none.
        core.suggestionRows[.flag] = [.noFlag, .anyFlag, .flag(1), .flag(3)].map {
            FilterSuggestion(section: .flag, row: .value($0), key: nil)
        }
        model.activate(.flag(2), click: .option)
        await until { model.tokenOffers[.flag]?.count == 4 }
        #expect(model.offeredValues(0) == [.flag(1), .flag(3)])
        model.toggle(.noFlag, in: 0)
        #expect(model.query.tokens == [token(.flag(2), negated: true)])
    }

    @Test func theMenuOffersUpToEightOtherValuesAndAddAnotherScopesTheSuggestions() async {
        let (model, core) = await makeModel()
        core.suggestionRows[.tags] = (0..<12).map { FilterSuggestion(section: .tags, row: .value(.tag("t\($0)")), key: nil) }
        model.activate(.tag("t0"))
        // The menu keeps the token's own values and 8 others, no more.
        await until { model.tokenOffers[.tag]?.count == 9 }
        #expect(model.offeredValues(0) == (1...8).map { .tag("t\($0)") })
        let focus = model.focusRequests
        model.setFieldFocused(true)
        model.addAnother(to: 0)
        #expect(model.suggestionScope == .tags && model.focusRequests == focus &+ 1)
        await until { core.suggestionCalls.last?.2 == .tags }
    }

    @Test func anAdvancedTokensEditPutsItsTextBackInTheField() async {
        let (model, _) = await makeModel()
        model.setFieldTokensForTests(FilterQuery(tokens: [.advanced("prop:ivl>30"), token(.state(.new))], text: "plimb"))
        model.editAdvanced(0)
        #expect(model.query == FilterQuery(tokens: [token(.state(.new))], text: "prop:ivl>30 plimb"))
    }

    @Test func theSystemFieldRemovingATokenOrTheClearButtonChangeTheQuery() async {
        let (model, _) = await makeModel()
        model.activate(.deck(10))
        model.activate(.state(.new))
        // ⌫ removed the first token.
        model.setFieldTokens(Array(model.fieldTokens.dropFirst()))
        #expect(model.query.tokens == [token(.state(.new))])
        type(model, "plimb")
        model.clearField()
        #expect(model.query.isEmpty)
    }

    /// Clear after Find Duplicates empties the query, as Clear Search does: removing the
    /// Duplicates token that way never brings back the query before Find (V10).
    @Test func clearAfterFindDuplicatesEmptiesTheQuery() async {
        let (model, _) = await makeModel()
        model.activate(.state(.new))
        model.showDuplicates(FindDuplicatesResult(groups: [[10, 20]], noteIds: [10, 20], considered: 2), field: "Front")
        #expect(model.duplicates?.previous == FilterQuery(tokens: [token(.state(.new))]))
        model.clearField()
        #expect(model.query.isEmpty && model.duplicates == nil)
    }

    /// The touch Filter menu's saved searches apply: choosing the one in effect keeps it
    /// (only the sidebar's row toggles, T9).
    @Test func aSavedSearchChosenFromTheMenuAppliesWithoutToggling() async {
        let (model, core) = await makeModel()
        model.applySavedSearch(.builtIn(.leeches))
        model.applySavedSearch(.builtIn(.leeches))
        #expect(model.query == FilterBuiltIn.leeches.query)
        await until { !model.savedSearches.isEmpty }
        let saved = model.savedSearches[0]
        let reading = FilterQuery(tokens: [token(.tag("x"))])
        core.reads[saved.text] = reading
        model.applySavedSearch(.saved(saved.name))
        await until { model.query == reading }
        model.applySavedSearch(.saved(saved.name))
        try? await Task.sleep(for: .milliseconds(20))
        #expect(model.query == reading)
    }

    // MARK: T12

    @Test func acceptingAValueAddsItToItsKindsTokenAndDropsTheWord() async {
        let (model, _) = await makeModel()
        model.activate(.deck(10))
        type(model, "plimb jap")
        model.accept(FilterSuggestion(section: .decks, row: .value(Self.japanese), key: "deck:20"))
        #expect(model.query == FilterQuery(tokens: [token(Self.spanish, Self.japanese)], text: "plimb "))
        // A kind with no token yet gets is {v}.
        type(model, "new")
        model.accept(FilterSuggestion(section: .cardState, row: .value(.state(.new)), key: nil))
        #expect(model.query.tokens.last == token(.state(.new)) && model.query.text == "plimb ")
    }

    @Test func acceptingContainsCommitsAndASavedSearchReplacesTheQuery() async {
        let (model, core) = await makeModel()
        model.activate(.deck(10))
        type(model, "plimb")
        model.accept(FilterSuggestion(section: nil, row: .contains("plimb"), key: nil))
        await until { core.commits.last == FilterQuery(tokens: [token(Self.spanish)], text: "plimb") }
        model.accept(FilterSuggestion(section: .savedSearches, row: .builtIn(.leeches), key: nil))
        #expect(model.query == FilterQuery(tokens: [token(.state(.leech))]))
        core.reads["tag:x"] = FilterQuery(tokens: [token(.tag("x"))])
        model.accept(FilterSuggestion(section: .savedSearches, row: .savedSearch(name: "X", text: "tag:x"), key: nil))
        await until { model.query == FilterQuery(tokens: [token(.tag("x"))]) }
    }

    @Test func aPasteOverASelectionCommitsToo() {
        #expect(BrowseModel.inserted("tag:old", "tag:new") == 3)
        #expect(BrowseModel.inserted("plimb", "plimbs") == 1)
        #expect(BrowseModel.inserted("plimb x", "plimb deck:a x") == 7)
        #expect(BrowseModel.inserted("aa", "aaa") == 1)
        #expect(BrowseModel.inserted("abc", "") == 0)
    }

    @Test func aSyntaxCandidateThatDoesNotCompleteNeverCommits() async {
        let (model, core) = await makeModel()
        model.setFieldFocused(true)
        type(model, "de")
        core.suggestionRows[nil] = [FilterSuggestion(section: nil, row: .syntax(SyntaxCandidate(
            kind: .keyword, label: "deck:", detail: nil, insert: (0..<2, "deck:", 5), completes: false)), key: nil)]
        model.editText("de ")
        model.editText("de")
        await until { model.suggestions.count == 1 }
        model.accept(model.suggestions[0])
        #expect(model.query.text == "deck:")
        try? await Task.sleep(for: .milliseconds(100))
        #expect(core.commits.isEmpty)
    }

    /// N21.2 (2026-11-24): the Mac's field shows no token. A suggestion it
    /// took is accepted and the query's tokens stay; the bar's Filter menu
    /// opens a kind's value list in the field.
    @Test func theFieldWithoutTokensAcceptsASuggestionAndKeepsTheQuerysTokens() async {
        let (model, core) = await makeModel()
        model.activate(.state(.new))
        model.setFieldFocused(true)
        await until { model.suggestionsCurrent }
        // The system hands back what it holds: nothing, then the row it took.
        model.acceptFieldTokens([])
        #expect(model.query.tokens == [token(.state(.new))])
        model.acceptFieldTokens([.suggestion(FilterSuggestion(section: .decks, row: .value(Self.spanish), key: nil))])
        #expect(model.query.tokens == [token(.state(.new)), token(Self.spanish)])
        let focus = model.focusRequests
        model.startFilter(.tags)
        #expect(model.suggestionScope == .tags && model.focusRequests == focus &+ 1)
        await until { core.suggestionCalls.last?.2 == .tags }
    }

    @Test func aRowOfAKindsValueListIsAcceptedAfterTheFieldEmptiedItsText() async {
        let (model, core) = await makeModel()
        let row = FilterSuggestion(section: .decks, row: .value(Self.spanish), key: nil)
        core.suggestionRows[.decks] = [row]
        model.setFieldFocused(true)
        type(model, "plimb")
        model.startFilter(.decks)
        await until { model.suggestions == [row] && model.suggestionsCurrent }
        // The field empties its text, then hands the row over: the text stays whole.
        model.editText("")
        model.acceptFieldTokens([.suggestion(row)])
        #expect(model.query == FilterQuery(tokens: [token(Self.spanish)], text: "plimb"))
    }

    @Test func filterByOpensAKindsValueListAndAddsWithoutDroppingText() async {
        let (model, core) = await makeModel()
        type(model, "plimb")
        model.setFieldFocused(true)
        model.accept(FilterSuggestion(section: .filterBy, row: .filterBy(.decks), key: nil))
        #expect(model.suggestionScope == .decks)
        await until { core.suggestionCalls.last?.2 == .decks }
        // The kind's values: the word left in the field does not narrow them.
        #expect(core.suggestionCalls.last?.1 == 0)
        model.accept(FilterSuggestion(section: .decks, row: .value(Self.spanish), key: nil))
        #expect(model.query == FilterQuery(tokens: [token(Self.spanish)], text: "plimb") && model.suggestionScope == nil)
        // Show All from a typed word: the list is that word's, so the word goes.
        type(model, " jap")
        model.accept(FilterSuggestion(section: .decks, row: .showAll(.decks), key: nil))
        await until { core.suggestionCalls.last?.1 == "plimb jap".utf16.count }
        model.accept(FilterSuggestion(section: .decks, row: .value(Self.japanese), key: nil))
        #expect(model.query.text == "plimb ")
    }

    /// The reported "Filter ▸ Flag fails": a word left in the field narrowed Filter's value
    /// lists to nothing, and accepting a value deleted the word.
    @Test func filterAndAddAnotherListTheKindsValuesWhateverTextIsLeft() async {
        let (model, core) = await makeModel()
        core.suggestionRows[.flag] = [FilterSuggestion(section: .flag, row: .value(.flag(1)), key: nil)]
        model.setFieldFocused(true)
        type(model, "spanish")
        model.startFilter(.flag)
        await until { core.suggestionCalls.last?.2 == .flag }
        #expect(core.suggestionCalls.last?.1 == 0 && core.suggestionCalls.last?.0.text == "spanish")
        await until { model.suggestionsCurrent && model.suggestions.count == 1 }
        model.accept(model.suggestions[0])
        #expect(model.query == FilterQuery(tokens: [token(.flag(1))], text: "spanish"))
        // Add Another reads the kind's values the same way and keeps the text too.
        model.addAnother(to: 0)
        await until { core.suggestionCalls.last?.2 == .flag && core.suggestionCalls.last?.0.tokens.count == 1 }
        #expect(core.suggestionCalls.last?.1 == 0)
        model.accept(FilterSuggestion(section: .flag, row: .value(.flag(3)), key: nil))
        #expect(model.query == FilterQuery(tokens: [token(.flag(1), .flag(3))], text: "spanish"))
        // Filter ▸ Field: the field was found by no word, so its tests leave the text too.
        model.startFilter(.fields)
        model.accept(FilterSuggestion(section: .fields, row: .field(name: "Back", notetypes: [8]), key: nil))
        #expect(model.suggestedField?.containsText == nil)
        model.acceptFieldTest(.hasContent)
        #expect(model.query.tokens.last == token(.field("Back", .hasContent)) && model.query.text == "spanish")
    }

    /// The system can hand over a row it took after it reports that the field lost the
    /// focus: the value list stays for that turn, so the row is still accepted.
    @Test func aRowHandedOverAfterTheFocusWentIsStillAccepted() async {
        let (model, core) = await makeModel()
        let row = FilterSuggestion(section: .decks, row: .value(Self.spanish), key: nil)
        core.suggestionRows[.decks] = [row]
        model.touchField = true
        model.setFieldFocused(true)
        model.startFilter(.decks)
        await until { model.suggestionsCurrent && model.suggestions == [row] }
        model.setFieldFocused(false)
        #expect(model.suggestionScope == .decks)
        model.acceptFieldTokens([.suggestion(row)])
        #expect(model.query.tokens == [token(Self.spanish)])
        // With nothing handed over, the list closes a turn after the focus went. (The view
        // lets go of the focus it holds and takes it again for the request first.)
        model.setFieldFocused(true)
        model.startFilter(.tags)
        model.setFieldFocused(false)
        model.setFieldFocused(true)
        model.setFieldFocused(false)
        #expect(model.suggestionScope == .tags)
        await until { model.suggestionScope == nil }
    }

    /// Touch: a row that finishes a filter ends the search, so the field and the keyboard go
    /// and the filtered rows show; the field emptying its text as it is dismissed keeps it.
    @Test func onTouchAValueRowEndsTheSearchAndKeepsTheText() async {
        let (model, _) = await makeModel()
        model.touchField = true
        model.setSearchPresented(true)
        model.setFieldFocused(true)
        type(model, "plimb jap")
        model.accept(FilterSuggestion(section: .decks, row: .value(Self.japanese), key: nil))
        #expect(!model.searchPresented && model.searchEnds == 1)
        #expect(model.query == FilterQuery(tokens: [token(Self.japanese)], text: "plimb "))
        model.editText("")
        #expect(model.query.text == "plimb ")
        // Presented again by the person, the clear button empties the text as before.
        model.setSearchPresented(true)
        model.editText("")
        #expect(model.query.text.isEmpty)
        // Saved searches and a field's tests end it too.
        model.accept(FilterSuggestion(section: .savedSearches, row: .builtIn(.leeches), key: nil))
        #expect(!model.searchPresented && model.searchEnds == 2)
    }

    /// Touch: a row that opens another list keeps the search presented with that list.
    @Test func onTouchRowsThatOpenAListKeepTheSearchPresented() async {
        let (model, _) = await makeModel()
        model.touchField = true
        model.setFieldFocused(true)
        model.accept(FilterSuggestion(section: .filterBy, row: .filterBy(.decks), key: nil))
        #expect(model.searchPresented && model.suggestionScope == .decks)
        type(model, "vor")
        model.accept(FilterSuggestion(section: .decks, row: .showAll(.decks), key: nil))
        #expect(model.searchPresented && model.suggestionScope == .decks)
        model.accept(FilterSuggestion(section: .fields, row: .field(name: "Vorrel", notetypes: [8]), key: nil))
        #expect(model.searchPresented && model.suggestedField?.name == "Vorrel" && model.searchEnds == 0)
        model.acceptFieldTest(.hasContent)
        #expect(!model.searchPresented && model.searchEnds == 1)
        #expect(model.query.tokens == [token(.field("Vorrel", .hasContent))])
        // A focus request presents the search again.
        model.focusField()
        #expect(model.searchPresented)
    }

    /// The field emptying its text as the model ends the search is absorbed once: a later
    /// clear is the person's, and so is one after the dismissal's moment has passed.
    @Test func onlyTheDismissalsEmptyingOfTheTextIsAbsorbed() async {
        let (model, _) = await makeModel()
        model.touchField = true
        model.setFieldFocused(true)
        type(model, "plimb jap")
        model.accept(FilterSuggestion(section: .decks, row: .value(Self.japanese), key: nil))
        model.editText("")
        #expect(model.query.text == "plimb ")
        model.editText("")
        #expect(model.query.text.isEmpty)
        // Nothing absorbed: once the moment has passed, the clear button is the person's.
        type(model, "plimb new")
        model.accept(FilterSuggestion(section: .cardState, row: .value(.state(.new)), key: nil))
        try? await Task.sleep(for: BrowseModel.dismissalWindow + .milliseconds(200))
        model.editText("")
        #expect(model.query.text.isEmpty)
    }

    /// The Mac: ⌘F in a focused field changes nothing (no commit mid-word), and leaving the
    /// field commits as before; on touch, the focus going and coming back for the request commits nothing.
    @Test func aFocusRequestInAFocusedFieldCommitsNothing() async {
        let (model, core) = await makeModel()
        model.setFieldFocused(true)
        type(model, "deck:Spa")
        model.focusField()
        try? await Task.sleep(for: .milliseconds(50))
        #expect(core.commits.isEmpty)
        model.setFieldFocused(false)
        await until { core.commits.last?.text == "deck:Spa" }
        // Touch: the loss reported while the request is on its way is no commit.
        let (touch, touchCore) = await makeModel()
        touch.touchField = true
        touch.setFieldFocused(true)
        type(touch, "deck:Spa")
        touch.focusField()
        touch.setFieldFocused(false)
        touch.setFieldFocused(true)
        try? await Task.sleep(for: .milliseconds(50))
        #expect(touchCore.commits.isEmpty)
    }

    /// A focus request that never reaches the field does not keep the next loss from
    /// committing: a change of the query lets it go.
    @Test func aFocusRequestThatNeverLandsIsLetGo() async {
        let (model, core) = await makeModel()
        model.touchField = true
        model.setFieldFocused(true)
        type(model, "plimb")
        // The view's handling of the request never reaches the model.
        model.focusField()
        model.activate(.state(.new))
        model.setFieldFocused(false)
        await until { core.commits.last?.text == "plimb" }
    }

    /// Touch: a saved search accepted with text in the field ends the search, and the loss of
    /// the focus that follows commits nothing, so no commit of the earlier query can land
    /// before the saved search's reading and discard it.
    @Test func onTouchASavedSearchIsNotUndoneByTheCommitOfTheFocusLoss() async {
        let (model, core) = await makeModel()
        model.touchField = true
        model.setSearchPresented(true)
        model.setFieldFocused(true)
        type(model, "plimb")
        // A commit, were there one, would change the query and land at once.
        core.committed[FilterQuery(text: "plimb")] = FilterQuery(tokens: [token(.state(.new))])
        let reading = FilterQuery(tokens: [token(.tag("x"))])
        core.reads["tag:x"] = reading
        core.holdReads = true
        model.accept(FilterSuggestion(section: .savedSearches, row: .savedSearch(name: "X", text: "tag:x"), key: nil))
        // The view drops the focus as the search ends.
        model.setFieldFocused(false)
        try? await Task.sleep(for: .milliseconds(30))
        core.releaseReads()
        await until { model.query == reading }
        #expect(core.commits.isEmpty)
        // A loss of the focus the person makes later commits as before.
        model.setFieldFocused(true)
        type(model, " plimb")
        model.setFieldFocused(false)
        await until { core.commits.last?.text == " plimb" }
    }

    /// The Mac's field keeps its own presentation: accepting a row ends nothing.
    @Test func theMacsFieldIsNotEndedByAnAcceptedRow() async {
        let (model, _) = await makeModel()
        type(model, "plimb jap")
        model.accept(FilterSuggestion(section: .decks, row: .value(Self.japanese), key: nil))
        #expect(model.searchEnds == 0)
        model.editText("")
        #expect(model.query.text.isEmpty)
    }

    /// The view lets go of a stale focus to take it again for a request: that loss keeps
    /// the value list the request opened.
    @Test func aLossOfFocusWhileARequestIsOnItsWayKeepsTheList() async {
        let (model, _) = await makeModel()
        model.touchField = true
        model.setFieldFocused(true)
        model.startFilter(.tags)
        model.setFieldFocused(false)
        // The view takes the focus again a turn later: the list must outlive that turn.
        try? await Task.sleep(for: .milliseconds(20))
        #expect(model.suggestionScope == .tags)
        model.setFieldFocused(true)
        #expect(model.suggestionScope == .tags && model.fieldFocused)
    }

    @Test func isEmptyAndHasContentDropTheWordThatFoundTheField() async {
        let (model, _) = await makeModel()
        type(model, "plimb vor")
        model.accept(FilterSuggestion(section: .fields, row: .field(name: "Vorrel", notetypes: [8]), key: nil))
        model.acceptFieldTest(.empty)
        #expect(model.query == FilterQuery(tokens: [token(.field("Vorrel", .empty))], text: "plimb "))
    }

    @Test func containsAnswersEvenAfterTheFieldLostTheFocus() async {
        let (model, _) = await makeModel()
        model.setFieldFocused(true)
        type(model, "back")
        model.accept(FilterSuggestion(section: .fields, row: .field(name: "Back", notetypes: [8]), key: nil))
        model.acceptFieldTest(.contains(""))
        guard let editing = model.editingContains else {
            Issue.record("Contains did not ask for its text")
            return
        }
        // The alert takes the focus, then clears its binding before its button runs.
        model.setFieldFocused(false)
        model.dismissContains()
        model.finishContains(editing, "pear")
        #expect(model.query.tokens == [token(.field("Back", .contains("pear")))] && model.query.text.isEmpty)
    }

    @Test func aFieldSuggestionsContainsTakesTheWordUnlessItIsTheFieldsName() async {
        let (model, _) = await makeModel()
        type(model, "apple")
        model.accept(FilterSuggestion(section: .fields, row: .field(name: "Back", notetypes: [8]), key: nil))
        #expect(model.suggestedField?.containsText == "apple")
        model.acceptFieldTest(.contains(""))
        #expect(model.query == FilterQuery(tokens: [token(.field("Back", .contains("apple")))], text: ""))
        // The word is the field's name: Contains… asks; Has Content takes the word with it.
        type(model, "back")
        model.accept(FilterSuggestion(section: .fields, row: .field(name: "Back", notetypes: [8]), key: nil))
        model.acceptFieldTest(.contains(""))
        #expect(model.editingContains?.field == "Back")
        model.finishContains("pear")
        #expect(model.query.tokens == [token(.field("Back", .contains("apple")), .field("Back", .contains("pear")))])
        #expect(model.query.text.isEmpty)
    }

    @Test func acceptedSuggestionsGoFirstInTheRecentList() async {
        let (model, core) = await makeModel()
        model.accept(FilterSuggestion(section: .decks, row: .value(Self.spanish), key: "deck:10"))
        model.accept(FilterSuggestion(section: .decks, row: .value(Self.japanese), key: "deck:20"))
        model.accept(FilterSuggestion(section: .decks, row: .value(Self.spanish), key: "deck:10"))
        model.setFieldFocused(true)
        await until { core.suggestionCalls.last?.3 == ["deck:10", "deck:20"] }
    }

    @Test func theSuggestionsOnlyValuesAreCountedAfterTheSidebars() async {
        let (model, core) = await makeModel()
        await until { model.valueCounts[.due(.overdue)] == 3 }
        #expect(core.suggestionCountCalls.count == 1 && model.count(of: .added(.today)) == 3)
        // The sidebar's own rows keep the sidebar's counts.
        #expect(model.count(of: Self.spanish) == 1)
    }

    @Test func theTextSurvivesTheFieldEmptyingItWhenItTakesASuggestion() async {
        let (model, core) = await makeModel()
        let contains = FilterSuggestion(section: nil, row: .contains("plimb"), key: nil)
        core.suggestionRows[nil] = [contains]
        model.setFieldFocused(true)
        // The field empties the text, then hands over the suggestion.
        type(model, "plimb")
        await until { model.suggestionsCurrent }
        model.editText("")
        model.setFieldTokens(model.fieldTokens + [.suggestion(contains)])
        #expect(model.query.text == "plimb")
        await until { core.commits.last?.text == "plimb" }
        // The other order: the suggestion first, then the emptied text.
        await until { !model.acceptedThisTurn && model.clearedThisTurn == nil }
        type(model, " zindro")
        await until { model.suggestionsCurrent }
        model.setFieldTokens(model.fieldTokens + [.suggestion(FilterSuggestion(section: nil, row: .contains("zindro"), key: nil))])
        model.editText("")
        #expect(model.query.text == "plimb zindro")
        // A clear of its own, later, still empties it.
        await until { !model.acceptedThisTurn }
        model.editText("")
        #expect(model.query.text.isEmpty)
    }

    @Test func rowsReadForAnotherScopeOrTextAreInertUntilTheNewOnesLand() async {
        let (model, core) = await makeModel()
        let old = FilterSuggestion(section: .decks, row: .value(Self.spanish), key: nil)
        core.suggestionRows[nil] = [old]
        model.setFieldFocused(true)
        type(model, "plimb sp")
        await until { model.suggestions == [old] && model.suggestionsCurrent }
        // Add Another tag… changes the scope; the deck row still shows until the
        // tags' rows land, and accepting it changes nothing.
        model.activate(.tag("brask"))
        model.addAnother(to: 0)
        #expect(model.suggestions == [old] && !model.suggestionsCurrent)
        let before = model.query
        model.setFieldTokens(model.fieldTokens + [.suggestion(old)])
        #expect(model.query == before)
        // Once the scope's rows land, a row of them is accepted.
        let tag = FilterSuggestion(section: .tags, row: .value(.tag("zindro")), key: nil)
        core.suggestionRows[.tags] = [tag]
        model.addAnother(to: 0)
        await until { model.suggestions == [tag] && model.suggestionsCurrent }
        model.setFieldTokens(model.fieldTokens + [.suggestion(tag)])
        #expect(model.query.tokens == [token(.tag("brask"), .tag("zindro"))])
    }

    // MARK: T13

    @Test func aRegularSaveCapturesItsAdmissionGenerationSynchronously() async throws {
        let core = FakeBrowseBackend()
        let model = BrowseModel(backend: core)
        model.query = FilterQuery(text: "plimb")
        var reads = 0
        model.generation = { reads += 1; return 73 }
        model.startSavingSearch()
        let save = try #require(model.saveSearch(named: "Mine"))
        #expect(reads == 1)
        await save.value
        #expect(core.savedSearchWrites.count == 1)
        #expect(core.savedSearchWrites.first?.0 == "Mine")
        #expect(core.savedSearchWrites.first?.1 == "run:0:plimb")
        #expect(core.savedSearchWrites.first?.2 == 73)
        #expect(model.savingSearch == nil)
    }

    @Test(arguments: ["cancel", "replacement"])
    func endingTheOwnerDuringConversionDoesNotWriteOrAffectASuccessor(_ ending: String) async throws {
        let core = FakeBrowseBackend()
        let model = BrowseModel(backend: core)
        // Seed directly: opening or editing would start other run-text reads.
        model.query = FilterQuery(text: "plimb")
        model.generation = { 73 }
        core.holdRunTexts = true
        defer { core.releaseRunTexts() }
        model.startSavingSearch()
        let first = try #require(model.saveSearch(named: "First"))
        await until { core.heldRunTextCount == 1 }
        try #require(core.heldRunTextCount == 1)

        if ending == "cancel" {
            model.cancelSavingSearch()
        } else {
            model.generation = { 74 }
            model.collectionReplaced()
            model.query = FilterQuery(text: "successor")
        }
        model.startSavingSearch()
        let second = try #require(model.saveSearch(named: "Second"))
        await until { core.heldRunTextCount == 2 }
        try #require(core.heldRunTextCount == 2)
        let successor = model.savingSearch
        #expect(successor?.saving == true && successor?.name == "Second")

        core.releaseFirstRunText()
        await first.value
        #expect(core.savedSearchWrites.isEmpty)
        #expect(model.savingSearch == successor)

        core.releaseRunTexts()
        await second.value
        #expect(core.savedSearchWrites.count == 1)
        #expect(core.savedSearchWrites.first?.0 == "Second")
        let expectedGeneration: UInt64 = ending == "cancel" ? 73 : 74
        #expect(core.savedSearchWrites.first?.2 == expectedGeneration)
        #expect(model.savingSearch == nil)
    }

    @Test(arguments: ["epoch", "generation"])
    func aScopeChangeDuringConversionDoesNotDispatchTheWriter(_ scope: String) async throws {
        let core = FakeBrowseBackend()
        let model = BrowseModel(backend: core)
        model.query = FilterQuery(text: "plimb")
        model.generation = { 73 }
        core.holdRunTexts = true
        defer { core.releaseRunTexts() }
        model.startSavingSearch()
        let save = try #require(model.saveSearch(named: "Mine"))
        await until { core.heldRunTextCount == 1 }
        try #require(core.heldRunTextCount == 1)
        let presentation = model.savingSearch
        // Isolate each scope check without changing presentation ownership.
        if scope == "epoch" { model.epoch &+= 1 }
        else { model.generation = { 74 } }
        core.releaseRunTexts()
        await save.value
        #expect(core.savedSearchWrites.isEmpty)
        #expect(model.savingSearch == presentation)
    }

    @Test func saveSearchStoresTheRunTextAndAsksBeforeReplacing() async {
        let (model, core) = await makeModel()
        model.startSavingSearch()
        #expect(model.savingSearch == nil)  // the empty query has nothing to save
        model.activate(.deck(10))
        model.startSavingSearch()
        model.saveSearch(named: "  Spanish  ")
        await until { core.savedSearchWrites.count == 1 }
        #expect(core.savedSearchWrites.first?.0 == "Spanish" && core.savedSearchWrites.first?.1 == "run:1")
        // "Hard Ones" exists: the question first; Cancel goes back to the name.
        model.startSavingSearch()
        model.saveSearch(named: "Hard Ones")
        #expect(model.savingSearch?.replacing == "Hard Ones" && core.savedSearchWrites.count == 1)
        model.keepNaming()
        #expect(model.savingSearch != nil && model.savingSearch?.replacing == nil)
        model.saveSearch(named: "Hard Ones")
        model.saveSearch(named: "Hard Ones")
        await until { core.savedSearchWrites.count == 2 && model.savingSearch == nil }
    }

    @Test func aSaveLandsOnlyOnThePresentationThatStartedIt() async {
        let (model, core) = await makeModel()
        model.activate(.deck(10))
        core.holdSaves = true
        model.startSavingSearch()
        model.saveSearch(named: "First")
        await until { core.runTexts > 0 && model.savingSearch?.saving == true }
        await until { core.heldSaveCount == 1 }
        // Cancelled while it writes; a second Save Search… starts and writes too.
        model.cancelSavingSearch()
        model.startSavingSearch()
        model.saveSearch(named: "Second")
        await until { core.heldSaveCount == 2 }
        let second = model.savingSearch
        #expect(second?.saving == true && second?.name == "Second")
        // The first write fails while the second still writes: the second sheet stays as it is.
        core.saveFails = true
        core.releaseFirstSave()
        try? await Task.sleep(for: .milliseconds(50))
        #expect(model.savingSearch == second)
        // The second write lands: its own sheet closes.
        core.saveFails = false
        core.releaseSaves()
        await until { model.savingSearch == nil }
    }

    @Test func countsOfAModeChangeAreReadAgainWhenBrowseHidesMeanwhile() async {
        let (model, core) = await makeModel()
        core.holdCounts = true
        model.setMode(.notes)
        await until { core.countCalls.last?.0 == .notes }
        model.disappear()
        await until { core.cancelledCounts == 1 }
        let calls = core.countCalls.count
        model.appear()
        await until { core.countCalls.count == calls + 1 }
    }

    @Test func aFailedSaveKeepsTheSheetAndItsName() async {
        let (model, core) = await makeModel()
        model.activate(.deck(10))
        core.saveFails = true
        model.startSavingSearch()
        model.saveSearch(named: "Spanish")
        #expect(model.savingSearch?.saving == true)
        await until { model.savingSearch?.failed == true }
        #expect(model.savingSearch?.name == "Spanish" && core.savedSearchWrites.isEmpty)
        core.saveFails = false
        model.saveSearch(named: "Spanish")
        await until { model.savingSearch == nil && core.savedSearchWrites.count == 1 }
    }
}

extension BrowseModel {
    func setFieldTokensForTests(_ query: FilterQuery) { setQuery(query) }
}
