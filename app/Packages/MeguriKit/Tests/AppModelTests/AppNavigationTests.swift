import Foundation
import CoreBridge
import Observation
import SwiftUI
import Testing

import AppModel

/// The navigation model above the layout switch (U150, KTD10): one state,
/// read by the tab layout and the sidebar layout alike (R2–R5, R17–R23,
/// R25).
@MainActor
@Suite struct AppNavigationTests {
    private let spanishMining = DeckID(1_700_000_000_001)
    private let japanese = DeckID(1_700_000_000_002)

    @Test func activityBrowseStartsAtTheRootAndCarriesADeckBeforeTheDay() {
        let navigation = AppNavigation()
        let deck = FilterValue.deck(id: 5, native: "Languages", tree: [5, 6])
        let date = Date(timeIntervalSince1970: 1_794_614_400)
        navigation.browseSearch = "old search"
        navigation.openBrowseNote()
        navigation.show(.stats)
        navigation.showActivityInBrowse(cardIDs: [12, 38], date: date, deck: deck)
        let day = FilterValue.studiedOn(cardIDs: [12, 38])
        #expect(navigation.section == .browse && navigation.path(.browse).isEmpty)
        #expect(!navigation.showsBrowseNote && navigation.compactPath(.browse).isEmpty)
        #expect(navigation.browseSearch.isEmpty)
        let entry = navigation.takeBrowseEntryQuery()
        #expect(entry?.query == FilterQuery(tokens: [.value([deck], negated: false), .value([day], negated: false)]))
        #expect(entry?.dates == [day: date])
        #expect(navigation.takeBrowseEntryQuery() == nil)
    }

    @Test func anEmptyDayDoesNothingAndATextEntryReplacesAStructuredOne() {
        let navigation = AppNavigation()
        navigation.showActivityInBrowse(cardIDs: [], date: Date(timeIntervalSince1970: 0))
        #expect(navigation.section == .home && navigation.browseEntryQuery == nil)
        navigation.showActivityInBrowse(cardIDs: [1], date: Date(timeIntervalSince1970: 0))
        navigation.browseSearch = "cid:2"
        #expect(navigation.browseEntryQuery == nil && navigation.browseEntryDates.isEmpty)
    }

    @Test func statisticsEntriesUseTheVisibleDeckBeforeChangingSection() {
        let navigation = AppNavigation()
        var scopes: [DeckID?] = []
        navigation.statisticsDeckSelection = { deck in
            #expect(navigation.section == .home)
            scopes.append(deck)
        }
        // A tab entry after study → Done uses the deck still on screen.
        navigation.openDeckPage(spanishMining)
        navigation.startReview(ReviewPresentation(deck: spanishMining, session: FeatureModel()))
        navigation.endReview()
        navigation.selectTab(.stats)
        #expect(scopes == [spanishMining])
        navigation.openHome()
        navigation.select(.section(.stats)) // Also View › Statistics on Mac.
        #expect(scopes == [spanishMining, nil])
        // A pushed deck page takes priority over Home's underlying page.
        navigation.openDeckPage(spanishMining)
        navigation.push(.deckPage(japanese))
        navigation.selectFromSidebar(.section(.stats))
        #if os(macOS)
        #expect(scopes.count == 2, "Sidebar feedback must not change Statistics")
        if let intent = navigation.macSidebarSelectionID { navigation.commitMacSidebarSelection(intent) }
        #endif
        #expect(scopes == [spanishMining, nil, japanese])
    }

    @Test func statisticsIgnoresAHiddenCurrentDeckAndPreservesUnrelatedRoundTrips() {
        let navigation = AppNavigation(restoring: UIState(section: .home, selectedDeck: spanishMining, sidebarVisible: true))
        navigation.adoptLaunchLayout(.compact)
        var scopes: [DeckID?] = []
        navigation.statisticsDeckSelection = { scopes.append($0) }
        navigation.selectTab(.stats)
        #expect(scopes.count == 1 && scopes[0] == nil)
        navigation.selectTab(.browse)
        navigation.selectTab(.stats)
        navigation.select(.section(.stats))
        navigation.show(.settings)
        navigation.show(.stats)
        #expect(scopes.count == 1)
        navigation.openDeckPage(spanishMining)
        navigation.openDeckStatistics(japanese)
        #expect(scopes == [nil, japanese], "The explicit command wins over Spanish")
    }

