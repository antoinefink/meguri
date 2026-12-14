import CoreBridge
import Foundation
import Testing
@testable import AppModel

@MainActor @Suite struct FilteredStudyModelTests {
    @Test func creatingAndCancellingIsInertAndScopesLiteralDeckNames() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        model.create(deck: 1); await model.waitForOperation()
        #expect(model.definition.terms == [.init(search: service.scope + " is:due", limit: 100, order: 1)])
        #expect(model.secondTerm == .init(search: service.scope + " is:new", limit: 20, order: 6))
        #expect(service.generations == [11])
        #expect(model.definition.reschedule && !model.usesSecondTerm)
        #expect(model.definition.againSeconds == 60 && model.definition.hardSeconds == 600 && model.definition.goodSeconds == 0)
        model.definition.name = "Draft"
        owner.navigation.adoptLaunchLayout(.compact)
        #expect(owner.filteredStudy === model && model.definition.name == "Draft")
        #expect(owner.navigation.sheet == .filteredStudy)
        model.cancel()
        #expect(owner.navigation.sheet == nil && service.writes == 0)
        model.create(search: "(tag:one OR tag:two) -is:suspended")
        #expect(model.definition.terms[0].search == "(tag:one OR tag:two) -is:suspended")
        model.cancel()
        #expect(service.writes == 0)
    }

    @Test func incompleteAndOverflowingNumbersRemainVisibleAndCannotSubmit() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        model.create(); model.definition.name = "Valid name"
        model.firstLimitText = "-"; #expect(!model.canSubmit && model.firstLimitText == "-")
        model.firstLimitText = "4294967296"; #expect(!model.canSubmit)
        model.firstLimitText = "0"; #expect(!model.canSubmit)
        model.firstLimitText = "2"; #expect(model.canSubmit)
        model.definition.reschedule = false
        model.againText = "1.5"; #expect(!model.canSubmit && model.againText == "1.5")
        model.againText = "0"; #expect(model.canSubmit && model.definition.againSeconds == 0)
        model.cancel(); model.custom(1); await model.waitForOperation()
        model.amountText = "-"; #expect(!model.canSubmit)
        model.amountText = "-5"; #expect(model.canSubmit && model.customRequest.amount == -5)
    }

    @Test func editorKeepsBothTermsAllOrderCodesAndDelaysOnFailure() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        for order in UInt32(0)...10 {
            service.value.terms[0].order = order
            model.edit(3); await model.waitForOperation()
            #expect(model.loaded && model.usesSecondTerm)
            #expect(model.definition.terms.count == 1 && model.definition.terms[0].order == order)
            #expect(model.secondTerm == service.value.terms[1])
            model.definition.name = "Kept name"
            model.definition.reschedule = false
            model.againText = "17"; model.hardText = "83"; model.goodText = "0"
            model.submit(); model.submit(); await model.waitForOperation()
            #expect(service.saved.count == Int(order) + 1)
            #expect(service.saved.last?.terms.count == 2)
            #expect(service.saved.last?.againSeconds == 17)
            #expect(service.saved.last?.hardSeconds == 83)
            #expect(service.saved.last?.goodSeconds == 0)
            #expect(model.failure == .write && model.definition.name == "Kept name")
            #expect(model.canSubmit && owner.navigation.sheet == .filteredStudy)
            model.cancel()
        }
    }

    @Test func customReadsRealDefaultsAndMapsEveryPresetAndStateWithoutParsingTags() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        model.custom(1); await model.waitForOperation()
        #expect(model.defaults?.availableNew == 731 && model.defaults?.availableReview == 82)
        #expect(model.amount == 14 && model.includeTags == "language::a*b")
        let modes: [CustomStudyMode] = [.increaseNew, .increaseReview, .forgotten, .ahead, .previewNew, .byState]
        for (index, mode) in modes.enumerated() {
            model.modeIndex = index
            #expect(model.customRequest.mode == mode)
            if index == 1 { #expect(model.amount == 27) }
            if index > 1 && index < 5 { #expect(model.amount == 1) }
        }
        #expect(model.amount == 100)
        let states: [CustomStudyState] = [.new, .due, .review, .all]
        for (index, state) in states.enumerated() {
            model.stateIndex = index
            #expect(model.customRequest.state == state)
        }
        model.includeTags = "tag with spaces\nword\" OR *::child"
        model.excludeTags = "-is:new\nother\\tag"
        #expect(model.customRequest.includeTags == ["tag with spaces", "word\" OR *::child"])
        #expect(model.customRequest.excludeTags == ["-is:new", "other\\tag"])
        model.submit(); await model.waitForOperation()
        #expect(model.failure == .write && model.includeTags == "tag with spaces\nword\" OR *::child")
        model.modeIndex = 2; model.amount = 31; #expect(!model.canSubmit)
        model.amount = 0; #expect(!model.canSubmit)
        model.amount = 30; #expect(model.canSubmit)
        model.modeIndex = 0; model.amount = -4; #expect(model.canSubmit && model.customRequest.amount == -4)
        model.cancel()
        #expect(service.defaultsReads == 1 && service.customRequests.count == 1)
    }

    @Test func duplicateWriteIsReservedAndAChangedCollectionRejectsTheLateResult() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        let gate = FilteredStudyGate(); service.saveGate = gate
        model.create(search: "is:due"); model.definition.name = "One operation"
        model.submit(); model.submit()
        #expect(model.busy && !model.canSubmit && !owner.canStudy)
        await gate.entered()
        #expect(service.writes == 1)
        owner.receiveLifecycle(.ready(generation: 12))
        gate.release(); await model.waitForOperation()
        #expect(owner.navigation.sheet == nil && model.failure == nil && !model.operationFailed)
        #expect(owner.navigation.selectedDeck == nil)
    }

    @Test func laterNavigationWinsOverACommittedSaveAndLateRead() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        let gate = FilteredStudyGate(); service.saveGate = gate
        model.create(search: "is:due"); model.definition.name = "Saved elsewhere"
        model.submit(); await gate.entered()
        owner.navigation.show(.browse)
        gate.release(); await model.waitForOperation()
        #expect(owner.navigation.section == .browse && owner.navigation.selectedDeck == nil)
        #expect(model.failure == nil && !model.operationFailed)
        model.cancel()
        let readGate = FilteredStudyGate(); service.readGate = readGate
        model.edit(3); await readGate.entered()
        owner.navigation.collectionReplaced()
        readGate.release(); await model.waitForOperation()
        #expect(!model.loaded && owner.navigation.sheet == nil)
    }

    @Test func savedResultRetriesReadsWithoutRepeatingTheWriteAndSelectsTheDeck() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        service.refuse = false
        model.create(search: "is:due"); model.definition.name = "Created"
        owner.loadDeckTree = { throw BridgeError.internal("read failed") }
        model.submit(); await model.waitForOperation()
        #expect(model.failure == .refresh && model.needsRefresh && !model.canSubmit && service.writes == 1)
        owner.loadDeckTree = { Self.tree(generation: 11) }
        model.refresh(); await model.waitForOperation()
        #expect(service.writes == 1 && owner.navigation.sheet == nil)
        #expect(owner.navigation.homeDeckPage == DeckID(3))
    }

    @Test func filteredDeckStudyAndSettingsUseTheNormalNavigationRoutes() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service)
        #expect(owner.offersStudy(deckID: 3))
        owner.openDeckOptions(deckID: 3)
        await owner.filteredStudy.waitForOperation()
        #expect(owner.navigation.sheet == .filteredStudy && owner.filteredStudy.editingDeck == 3)
        #expect(!owner.navigation.showsDeckOptions)
        owner.filteredStudy.cancel()
        owner.filteredStudy.empty(3); await owner.filteredStudy.waitForOperation()
        owner.filteredStudy.rebuild(3); await owner.filteredStudy.waitForOperation()
        #expect(service.emptied == [3] && service.rebuilt == [3])
        #expect(!owner.filteredStudy.canCustom(3))
        #expect(!owner.deckActions.canPresent(.subdeck(3)))
    }

    @Test(arguments: [0, 1], [-5, 5])
    func committedDailyAdjustmentRefreshesWithoutRepeatingSignedWrite(mode: Int, amount: Int) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        model.custom(1); await model.waitForOperation()
        model.modeIndex = mode; model.amountText = String(amount)
        service.customError = .commitCompleted(sequence: 42, message: "Saved result unavailable")
        var reads = 0, selections = 0
        owner.loadDeckTree = { reads += 1; throw BridgeError.internal("Read unavailable") }
        owner.saveSelectedDeck = { _ in selections += 1; return 11 }
        model.submit(); model.submit(); await model.waitForOperation()
        #expect(service.customRequests.count == 1 && service.customRequests[0].amount == Int32(amount))
        #expect(reads == 1 && model.failure == .refresh && model.needsRefresh && !model.canSubmit)
        model.submit(); model.confirmEmpty(); model.load(); await model.waitForOperation()
        #expect(service.writes == 1 && service.defaultsReads == 1 && reads == 1)
        owner.loadDeckTree = { reads += 1; return Self.tree(generation: 11, review: 19) }
        model.refresh(); await model.waitForOperation()
        #expect(reads >= 2 && owner.deck(1)?.counts.review == 19)
        #expect(model.failure == .saved && !model.needsRefresh && !model.canSubmit)
        #expect(owner.navigation.sheet == .customStudy(1) && selections == 0)
        model.submit(); model.confirmEmpty(); model.refresh(); await model.waitForOperation()
        #expect(service.writes == 1 && selections == 0)
        model.cancel()
        #expect(owner.navigation.sheet == nil)
    }

    @Test(arguments: [0, 1], [-5, 5])
    func precommitDailyAdjustmentFailurePreservesEditableDraftAndAllowsRetry(mode: Int, amount: Int) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        model.custom(1); await model.waitForOperation()
        model.modeIndex = mode; model.amountText = String(amount)
        model.includeTags = "keep this tag"
        service.customError = .invalidArgument("Rejected before commit")
        var reads = 0
        owner.loadDeckTree = { reads += 1; return Self.tree(generation: 11) }
        model.submit(); await model.waitForOperation()
        #expect(model.failure == .write && model.canSubmit && !model.needsRefresh && reads == 0)
        #expect(model.amountText == String(amount) && model.includeTags == "keep this tag")
        model.amountText = String(amount + 1)
        model.submit(); await model.waitForOperation()
        #expect(service.customRequests.map(\.amount) == [Int32(amount), Int32(amount + 1)])
        #expect(model.failure == .write && model.canSubmit && reads == 0)
    }

    @Test(arguments: [false, true])
    func committedDefinitionRefreshesWithoutGuessingADeckIdentity(editing: Bool) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        if editing { model.edit(3); await model.waitForOperation() }
        else { model.create(search: "is:due") }
        model.definition.name = "Saved definition"
        service.saveError = .commitCompleted(sequence: 43, message: "Saved result unavailable")
        var selections = 0
        owner.saveSelectedDeck = { _ in selections += 1; return 11 }
        owner.loadDeckTree = { Self.tree(generation: 11, review: 23) }
        model.submit(); await model.waitForOperation()
        #expect(service.writes == 1 && owner.deck(3)?.counts.review == 23)
        #expect(model.failure == .saved && !model.canSubmit && !model.canSaveEmpty && !model.needsRefresh)
        #expect(model.definition.name == "Saved definition" && owner.navigation.sheet == .filteredStudy)
        #expect(selections == 0 && owner.navigation.homeDeckPage == nil)
        model.submit(); model.confirmEmpty(); model.load(); await model.waitForOperation()
        #expect(service.writes == 1 && selections == 0)
    }

    @Test(arguments: [false, true])
    func committedEmptyAndRebuildRefreshTheirRealDeckState(empty: Bool) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        service.mutationError = .commitCompleted(sequence: 44, message: "Saved result unavailable")
        owner.loadDeckTree = { Self.tree(generation: 11, review: 0) }
        if empty { model.empty(3) } else { model.rebuild(3) }
        await model.waitForOperation()
        #expect(owner.deck(3)?.counts.review == 0 && !model.operationFailed)
        #expect(service.emptied.count + service.rebuilt.count == 1)
    }

    @Test(arguments: [false, true], [false, true])
    func committedMutationRefreshFailureRecoversWithoutReplaying(empty: Bool, resultUnavailable: Bool) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        if resultUnavailable { service.mutationError = .commitCompleted(sequence: 44, message: "Saved result unavailable") }
        var reads = 0
        owner.loadDeckTree = { reads += 1; throw BridgeError.internal("Refresh unavailable") }
        if empty { model.empty(3) } else { model.rebuild(3) }
        await model.waitForOperation()
        #expect(reads == 1 && model.operationFailed && model.operationNeedsRefresh)
        #expect(service.emptied == (empty ? [3] : []) && service.rebuilt == (empty ? [] : [3]))
        // Exercise exactly the command used by the native alert, including
        // duplicate presses and a second failed refresh.
        model.refreshOperation(); model.refreshOperation(); await model.waitForOperation()
        #expect(reads == 2 && model.operationFailed && model.operationNeedsRefresh)
        model.operationFailed = false
        // Dismissing the alert and choosing Empty/Rebuild again is also read-only.
        if empty { model.empty(3) } else { model.rebuild(3) }
        await model.waitForOperation()
        #expect(reads == 3 && service.emptied.count + service.rebuilt.count == 1)
        owner.loadDeckTree = { reads += 1; return Self.tree(generation: 11, review: 0) }
        model.refreshOperation(); await model.waitForOperation()
        #expect(owner.deck(3)?.counts.review == 0 && !model.operationFailed && !model.operationNeedsRefresh)
        #expect(service.emptied.count + service.rebuilt.count == 1)
        #expect(owner.navigation.sheet == nil && owner.navigation.homeDeckPage == nil)
    }

    @Test(arguments: [false, true])
    func precommitMutationFailureRemainsRetryable(empty: Bool) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        service.mutationError = .invalidArgument("Rejected before commit")
        var reads = 0
        owner.loadDeckTree = { reads += 1; return Self.tree(generation: 11, review: 0) }
        if empty { model.empty(3) } else { model.rebuild(3) }
        await model.waitForOperation()
        #expect(model.operationFailed && !model.operationNeedsRefresh && reads == 0)
        model.refreshOperation(); await model.waitForOperation()
        #expect(reads == 0 && service.emptied.count + service.rebuilt.count == 1)
        service.mutationError = nil
        if empty { model.empty(3) } else { model.rebuild(3) }
        await model.waitForOperation()
        #expect(!model.operationFailed && !model.operationNeedsRefresh)
        #expect(service.emptied.count + service.rebuilt.count == 2 && reads >= 1)
    }

    @Test(arguments: [false, true])
    func unacceptedMutationRefreshIsAlsoRefreshOnly(empty: Bool) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        // A nonthrowing read from another generation was not a successful refresh.
        owner.loadDeckTree = { Self.tree(generation: 12) }
        if empty { model.empty(3) } else { model.rebuild(3) }
        await model.waitForOperation()
        #expect(model.operationFailed && model.operationNeedsRefresh)
        owner.loadDeckTree = { Self.tree(generation: 11, review: 0) }
        model.refreshOperation(); await model.waitForOperation()
        #expect(!model.operationFailed && !model.operationNeedsRefresh && owner.deck(3)?.counts.review == 0)
        #expect(service.emptied.count + service.rebuilt.count == 1)
    }

    @Test(arguments: ["navigation", "sheet", "notReady", "replacement", "invalidated"], [false, true])
    func lateMutationRefreshFailureCannotPublishIntoAStaleRoute(change: String, empty: Bool) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        let gate = FilteredStudyGate()
        owner.loadDeckTree = { await gate.hold(); throw BridgeError.internal("Refresh unavailable") }
        if empty { model.empty(3) } else { model.rebuild(3) }
        await gate.entered()
        switch change {
        case "navigation": owner.navigation.show(.settings)
        case "sheet": owner.navigation.present(.collectionExport)
        case "notReady": owner.receiveLifecycle(.opening)
        case "replacement": owner.receiveLifecycle(.ready(generation: 12))
        default: model.invalidate()
        }
        gate.release(); await model.waitForOperation()
        #expect(!model.operationFailed && !model.operationNeedsRefresh)
        #expect(service.emptied.count + service.rebuilt.count == 1)
        if change == "navigation" || change == "sheet" {
            owner.navigation.dismissSheet(); owner.navigation.show(.home)
            owner.loadDeckTree = { Self.tree(generation: 11, review: 0) }
            // The stale completion suppressed feedback, but retained the durable
            // boundary: the next command refreshes instead of replaying the write.
            if empty { model.empty(3) } else { model.rebuild(3) }
            await model.waitForOperation()
            #expect(service.emptied.count + service.rebuilt.count == 1 && owner.deck(3)?.counts.review == 0)
        }
    }

    @Test(arguments: [false, true])
    func replacementClearsCommittedMutationRecoveryAndCannotReadTheNewCollection(empty: Bool) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), first = owner.filteredStudy
        owner.loadDeckTree = { throw BridgeError.internal("Refresh unavailable") }
        if empty { first.empty(3) } else { first.rebuild(3) }
        await first.waitForOperation()
        #expect(first.operationFailed && first.operationNeedsRefresh)
        owner.receiveLifecycle(.ready(generation: 12))
        var reads = 0
        owner.loadDeckTree = { reads += 1; return Self.tree(generation: 12) }
        let next = owner.filteredStudy
        #expect(next !== first && !first.operationFailed && !first.operationNeedsRefresh)
        first.refreshOperation(); await first.waitForOperation()
        #expect(reads == 0 && service.emptied.count + service.rebuilt.count == 1)
        await owner.loadCounts()
        if empty { next.empty(3) } else { next.rebuild(3) }
        await next.waitForOperation()
        #expect(service.generations == [11, 12])
        #expect(service.emptied.count + service.rebuilt.count == 2)
    }

    @Test func dailyAdjustmentBoundsIncludeZeroAndRefuseAdjacentValuesInBothForms() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        model.custom(1); await model.waitForOperation()
        for mode in 0...1 {
            model.modeIndex = mode
            for amount in [-99_999, 0, 99_999] {
                model.amountText = String(amount)
                #expect(model.canSubmit && model.customRequest.amount == Int32(amount))
            }
            for amount in [-100_000, 100_000, Int32.min, Int32.max] {
                model.amountText = String(amount)
                #expect(!model.canSubmit)
                let writes = service.writes
                model.submit(); await model.waitForOperation()
                #expect(service.writes == writes && model.amountText == String(amount))
            }
        }
    }

    @Test func emptyConsentRequiresNoMatchesForTheExactDraftAndIsNeverImplicit() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        service.refuse = false
        model.edit(3); await model.waitForOperation()
        model.definition.name = "Empty candidate"
        model.confirmEmpty(); await model.waitForOperation()
        #expect(service.writes == 0 && !model.canSaveEmpty)
        service.saveError = .invalidArgument("invalid search")
        model.submit(); await model.waitForOperation()
        #expect(model.failure == .write && !model.canSaveEmpty)
        service.saveError = .deckRefused(.noMatches)
        model.submit(); await model.waitForOperation()
        #expect(model.failure == .noMatches && model.canSaveEmpty)
        #expect(model.definition.name == "Empty candidate" && model.usesSecondTerm)
        #expect(owner.navigation.sheet == .filteredStudy && service.emptyConsents == [false, false])
        model.secondTerm.search = "changed"
        #expect(!model.canSaveEmpty)
        model.confirmEmpty(); await model.waitForOperation()
        #expect(service.writes == 2)
        model.submit(); await model.waitForOperation()
        #expect(model.canSaveEmpty)
        model.confirmEmpty(); model.confirmEmpty(); await model.waitForOperation()
        #expect(service.emptyConsents == [false, false, false, true])
        #expect(service.saved.last?.terms.last?.search == "changed")
    }

    @Test func replacementRenewsTheModelAndRoutesNewOperationsToItsGeneration() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), first = owner.filteredStudy
        first.edit(3); await first.waitForOperation()
        owner.receiveLifecycle(.ready(generation: 12))
        owner.loadDeckTree = { Self.tree(generation: 12) }
        await owner.loadCounts()
        let next = owner.filteredStudy
        #expect(next !== first && !first.loaded)
        let previousCalls = service.generations.count
        next.edit(3); await next.waitForOperation(); next.cancel()
        next.custom(1); await next.waitForOperation(); next.cancel()
        next.empty(3); await next.waitForOperation()
        next.rebuild(3); await next.waitForOperation()
        #expect(service.generations.dropFirst(previousCalls) == [12, 12, 12, 12])
    }

    @Test func browseRequiresAnAvailableDestinationAndUsesTheCoreScope() async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        model.browseCards(1); await model.waitForOperation()
        #expect(service.generations.isEmpty && owner.navigation.section != .browse)
        owner.deckImportBrowseAvailable = true
        model.browseCards(1); await model.waitForOperation()
        #expect(owner.navigation.section == .browse && owner.navigation.browseSearch == service.scope)
    }

    @Test(arguments: ["current", "navigation", "sheet", "notReady", "replacement", "invalidated", "unavailable"], [false, true])
    func browseCompletionRequiresItsCurrentReadyRoute(change: String, failing: Bool) async {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        let gate = FilteredStudyGate(); service.scopeGate = gate
        service.scopeError = failing ? .internal("Scope read failed") : nil
        owner.deckImportBrowseAvailable = true
        model.browseCards(1); await gate.entered()
        #expect(model.busy && service.generations == [11])
        switch change {
        case "navigation": owner.navigation.show(.settings)
        case "sheet": owner.navigation.present(.collectionExport)
        case "notReady": owner.receiveLifecycle(.opening)
        case "replacement": owner.receiveLifecycle(.ready(generation: 12))
        case "invalidated": model.invalidate()
        case "unavailable": owner.deckImportBrowseAvailable = false
        default: break
        }
        gate.release(); await model.waitForOperation()
        #expect(!model.busy)
        #expect(model.operationFailed == (change == "current" && failing))
        #expect((owner.navigation.section == .browse) == (change == "current" && !failing))
        if change != "current" || failing { #expect(owner.navigation.browseSearch.isEmpty) }
    }

    @Test func activeSettingsUseReceiptsAndEditorsReplaceOnlyTheChosenSetting() async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        owner.navigation.openDeckPage(DeckID(1))
        let request = try #require(owner.deckPageRefreshRequest)
        await model.readActive(request)
        #expect(model.activeSettings(deck: 1)?.isEmpty == true, "Positive suggestions are not active")
        service.active = .init(newAmount: 7, reviewAmount: -2, token: "today-receipt")
        await model.readActive(request)
        model.editActive(try #require(owner.deckPageRefreshRequest), setting: .review, expected: try #require(model.activeSettings(deck: 1))); await model.waitForOperation()
        #expect(model.modeIndex == 1 && model.amountText == "-2" && model.editingSetting == .review)
        model.amountText = "4"; model.submit(); await model.waitForOperation()
        #expect(service.managed.last?.expected == "today-receipt")
        #expect(service.managed.last?.replaceDaily == true && service.customRequests.last?.mode == .increaseReview)
        #expect(model.failure == .write && model.amountText == "4")
        model.cancel()
        let next = try #require(owner.deckPageRefreshRequest)
        await model.readActive(next)
        model.clearActive(try #require(owner.deckPageRefreshRequest), setting: .new, expected: try #require(model.activeSettings(deck: 1))); await model.waitForOperation()
        #expect(service.customRequests.last?.amount == 0 && service.customRequests.last?.mode == .increaseNew)
        #expect(service.managed.last?.replaceDaily == true)
        owner.navigation.collectionReplaced()
        #expect(model.activeSettings(deck: 1) == nil)
    }

    @Test(.timeLimit(.minutes(1)), arguments: ["counts", "tree", "selection"])
    func activeDisplaySurvivesSamePageRefreshUntilFreshEvidence(change: String) async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        owner.navigation.openDeckPage(DeckID(1))
        let original = ActiveCustomStudy(newAmount: 7, token: "verified")
        service.active = original
        let before = try #require(owner.deckPageRefreshRequest)
        await model.readActive(before)

        let oldGate = FilteredStudyGate()
        defer { oldGate.release() }
        service.defaultsGate = oldGate
        service.active = .init(newAmount: 99, token: "obsolete")
        let obsolete = Task { await model.readActive(before) }
        await oldGate.entered()
        switch change {
        case "counts": owner.refreshCounts()
        case "tree":
            owner.loadDeckTree = { Self.tree(generation: 11, review: 8) }
            #expect(try await owner.refreshDeckNames(generation: 11))
        default: #expect(await owner.openDeckPage(deckID: 1).value)
        }
        let after = try #require(owner.deckPageRefreshRequest)
        #expect(after != before)
        #expect(model.activeSettings(deck: 1) == original)
        let freshGate = FilteredStudyGate()
        defer { freshGate.release() }
        service.defaultsGate = freshGate
        service.active = .init(token: "fresh-empty")
        let fresh = Task { await model.readActive(after) }
        await freshGate.entered()
        // Both storage reads are suspended across actual collection revisions.
        #expect(model.activeSettings(deck: 1) == original)
        oldGate.release(); await obsolete.value
        #expect(model.activeSettings(deck: 1) == original)
        freshGate.release(); await fresh.value
        #expect(model.activeSettings(deck: 1)?.isEmpty == true)
        #expect(model.activeSettings(deck: 1)?.token == "fresh-empty")
    }

    @Test(.timeLimit(.minutes(1)))
    func activeDisplayStaysWhileHomeAwaitsTheDeckPageRead() async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        owner.navigation.openDeckPage(DeckID(1))
        let original = ActiveCustomStudy(newAmount: 7, token: "verified")
        service.active = original
        let before = try #require(owner.deckPageRefreshRequest)
        await model.readActive(before)
        let gate = FilteredStudyGate()
        defer { gate.release() }
        owner.loadFixtureDeckEmptiness = { _ in await gate.hold(); return false }
        let refresh = Task {
            await owner.refreshDeckPage(before)
            await model.readActive(before)
        }
        await gate.entered()
        owner.refreshCounts()
        refresh.cancel()
        #expect(model.activeSettings(deck: 1) == original)
        gate.release(); await refresh.value
        #expect(service.defaultsReads == 1, "The obsolete Home task never reads active settings")
        #expect(model.activeSettings(deck: 1) == original)
    }

    @Test(.timeLimit(.minutes(1)), arguments: ["success", "failure", "cancel", "cancel-error"])
    func overlappingIdenticalActiveReadsCannotOverwriteNewerEvidence(outcome: String) async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        owner.navigation.openDeckPage(DeckID(1))
        let request = try #require(owner.deckPageRefreshRequest)
        service.active = .init(newAmount: 7, token: "verified")
        await model.readActive(request)
        let gate = FilteredStudyGate()
        defer { gate.release() }
        service.defaultsGate = gate
        service.active = .init(newAmount: 99, token: "older-read")
        service.defaultsError = outcome == "failure" ? .internal("Read unavailable") :
            (outcome == "cancel-error" ? .cancelled : nil)
        let older = Task { await model.readActive(request) }
        await gate.entered()
        service.defaultsGate = nil; service.defaultsError = nil
        service.active = .init(reviewAmount: 4, token: "newer-read")
        await model.readActive(request)
        if outcome.hasPrefix("cancel") { older.cancel() }
        gate.release(); await older.value
        #expect(model.activeSettings(deck: 1) == service.active)
        #expect(!model.activeReadFailed(deck: 1))
    }

    @Test(.timeLimit(.minutes(1)), arguments: ["failure", "cancel", "cancel-error"])
    func unsuccessfulActiveRefreshKeepsLastVerifiedDisplay(outcome: String) async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        owner.navigation.openDeckPage(DeckID(1))
        let original = ActiveCustomStudy(newAmount: 7, token: "verified")
        service.active = original
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        owner.refreshCounts()
        let request = try #require(owner.deckPageRefreshRequest), gate = FilteredStudyGate()
        defer { gate.release() }
        service.defaultsGate = gate
        service.active = .init(token: "not-verified")
        service.defaultsError = outcome == "failure" ? .internal("Read unavailable") :
            (outcome == "cancel-error" ? .cancelled : nil)
        let read = Task { await model.readActive(request) }
        await gate.entered()
        if outcome == "cancel" { read.cancel() }
        gate.release(); await read.value
        #expect(model.activeSettings(deck: 1) == original)
        #expect(model.activeReadFailed(deck: 1) == (outcome == "failure"))
        service.defaultsGate = nil; service.defaultsError = nil
        await model.readActive(request)
        #expect(model.activeSettings(deck: 1) == service.active)
        #expect(!model.activeReadFailed(deck: 1))
    }

    @Test(.timeLimit(.minutes(1)), arguments: ["edit", "clear"],
          ["pending-valid", "pending-replaced", "failed-valid", "failed-replaced"])
    func retainedControlsUseOnlyTheirRenderedReceipt(action: String, scenario: String) async throws {
        let replaced = scenario.hasSuffix("replaced"), failed = scenario.hasPrefix("failed")
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        owner.navigation.openDeckPage(DeckID(1))
        service.refuse = false
        let original = ActiveCustomStudy(newAmount: 7, token: "rendered")
        service.active = original
        let renderedPage = try #require(owner.deckPageRefreshRequest)
        await model.readActive(renderedPage)
        let rendered = try #require(model.activeSettings(deck: 1))
        owner.refreshCounts()
        let request = try #require(owner.deckPageRefreshRequest), gate = FilteredStudyGate()
        defer { gate.release() }
        service.defaultsGate = gate
        if replaced { service.active = .init(newAmount: 99, token: "replacement") }
        service.defaultsError = failed ? .internal("Read unavailable") : nil
        let read = Task { await model.readActive(request) }
        await gate.entered()
        if failed { gate.release(); await read.value }
        #expect(model.activeSettings(deck: 1) == original)
        #expect(model.activeReadFailed(deck: 1) == failed)
        service.defaultsGate = nil; service.defaultsError = nil
        if action == "edit" {
            model.editActive(renderedPage, setting: .new, expected: rendered)
            await model.waitForOperation()
            if replaced {
                #expect(model.failure == .changed && !model.loaded && !model.canSubmit)
            } else {
                #expect(model.loaded && model.canSubmit && model.amountText == "7")
                model.amountText = "12"
            }
            model.submit(); await model.waitForOperation()
        } else {
            model.clearActive(renderedPage, setting: .new, expected: rendered)
            await model.waitForOperation()
            #expect(model.operationFailed == replaced)
        }
        if replaced {
            #expect(service.active.token == "replacement")
            #expect(service.customRequests.isEmpty, "The replacement was neither edited nor cleared")
            #expect(service.managed.map(\.expected) == (action == "clear" ? ["rendered"] : []))
        } else {
            #expect(service.managed.count == 1 && service.managed.last?.expected == "rendered")
            #expect(service.customRequests.count == 1 && service.customRequests.last?.mode == .increaseNew)
            #expect(service.customRequests.last?.amount == (action == "clear" ? 0 : 12))
        }
        gate.release(); await read.value
    }

    @Test(arguments: ["edit", "clear"])
    func renderedControlsNeverAdoptReceiptPublishedBeforeTap(action: String) async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        owner.navigation.openDeckPage(DeckID(1))
        service.refuse = false
        service.active = .init(newAmount: 7, token: "rendered")
        let page = try #require(owner.deckPageRefreshRequest)
        await model.readActive(page)
        let rendered = try #require(model.activeSettings(deck: 1))
        service.active = .init(newAmount: 99, token: "published-before-tap")
        owner.refreshCounts()
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        #expect(model.activeSettings(deck: 1) == service.active)
        if action == "edit" {
            model.editActive(page, setting: .new, expected: rendered)
            await model.waitForOperation()
            #expect(model.failure == .changed && !model.loaded && !model.canSubmit)
            model.submit(); await model.waitForOperation()
        } else {
            model.clearActive(page, setting: .new, expected: rendered)
            await model.waitForOperation()
            #expect(model.operationFailed)
        }
        #expect(service.customRequests.isEmpty)
        #expect(service.managed.map(\.expected) == (action == "clear" ? ["rendered"] : []))
        #expect(service.active.token == "published-before-tap")
    }

    @Test func pendingAndRepeatedSelectionKeepVisitButReviewEndsIt() async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        let navigation = owner.navigation
        navigation.openDeckPage(DeckID(1))
        service.active = .init(newAmount: 7, token: "retained")
        let page = try #require(owner.deckPageRefreshRequest)
        await model.readActive(page)
        let visit = navigation.homeDeckPageVisit
        for deck in [Int64(1), 2] {
            let intent = navigation.beginDeckSelection(deck: DeckID(deck))
            #expect(navigation.homeDeckPageVisit == visit && navigation.visibleHomeDeckPage == DeckID(1))
            #expect(owner.deckPageRefreshRequest == nil)
            navigation.finishDeckSelection(intent: intent)
            #expect(navigation.homeDeckPageVisit == visit && model.activeSettings(deck: 1) == service.active)
        }
        navigation.openDeckPage(DeckID(1))
        #expect(navigation.homeDeckPageVisit == visit && model.activeSettings(deck: 1) == service.active)
        navigation.startReview(.init(deck: DeckID(1), session: NSObject()))
        #expect(navigation.visibleHomeDeckPage == nil && owner.deckPageRefreshRequest == nil)
        let reads = service.defaultsReads
        await model.readActive(page)
        #expect(service.defaultsReads == reads)
        navigation.endReview()
        #expect(navigation.homeDeckPageVisit != visit && model.activeSettings(deck: 1) == nil)
    }

    @Test(.timeLimit(.minutes(1)), arguments: ["navigation", "stack", "generation", "replacement", "invalidation", "filtered"])
    func activeReadsAndDisplayCannotEscapeTheirPage(change: String) async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        owner.navigation.openDeckPage(DeckID(1))
        service.active = .init(newAmount: 7, token: "old-page")
        let request = try #require(owner.deckPageRefreshRequest)
        await model.readActive(request)
        if change == "filtered" {
            service.defaultsError = .internal("Read unavailable")
            await model.readActive(request)
            #expect(model.activeReadFailed(deck: 1))
            service.defaultsError = nil
        }
        let gate = FilteredStudyGate()
        defer { gate.release() }
        service.defaultsGate = gate
        let read = Task { await model.readActive(request) }
        await gate.entered()
        switch change {
        case "navigation":
            owner.navigation.openDeckPage(DeckID(2))
            #expect(model.activeSettings(deck: 1) == nil && model.activeSettings(deck: 2) == nil)
            owner.navigation.openDeckPage(DeckID(1))
        case "stack":
            owner.navigation.push(.deckPage(DeckID(2)))
            #expect(model.activeSettings(deck: 1) == nil && model.activeSettings(deck: 2) == nil)
            owner.navigation.setPath([], for: .home)
        case "generation": owner.receiveLifecycle(.ready(generation: 12))
        case "replacement":
            owner.navigation.collectionReplaced()
            owner.navigation.openDeckPage(DeckID(1))
        case "invalidation": model.invalidate()
        default:
            let nodes = owner.decks.map { node in
                CountedDeckNode(id: node.id, name: node.name, filtered: true,
                    studyCollapsed: node.studyCollapsed, browserCollapsed: node.browserCollapsed,
                    counts: node.counts, children: node.children)
            }
            owner.loadDeckTree = { CountedDeckTree(generation: 11, nextChangeAt: Int64.max, nodes: nodes) }
            await owner.loadCounts()
        }
        #expect(model.activeSettings(deck: 1) == nil)
        if change == "filtered" { #expect(!model.activeReadFailed(deck: 1)) }
        gate.release(); await read.value
        #expect(model.activeSettings(deck: 1) == nil)
        if change == "filtered" { #expect(!model.activeReadFailed(deck: 1)) }
        service.defaultsGate = nil
        if change != "invalidation", let current = owner.deckPageRefreshRequest { await model.readActive(current) }
        model.editActive(request, setting: .new, expected: .init(newAmount: 7, token: "old-page"))
        model.clearActive(request, setting: .new, expected: .init(newAmount: 7, token: "old-page"))
        await model.waitForOperation()
        #expect(owner.navigation.sheet == nil && service.managed.isEmpty)
        let reads = service.defaultsReads
        if change == "filtered" {
            await model.readActive(try #require(owner.deckPageRefreshRequest))
            #expect(service.defaultsReads == reads)
        }
    }

    @Test func sessionEditorLoadsItsRecordedRequestAndClearUsesTheGuardedRelease() async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        let session = CustomStudyRequest(mode: .byState, amount: 12, state: .all,
            includeTags: ["a*b"], excludeTags: ["literal tag"])
        service.active = .init(sessionDeck: 3, sessionRequest: session, token: "shared-session")
        owner.navigation.openDeckPage(DeckID(1))
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        model.editActive(try #require(owner.deckPageRefreshRequest), setting: .session, expected: try #require(model.activeSettings(deck: 1))); await model.waitForOperation()
        #expect(model.customRequest == session)
        model.cancel()
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        model.clearActive(try #require(owner.deckPageRefreshRequest), setting: .session, expected: try #require(model.activeSettings(deck: 1))); await model.waitForOperation()
        #expect(service.managed.last?.clearSession == true && service.managed.last?.expected == "shared-session")
        #expect(service.emptied.isEmpty && service.customRequests.isEmpty)
    }

    @Test func staleActiveEditorDoesNotAdoptAReplacementReceipt() async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        owner.navigation.openDeckPage(DeckID(1))
        service.active = .init(newAmount: 5, token: "before-sync")
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        model.editActive(try #require(owner.deckPageRefreshRequest), setting: .new, expected: try #require(model.activeSettings(deck: 1)))
        service.active = .init(newAmount: 9, token: "after-sync")
        await model.waitForOperation()
        #expect(model.failure == .changed && !model.loaded && !model.canSubmit)
        model.submit(); await model.waitForOperation()
        #expect(service.managed.isEmpty)
    }

    @Test func resolvedDefaultOutsideCountedTreeCanReadEditAndClearActiveSession() async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        let nodes = owner.decks.filter { $0.id != 1 }
        owner.loadDeckTree = { CountedDeckTree(generation: 11, nextChangeAt: Int64.max, nodes: nodes) }
        await owner.loadCounts()
        let session = CustomStudyRequest(mode: .byState, amount: 12, state: .all, includeTags: [], excludeTags: [])
        service.active = .init(sessionDeck: 3, sessionRequest: session, token: "default-session")
        owner.navigation.openDeckPage(DeckID(1))
        #expect(owner.deck(1) == nil && owner.deckPage(1) == nil && !model.canCustom(1))
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        #expect(service.defaultsReads == 0)

        // The existing New Deck > Default route supplies this resolved page.
        try #require(await owner.openDeckPage(.init(id: 1, name: "Default",
            counts: .init(new: 0, learning: 0, review: 0))).value)
        #expect(owner.deck(1) == nil && model.canCustom(1))
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        #expect(model.activeSettings(deck: 1)?.sessionDeck == 3)
        model.editActive(try #require(owner.deckPageRefreshRequest), setting: .session, expected: try #require(model.activeSettings(deck: 1))); await model.waitForOperation()
        #expect(model.loaded && model.canSubmit && model.sourceName == "Default")
        #expect(model.customRequest == session)
        model.cancel()
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        model.clearActive(try #require(owner.deckPageRefreshRequest), setting: .session, expected: try #require(model.activeSettings(deck: 1))); await model.waitForOperation()
        #expect(service.managed.count == 1 && service.managed.last?.clearSession == true)
        #expect(service.managed.last?.expected == "default-session")

        owner.navigation.openDeckPage(DeckID(3))
        let reads = service.defaultsReads
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        #expect(!model.canCustom(3) && service.defaultsReads == reads)
        #expect(!model.canCustom(1), "An old Default projection cannot be reused after navigation")
        try #require(await owner.openDeckPage(.init(id: 999, name: "Missing",
            counts: .init(new: 0, learning: 0, review: 0))).value)
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        #expect(!model.canCustom(999) && service.defaultsReads == reads)
    }

    @Test(arguments: ["rollover", "session", "generic"])
    func loadedActiveEditorRequiresReopenAfterAuthoritativeStaleFailure(change: String) async throws {
        let service = FilteredStudySpy(), owner = await makeOwner(service), model = owner.filteredStudy
        let session = CustomStudyRequest(mode: .byState, amount: 12, state: .all, includeTags: [], excludeTags: [])
        service.active = change == "session"
            ? .init(sessionDeck: 3, sessionRequest: session, token: "loaded-session")
            : .init(newAmount: 5, token: "loaded-day")
        owner.navigation.openDeckPage(DeckID(1))
        await model.readActive(try #require(owner.deckPageRefreshRequest))
        model.editActive(try #require(owner.deckPageRefreshRequest), setting: change == "session" ? .session : .new, expected: try #require(model.activeSettings(deck: 1)))
        await model.waitForOperation()
        try #require(model.loaded && model.canSubmit)
        let expected = service.active.token
        if change == "generic" { service.customError = .internal("Write unavailable") }
        else { service.active = .init(newAmount: 3, token: "fresh-state") }
        model.submit(); await model.waitForOperation()
        #expect(service.managed.count == 1 && service.managed.last?.expected == expected)
        if change == "generic" {
            #expect(model.failure == .write && model.loaded && model.canSubmit)
            #expect(model.defaults?.active.token == expected)
        } else {
            #expect(model.failure == .changed && !model.loaded && !model.canSubmit)
            #expect(model.defaults == nil && model.activeSettings(deck: 1) == nil)
            #expect(service.customRequests.isEmpty, "The stale request never reached a write")
            let reads = service.defaultsReads
            model.submit(); model.load(); await model.waitForOperation()
            #expect(service.managed.count == 1 && service.defaultsReads == reads)
            model.cancel(); model.custom(1); await model.waitForOperation()
            #expect(model.loaded && model.canSubmit && model.defaults?.active.token == "fresh-state")
            model.submit(); await model.waitForOperation()
            #expect(service.managed.last?.expected == "fresh-state")
            #expect(model.failure == .write, "A fresh form still distinguishes a generic write refusal")
        }
        model.cancel()
    }

    private func makeOwner(_ service: FilteredStudySpy) async -> ReviewCollection {
        var configuration = LaunchConfiguration()
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(), filteredStudyService: service)
        owner.loadDeckTree = { Self.tree(generation: 11) }
        owner.saveSelectedDeck = { _ in 11 }
        owner.receiveLifecycle(.ready(generation: 11)); await owner.loadCounts()
        return owner
    }
    private static func tree(generation: UInt64, review: UInt32 = 4) -> CountedDeckTree {
        let counts = ReviewCounts(new: 0, learning: 0, review: review)
        return .init(generation: generation, nextChangeAt: Int64.max, nodes: [
            .init(id: 1, name: "Source*_\"::OR", filtered: false, studyCollapsed: false, browserCollapsed: false, counts: counts, children: []),
            .init(id: 2, name: "Second", filtered: false, studyCollapsed: false, browserCollapsed: false, counts: counts, children: []),
            .init(id: 3, name: "Filtered", filtered: true, studyCollapsed: false, browserCollapsed: false, counts: counts, children: [])
        ])
    }
}