    #if os(macOS)
    @Test func sidebarFeedbackDoesNotMountOrSaveBeforeTheFrameCommit() throws {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        navigation.push(.deckOptions(spanishMining))
        var saves: [DeckID] = []
        navigation.deckSelectionAction = { saves.append($0) }
        let restored = navigation.uiState
        navigation.selectFromSidebar(.section(.browse))
        let first = try #require(navigation.macSidebarSelectionID)
        #expect(navigation.displayedSidebarSelection == .section(.browse))
        #expect(navigation.section == .home)
        #expect(navigation.detailPath == [.deckOptions(spanishMining)])
        #expect(navigation.uiState == restored)
        #expect(!navigation.destinationActionsAvailable)
        navigation.selectFromSidebar(.deck(japanese))
        let latest = try #require(navigation.macSidebarSelectionID)
        #expect(saves.isEmpty)
        navigation.commitMacSidebarSelection(first)
        #expect(saves.isEmpty)
        #expect(navigation.macSidebarSelectionID == latest)
        navigation.commitMacSidebarSelection(latest)
        #expect(saves == [japanese])
    }

    @Test func aNewRouteBackOrSheetCancelsTheSidebarFrameCommit() throws {
        let navigation = AppNavigation()
        navigation.push(.deckOptions(spanishMining))
        navigation.selectFromSidebar(.section(.browse))
        let beforeBack = try #require(navigation.macSidebarSelectionID)
        navigation.detailPath = []
        navigation.commitMacSidebarSelection(beforeBack)
        #expect(navigation.section == .home)
        navigation.selectFromSidebar(.section(.browse))
        let beforeRoute = try #require(navigation.macSidebarSelectionID)
        navigation.select(.section(.noteTypes))
        navigation.commitMacSidebarSelection(beforeRoute)
        #expect(navigation.section == .noteTypes)
        navigation.selectFromSidebar(.section(.home))
        let beforeSheet = try #require(navigation.macSidebarSelectionID)
        navigation.present(.collectionExport)
        navigation.commitMacSidebarSelection(beforeSheet)
        #expect(navigation.section == .noteTypes)
        #expect(!navigation.sidebarInteractionPending)
    }

    @Test func repeatedClickKeepsItsFenceAndDoubleClickCompletionButNewIntentCancelsBoth() throws {
        let navigation = AppNavigation()
        var studies = 0
        navigation.selectFromSidebar(.deck(japanese))
        let intent = try #require(navigation.macSidebarSelectionID)
        navigation.afterMacSidebarSelection { studies += 1 }
        navigation.selectFromSidebar(.deck(japanese))
        #expect(navigation.macSidebarSelectionID == intent)
        #expect(studies == 0)
        navigation.commitMacSidebarSelection(intent)
        #expect(studies == 1)
        navigation.selectFromSidebar(.deck(spanishMining))
        let cancelled = try #require(navigation.macSidebarSelectionID)
        navigation.afterMacSidebarSelection { studies += 1 }
        navigation.cancelMacSidebarSelection()
        navigation.commitMacSidebarSelection(cancelled)
        #expect(studies == 1)
        #expect(navigation.homeDeckPage == japanese)
        #expect(navigation.displayedSidebarSelection == .deck(japanese))
    }

    /// The row's frame redraws the sidebar alone: a press changes what its rows
    /// read, and nothing the detail, the commands or the stacks read, even
    /// when a second press supersedes the first.
    @Test func aSidebarPressInvalidatesOnlyTheRowsFeedback() throws {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        let fired = ObservationFired()
        func observeDetail() {
            withObservationTracking {
                _ = navigation.pendingDeckPage
                _ = navigation.sidebarSelection
                _ = navigation.section
                _ = navigation.detailPath
                _ = navigation.homeDeckPage
                _ = navigation.sidebarInteractionPending
                _ = navigation.destinationActionsAvailable
            } onChange: { fired.detail = true }
        }
        observeDetail()
        withObservationTracking { _ = navigation.displayedSidebarSelection } onChange: { fired.rows = true }
        navigation.selectFromSidebar(.section(.stats))
        navigation.selectFromSidebar(.section(.browse))
        #expect(fired.rows)
        #expect(!fired.detail)
        #expect(navigation.sidebarInteractionPending && !navigation.destinationActionsAvailable)
        // The commit is the detail's change.
        navigation.commitMacSidebarSelection(try #require(navigation.macSidebarSelectionID))
        #expect(fired.detail)
        #expect(navigation.section == .browse)
        #expect(!navigation.sidebarInteractionPending)
    }
    #endif

    /// A stand-in for a feature's model (U175's review session, U195's Add
    /// draft): only its identity matters here.
    private final class FeatureModel {
        var revealed = false
    }

    @Test func studyFormsKeepTheirOriginAcrossLayoutsAndReplacementDismissesThem() {
        let navigation = AppNavigation()
        navigation.openDeckPage(japanese)
        navigation.present(.filteredStudy)
        navigation.adoptLaunchLayout(.compact)
        #expect(navigation.sheet == .filteredStudy)
        #expect(navigation.compactPath(.decks) == [.deckPage(japanese)])
        #expect(!navigation.showsDeckOptions)
        navigation.dismissSheet()
        #expect(navigation.homeDeckPage == japanese)
        navigation.present(.customStudy(japanese.rawValue))
        navigation.adoptLaunchLayout(.sidebar)
        #expect(navigation.sheet == .customStudy(japanese.rawValue))
        navigation.collectionReplaced()
        #expect(navigation.sheet == nil && navigation.selectedDeck == nil)
    }

    // MARK: Structure (R17, R18)

    @Test func theCompactLayoutHasFourTabsAndNoteTypesIsNotOne() {
        // N25.1: Statistics between Decks and Browse.
        #expect(CompactTab.allCases == [.decks, .stats, .browse, .settings])
        #expect(CompactTab.allCases.map(\.section) == [.home, .stats, .browse, .settings])
        // Note Types lives in the Settings tab (R18).
        #expect(AppSection.noteTypes.tab == .settings)
    }

    @Test func theSidebarListsItsSectionsInOrder() {
        // N25.1: Statistics second, under Today.
        #expect(AppSection.sidebar == [.home, .stats, .browse, .noteTypes, .settings])
    }

    /// Statistics shows where its page has a layout (the Mac, the iPad), second under Today
    /// (N25.1, plan U307's part for those platforms); the iPhone waits for U304.
    @Test func statisticsShowsOnTheMacAndTheIPadSecondUnderToday() {
        #expect(AppSection.statisticsShown(on: .mac))
        #expect(AppSection.statisticsShown(on: .pad))
        // U304: the narrow page exists, so the iPhone and the Duo show it too.
        #expect(AppSection.statisticsShown(on: .phone))
        #expect(AppSection.productSidebar(on: .mac, statistics: true) == [.home, .stats, .browse, .noteTypes])
        #expect(AppSection.productSidebar(on: .pad, statistics: true) == [.home, .stats, .noteTypes, .settings])
        // The iPhone and the Duo have Browse's touch layout (N21.10); the iPad's waits for its own.
        #expect(AppSection.productSidebar(on: .phone, statistics: true) == [.home, .stats, .browse, .noteTypes, .settings])
        #expect(AppSection.productSidebar(on: .phone, statistics: false) == [.home, .browse, .noteTypes, .settings])
        // The flag off (`-MeguriStatsRollout off`) gives the rows Statistics had joined.
        #expect(AppSection.productSidebar(on: .mac, statistics: false) == [.home, .browse, .noteTypes])
        #expect(AppSection.productSidebar(on: .pad, statistics: false) == [.home, .noteTypes, .settings])
    }

    /// Browse's note page in the tab layout follows the deck page's pattern: a flag the row's
    /// tap sets, put in front of the tab's stack, cleared by a pop (N21.10, V14.1).
    @Test func browsesNotePageIsInFrontOfTheBrowseStackWhileItShows() {
        let navigation = AppNavigation()
        navigation.show(.browse)
        #expect(navigation.compactPath(.browse).isEmpty && !navigation.showsBrowseNote)
        navigation.openBrowseNote()
        #expect(navigation.compactPath(.browse) == [.browseNote])
        navigation.setPath([.noteTypes], for: .browse)
        #expect(navigation.compactPath(.browse) == [.browseNote, .noteTypes])
        // A pop off the note page clears it; the rest of the stack goes with it.
        navigation.setCompactPath([], for: .browse)
        #expect(!navigation.showsBrowseNote && navigation.compactPath(.browse).isEmpty)
        // A push written back by the stack shows it again.
        navigation.setCompactPath([.browseNote], for: .browse)
        #expect(navigation.showsBrowseNote)
        navigation.closeBrowseNote()
        #expect(navigation.compactPath(.browse).isEmpty)
    }

    /// Note Types from the list beside the note page (the opened Duo): the note is let go, so
    /// a fold shows the list and Note Types, never the note under it.
    @Test func noteTypesPushedFromTheListBesideTheNoteLeavesTheNoteOffTheStack() {
        let navigation = AppNavigation()
        navigation.show(.browse)
        navigation.openBrowseNote()
        navigation.pushFromBrowseList(.noteTypes)
        #expect(!navigation.showsBrowseNote && navigation.compactPath(.browse) == [.noteTypes])
        // From the list alone it is an ordinary push.
        navigation.setCompactPath([], for: .browse)
        navigation.pushFromBrowseList(.noteTypes)
        #expect(navigation.compactPath(.browse) == [.noteTypes])
    }

    @Test func aReplacedCollectionClosesBrowsesNotePage() {
        let navigation = AppNavigation()
        navigation.openBrowseNote()
        navigation.collectionReplaced()
        #expect(!navigation.showsBrowseNote)
    }

    @Test func aNewNavigationOpensOnHomeWithTheSidebarShown() {
        let navigation = AppNavigation()
        #expect(navigation.section == .home)
        #expect(navigation.selectedDeck == nil)
        #expect(navigation.sidebarSelection == .section(.home))
        #expect(navigation.compactTab == .decks)
        #expect(navigation.columnVisibility == .all)
        #expect(navigation.review == nil)
        #expect(navigation.sheet == nil)
        #expect(CompactTab.allCases.allSatisfy { navigation.compactPath($0).isEmpty })
    }

    // MARK: Tab reselection (R19)

    @Test func reselectingBrowsePopsItsStackThenScrollsToTop() {
        let navigation = AppNavigation()
        navigation.selectTab(.browse)
        navigation.push(.noteTypes)
        navigation.setScrollPosition(ScrollPosition(id: "row-20"), for: .section(.browse))
        #expect(navigation.compactPath(.browse) == [.noteTypes])

        navigation.selectTab(.browse)
        #expect(navigation.compactPath(.browse).isEmpty)
        #expect(navigation.path(.browse).isEmpty)
        // The first reselect only pops: the root keeps its scroll position.
        #expect(navigation.scrollPosition(for: .section(.browse)) == ScrollPosition(id: "row-20"))

        navigation.selectTab(.browse)
        #expect(navigation.scrollPosition(for: .section(.browse)).edge == .top)
        #expect(navigation.section == .browse)
    }

    @Test func reselectingDecksClosesTheDeckPage() {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        #expect(navigation.compactPath(.decks) == [.deckPage(spanishMining)])

        navigation.selectTab(.decks)
        #expect(navigation.compactPath(.decks).isEmpty)
        #expect(navigation.selectedDeck == nil)
        #expect(navigation.section == .home)
    }

    @Test func selectingAnotherTabKeepsEachTabsStack() {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        navigation.selectTab(.browse)
        navigation.push(.noteTypes)
        navigation.selectTab(.stats)
        #expect(navigation.section == .stats)
        #expect(navigation.compactPath(.decks) == [.deckPage(spanishMining)])
        #expect(navigation.compactPath(.browse) == [.noteTypes])

        navigation.selectTab(.decks)
        #expect(navigation.section == .home)
        #expect(navigation.selectedDeck == spanishMining)
    }

    @Test func poppingTheDeckPageInTheTabLayoutClearsTheSelectedDeck() {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        navigation.setCompactPath([], for: .decks)
        #expect(navigation.selectedDeck == nil)
        #expect(navigation.sidebarSelection == .section(.home))

        navigation.setCompactPath([.deckPage(japanese)], for: .decks)
        #expect(navigation.selectedDeck == japanese)
        #expect(navigation.sidebarSelection == .deck(japanese))
    }

    // MARK: Note Types in the tab layout (R18)

    @Test func noteTypesShowsInsideTheSettingsTabAndRoundTrips() {
        let navigation = AppNavigation()
        navigation.select(.section(.noteTypes))
        #expect(navigation.compactTab == .settings)
        #expect(navigation.compactPath(.settings) == [.noteTypes])

        // Back from Note Types in the Settings tab lands on Settings.
        navigation.setCompactPath([], for: .settings)
        #expect(navigation.section == .settings)
        #expect(navigation.sidebarSelection == .section(.settings))

        // Pushing Note Types from Settings makes it the current section.
        navigation.setCompactPath([.noteTypes], for: .settings)
        #expect(navigation.section == .noteTypes)
        #expect(navigation.sidebarSelection == .section(.noteTypes))
    }

    @Test func theSettingsTabReturnsToNoteTypesWhenItWasLeftThere() {
        let navigation = AppNavigation()
        navigation.select(.section(.noteTypes))
        navigation.selectTab(.decks)
        navigation.selectTab(.settings)
        #expect(navigation.section == .noteTypes)
        #expect(navigation.compactPath(.settings) == [.noteTypes])
    }

    // MARK: Layout switches (R5)

    /// Neither layout writes the state when it reads it: switching from one
    /// to the other and back changes nothing.
    @Test func bothLayoutsReadTheSameStateWithoutChangingIt() {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        navigation.select(.section(.browse))
        navigation.push(.noteTypes)
        navigation.setScrollPosition(ScrollPosition(id: "row-20"), for: .section(.browse))
        let before = Snapshot(navigation)

        // Tab layout.
        #expect(navigation.compactTab == .browse)
        #expect(navigation.compactPath(.browse) == [.noteTypes])
        #expect(navigation.compactPath(.decks) == [.deckPage(spanishMining)])
        // Sidebar layout.
        #expect(navigation.sidebarSelection == .section(.browse))
        #expect(navigation.detailPath == [.noteTypes])
        #expect(Snapshot(navigation) == before)
        #expect(navigation.selectedDeck == spanishMining)
        #expect(navigation.scrollPosition(for: .section(.browse)) == ScrollPosition(id: "row-20"))
    }

    @Test func aDeckPageOpenInTheSidebarIsPushedInTheTabLayout() {
        let navigation = AppNavigation()
        navigation.select(.deck(spanishMining))
        #expect(navigation.section == .home)
        #expect(navigation.detailPath.isEmpty)
        #expect(navigation.compactPath(.decks) == [.deckPage(spanishMining)])
    }

    /// A tab-layout relaunch selects the deck without showing its page
    /// (R13): both layouts show Home, and opening a deck from there works
    /// as from any Home.
    @Test func aSelectedDeckWhosePageIsHiddenShowsHomeInBothLayouts() {
        let navigation = AppNavigation(restoring: UIState(section: .home, selectedDeck: spanishMining, sidebarVisible: true))
        navigation.adoptLaunchLayout(.compact)
        let before = Snapshot(navigation)
        #expect(navigation.selectedDeck == spanishMining)
        #expect(navigation.homeDeckPage == nil)
        #expect(navigation.compactPath(.decks).isEmpty)
        #expect(navigation.sidebarSelection == .section(.home))
        #expect(navigation.detailPath.isEmpty)
        // Reselecting Decks or selecting the Home row already shown changes nothing.
        navigation.selectTab(.decks)
        navigation.select(.section(.home))
        #expect(navigation.selectedDeck == spanishMining)
        #expect(navigation.path(.home).isEmpty)
        #expect(Snapshot(navigation).selectedDeck == before.selectedDeck)

        // Tapping a deck on Home pushes its page; going back closes it.
        navigation.setCompactPath([.deckPage(japanese)], for: .decks)
        #expect(navigation.homeDeckPage == japanese)
        #expect(navigation.sidebarSelection == .deck(japanese))
        navigation.setCompactPath([], for: .decks)
        #expect(navigation.homeDeckPage == nil)
        #expect(navigation.selectedDeck == nil)

        // The sidebar's deck row opens the page that was hidden.
        let restored = AppNavigation(restoring: UIState(section: .home, selectedDeck: spanishMining, sidebarVisible: true))
        restored.adoptLaunchLayout(.compact)
        restored.select(.deck(spanishMining))
        #expect(restored.homeDeckPage == spanishMining)
        #expect(restored.compactPath(.decks) == [.deckPage(spanishMining)])
    }

    @Test func featureStateIsHeldByTheNavigationNotByAView() {
        let navigation = AppNavigation()
        let first = navigation.featureState { FeatureModel() }
        first.revealed = true
        let second = navigation.featureState { FeatureModel() }
        #expect(first === second)
        #expect(second.revealed)
    }

    @Test func changingTheSelectedDeckStartsAFreshStackOnIt() {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        navigation.push(.noteTypes)
        #expect(navigation.detailPath == [.noteTypes])
        navigation.openDeckPage(japanese)
        #expect(navigation.detailPath.isEmpty)
        #expect(navigation.compactPath(.decks) == [.deckPage(japanese)])
    }

    // MARK: Review (R21–R23)

    @Test func aReviewHidesTheSidebarAndItsEndRestoresIt() {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        let session = FeatureModel()
        navigation.startReview(ReviewPresentation(deck: spanishMining, session: session))
        #expect(navigation.columnVisibility == .detailOnly)
        #expect(navigation.review?.session === session)

        // The user may reveal the sidebar during the review (R21).
        navigation.columnVisibility = .all
        navigation.columnVisibility = .detailOnly
        navigation.endReview()
        #expect(navigation.review == nil)
        #expect(navigation.columnVisibility == .all)
    }

    /// N22.1: the Note Types Cards tab hides the sidebar under about 1,100
    /// points and puts it back as it was; the person's own choice wins.
    @Test func aNarrowWorkspaceHidesTheSidebarAndPutsItBack() {
        let navigation = AppNavigation()
        navigation.setNarrowWorkspace(true)
        #expect(navigation.columnVisibility == .detailOnly)
        navigation.setNarrowWorkspace(true)
        navigation.setNarrowWorkspace(false)
        #expect(navigation.columnVisibility == .all)
        // Already hidden by the person: nothing to put back.
        navigation.columnVisibility = .detailOnly
        navigation.setNarrowWorkspace(true)
        navigation.setNarrowWorkspace(false)
        #expect(navigation.columnVisibility == .detailOnly)
        // Opened again by the person while narrow: it stays open.
        navigation.columnVisibility = .all
        navigation.setNarrowWorkspace(true)
        navigation.columnVisibility = .all
        navigation.setNarrowWorkspace(false)
        #expect(navigation.columnVisibility == .all)
        // Opened, then closed again by the person while narrow: it stays closed.
        navigation.setNarrowWorkspace(true)
        navigation.columnVisibility = .all
        navigation.columnVisibility = .detailOnly
        navigation.setNarrowWorkspace(false)
        #expect(navigation.columnVisibility == .detailOnly)
    }

    @Test func aReviewEndRestoresAHiddenSidebarHidden() {
        let navigation = AppNavigation()
        navigation.columnVisibility = .detailOnly
        navigation.startReview(ReviewPresentation(deck: spanishMining, session: FeatureModel()))
        navigation.columnVisibility = .all
        navigation.endReview()
        #expect(navigation.columnVisibility == .detailOnly)
    }

    @Test func selectingAnotherSidebarRowDuringAReviewEndsItAndNavigates() {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        navigation.startReview(ReviewPresentation(deck: spanishMining, session: FeatureModel()))

        // The row that is already selected changes nothing.
        navigation.select(.deck(spanishMining))
        #expect(navigation.review != nil)

        navigation.select(.section(.stats))
        #expect(navigation.review == nil)
        #expect(navigation.section == .stats)
        #expect(navigation.columnVisibility == .all)

        navigation.startReview(ReviewPresentation(deck: japanese, session: FeatureModel()))
        navigation.select(.deck(spanishMining))
        #expect(navigation.review == nil)
        #expect(navigation.sidebarSelection == .deck(spanishMining))
    }

    @Test func theReviewSessionSurvivesAsLongAsThePresentation() {
        let navigation = AppNavigation()
        let session = FeatureModel()
        navigation.startReview(ReviewPresentation(deck: spanishMining, session: session))
        session.revealed = true
        // Whatever a layout does with its views, the session is the
        // navigation's: the same object, in the same state.
        #expect(navigation.review?.session === session)
        #expect((navigation.review?.session as? FeatureModel)?.revealed == true)
    }

    // MARK: Sheets (R25)

    @Test func serverWorkflowKeepsItsHostAcrossCollectionAdoptionUntilExplicitlyClosed() {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        navigation.push(.noteTypes)
        navigation.present(.manualTransfer)
        navigation.sheetHost = .settings

        navigation.collectionReplaced()

        #expect(navigation.sheet == .manualTransfer)
        #expect(navigation.sheetHost == .settings)
        #expect(navigation.selectedDeck == nil)
        #expect(navigation.detailPath.isEmpty)
        navigation.dismissSheet()
        #expect(navigation.sheet == nil)
    }

    @Test func addOpensOverTheDeckPageAndClosingItReturnsToIt() {
        let navigation = AppNavigation()
        navigation.openDeckPage(spanishMining)
        navigation.setScrollPosition(ScrollPosition(id: "row-20"), for: .deckPage)
        let before = Snapshot(navigation)

        navigation.present(.add(deck: spanishMining))
        #expect(navigation.sheet == .add(deck: spanishMining))
        navigation.dismissSheet()
        #expect(navigation.sheet == nil)
        #expect(Snapshot(navigation) == before)
        #expect(navigation.sidebarSelection == .deck(spanishMining))
        #expect(navigation.scrollPosition(for: .deckPage) == ScrollPosition(id: "row-20"))
    }

    /// The navigation state that layout switches and sheets must leave alone.
    private struct Snapshot: Equatable {
        let section: AppSection
        let selectedDeck: DeckID?
        let paths: [AppSection: [Destination]]
        let scroll: [ScrollAnchorKey: ScrollPosition]
        let columns: NavigationSplitViewVisibility

        init(_ navigation: AppNavigation) {
            section = navigation.section
            selectedDeck = navigation.selectedDeck
            paths = Dictionary(uniqueKeysWithValues: AppSection.allCases.map { ($0, navigation.path($0)) })
            scroll = Dictionary(uniqueKeysWithValues: ([.deckPage] + AppSection.allCases.map { .section($0) }).map {
                ($0, navigation.scrollPosition(for: $0))
            })
            columns = navigation.columnVisibility
        }
    }
}

/// What `withObservationTracking`'s change handlers saw: they are Sendable closures.
private nonisolated final class ObservationFired: @unchecked Sendable {
    var detail = false
    var rows = false
}