@MainActor private final class FilteredStudySpy: FilteredStudyService {
    var active = ActiveCustomStudy(token: "synthetic-receipt")
    var managed: [(expected: String, replaceDaily: Bool, clearSession: Bool)] = []
    func manageCustom(deck: Int64, request: CustomStudyRequest, expected: String, replaceDaily: Bool,
                      clearSession: Bool, generation: UInt64) async throws(BridgeError) -> Int64 {
        managed.append((expected, replaceDaily, clearSession))
        guard expected == active.token else { throw .stale(table: .decks, key: String(deck)) }
        if clearSession { generations.append(generation); return deck }
        return try await custom(deck: deck, request: request, generation: generation)
    }
    var scope = "did:1,4"
    var generations: [UInt64] = []
    var emptyConsents: [Bool] = []
    var saveError: BridgeError?
    var customError: BridgeError?
    var mutationError: BridgeError?
    var scopeGate: FilteredStudyGate?
    var scopeError: BridgeError?
    func deckScope(deck: Int64, generation: UInt64) async throws(BridgeError) -> String {
        generations.append(generation)
        await scopeGate?.hold()
        if let scopeError { throw scopeError }
        return scope
    }
    var refuse = true
    var saveGate: FilteredStudyGate?
    var readGate: FilteredStudyGate?
    var saved: [FilteredStudyDefinition] = []
    var customRequests: [CustomStudyRequest] = []
    var rebuilt: [Int64] = []
    var emptied: [Int64] = []
    var defaultsGate: FilteredStudyGate?
    var defaultsError: BridgeError?
    var defaultsReads = 0
    var writes: Int { saved.count + customRequests.count }
    var value = FilteredStudyDefinition(name: "Imported", terms: [
        .init(search: "is:due", limit: 100, order: 1), .init(search: "is:new", limit: 20, order: 6)
    ], reschedule: false, againSeconds: 13, hardSeconds: 97, goodSeconds: 7)
    func definition(deck: Int64, generation: UInt64) async throws(BridgeError) -> FilteredStudyDefinition {
        generations.append(generation)
        await readGate?.hold(); return value
    }
    func save(deck: Int64?, definition: FilteredStudyDefinition, allowEmpty: Bool, generation: UInt64) async throws(BridgeError) -> Int64 {
        generations.append(generation); emptyConsents.append(allowEmpty)
        saved.append(definition)
        if let saveError, !allowEmpty { throw saveError }
        if let saveGate { await saveGate.hold(); return 3 }
        if refuse { throw .invalidArgument("zero matches or invalid definition") }
        return 3
    }
    func rebuild(deck: Int64, generation: UInt64) async throws(BridgeError) {
        generations.append(generation); rebuilt.append(deck)
        if let mutationError { throw mutationError }
    }
    func empty(deck: Int64, generation: UInt64) async throws(BridgeError) {
        generations.append(generation); emptied.append(deck)
        if let mutationError { throw mutationError }
    }
    func custom(deck: Int64, request: CustomStudyRequest, generation: UInt64) async throws(BridgeError) -> Int64 {
        generations.append(generation); customRequests.append(request)
        if let customError { throw customError }
        if refuse { throw .invalidArgument("zero matches") }
        return request.mode == .increaseNew || request.mode == .increaseReview ? deck : 3
    }
    func customDefaults(deck: Int64, generation: UInt64) async throws(BridgeError) -> CustomStudyDefaults {
        generations.append(generation); defaultsReads += 1
        let active = active, error = defaultsError
        await defaultsGate?.hold()
        if let error { throw error }
        return .init(availableNew: 731, availableReview: 82, extendNew: 14, extendReview: 27,
                     includeTags: ["language::a*b"], excludeTags: ["draft"], active: active)
    }
}

@MainActor private final class FilteredStudyGate {
    private var started = false
    private var entry: CheckedContinuation<Void, Never>?
    private var continuation: CheckedContinuation<Void, Never>?
    func entered() async {
        if started { return }
        await withCheckedContinuation { entry = $0 }
    }
    func hold() async {
        started = true; entry?.resume(); entry = nil
        await withCheckedContinuation { continuation = $0 }
    }
    func release() { continuation?.resume(); continuation = nil }
}

// Lifecycle work uses the serialized real-service owner, in a disposable synthetic
// collection, so a background transition never touches another suite’s SDK.
extension ReviewCollectionStartupTests {
    @Test(arguments: ["browse", "empty", "rebuild"], [false, true])
    func filteredStudyFailureWhileHiddenOrResumingNeverPublishesAnAlert(command: String, resume: Bool) async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        var configuration = LaunchConfiguration()
        configuration.collectionLocation = AppModel.CollectionLocation(directory: root.appending(path: "Collection"))
        configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
        let service = FilteredStudySpy(), gate = FilteredStudyGate()
        let owner = ReviewCollection(configuration: configuration, navigation: AppNavigation(),
            providerDirectory: root.appending(path: "synthetic-installation"), filteredStudyService: service)
        do {
            await owner.start()
            owner.entry.inspect(try #require(Bundle.module.url(forResource: "review", withExtension: "colpkg")))
            await owner.entry.waitForCompletion()
            owner.entry.confirm(); await owner.entry.waitForCompletion(); await owner.studyPreparation.waitForJob()
            try #require(owner.state == .ready)
            if owner.policy != .ok { await owner.enableFsrs() }
            owner.navigation.dismissSheet()
            owner.deckImportBrowseAvailable = true
            let model = owner.filteredStudy
            if command == "browse" {
                service.scopeGate = gate; service.scopeError = .internal("Scope read failed")
                model.browseCards(1)
            } else {
                let generation = owner.generation
                let tree = CountedDeckTree(generation: generation, nextChangeAt: Int64.max, nodes: [
                    .init(id: 3, name: "Synthetic Filtered", filtered: true, studyCollapsed: false, browserCollapsed: false,
                          counts: .init(new: 0, learning: 0, review: 4), children: [])
                ])
                owner.loadDeckTree = { tree }; await owner.loadCounts()
                owner.loadDeckTree = { await gate.hold(); throw BridgeError.internal("Refresh unavailable") }
                service.mutationError = .commitCompleted(sequence: 44, message: "Saved result unavailable")
                if command == "empty" { model.empty(3) } else { model.rebuild(3) }
            }
            await gate.entered()
            if command != "browse" {
                let tree = CountedDeckTree(generation: owner.generation, nextChangeAt: Int64.max, nodes: owner.decks)
                owner.loadDeckTree = { tree }
            }
            owner.setForeground(false)
            if resume { owner.setForeground(true) }
            #expect(resume ? owner.resuming : !owner.foreground)
            gate.release(); await model.waitForOperation()
            #expect(!model.operationFailed && !model.operationNeedsRefresh && owner.navigation.section != .browse)
            await owner.waitForLifecycle()
            #expect(!model.operationFailed && !model.operationNeedsRefresh, "The suppressed failure cannot appear after lifecycle completion")
            #expect(await owner.close())
        } catch {
            gate.release(); await owner.filteredStudy.waitForOperation()
            _ = await owner.close()
            throw error
        }
    }
}
