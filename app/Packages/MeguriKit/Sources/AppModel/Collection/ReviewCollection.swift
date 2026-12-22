import CardRendering
import CoreBridge
import Foundation
import Instrumentation
import Observation
import OSLog

/// One production collection, held above shell layouts.
@Observable
@MainActor
public final class ReviewCollection: ChangeFanoutSink, BackupHost {
    public enum State: Equatable { case unopened, loading, noFile, ready, unavailable, creationRecovery, failed(String) }
    public private(set) var state: State = .unopened
    public private(set) var lifecycle: CollectionLifecycle = .noCollection
    #if DEBUG
    public private(set) var openFailureDiagnosticValue: String?
    #endif
    public private(set) var generation: UInt64 = 0 {
        // A Deck Options draft can save only in the generation it read (O17):
        // wherever the generation is replaced, its page ends rather than
        // staying open with a Save that can never be admitted.
        didSet { if generation != oldValue { deckOptionsOwner?.invalidate() } }
    }
    public private(set) var decks: [CountedDeckNode] = [] {
        // A write changes the tree's counts or names: Edit › Undo's step may have changed.
        didSet {
            if decks != oldValue {
                rebuildDeckIndex()
                deckTreeVersion &+= 1
                undoOwner?.scheduleRefresh()
            }
        }
    }
    @ObservationIgnored private var deckIndex: [Int64: CountedDeckNode] = [:]
    @ObservationIgnored private var deckNameIndex: [Int64: String] = [:]

    private func rebuildDeckIndex() {
        var nodes: [Int64: CountedDeckNode] = [:]
        var names: [Int64: String] = [:]
        func visit(_ tree: [CountedDeckNode], parent: String?) {
            for node in tree {
                let path = node.name.contains("::") ? node.name : parent.map { $0 + "::" + node.name } ?? node.name
                // Preserve the tree walk's first match, including descendants of duplicate IDs.
                if nodes[node.id] == nil {
                    nodes[node.id] = node
                    names[node.id] = path
                }
                visit(node.children, parent: path)
            }
        }
        visit(decks, parent: nil)
        deckIndex = nodes
        deckNameIndex = names
    }
    /// The generation `decks` was read for, once a read applied; nil while the tree of the open
    /// collection has not been read (a launch, a replacement). The Statistics page reads it so a
    /// deck it shows is never taken for deleted before the tree arrives (U296).
    public private(set) var deckTreeGeneration: UInt64?
    /// Changes when tree values change, including disclosure writes. Consumers can
    /// observe its identity without comparing every node on each navigation event.
    public private(set) var deckTreeVersion: UInt64 = 0
    /// Persisted deck names and exact card placement can change without changing
    /// the counted tree (for example, a suspended card moved into Default).
    /// Count/day refreshes alone do not invalidate the retained search snapshot.
    public private(set) var deckSearchRevision: UInt64 = 0
    /// Page content may belong to a deck intentionally absent from the tree.
    public struct DeckPageDetail: Sendable, Hashable {
        public let id: Int64
        public let name: String
        public let counts: ReviewCounts
    }
    private var selectedDeckDetail: (page: DeckPageDetail, generation: UInt64, intent: UInt64)?
    private var currentSelectedDeckDetail: DeckPageDetail? {
        guard let selectedDeckDetail, selectedDeckDetail.generation == generation,
              selectedDeckDetail.intent == navigation.intentRevision,
              navigation.section == .home, navigation.homeDeckPage?.rawValue == selectedDeckDetail.page.id,
              canSaveDeckState, case .ready(let current) = lifecycle, current == generation else { return nil }
        return selectedDeckDetail.page
    }
    public struct DeckPageRefreshRequest: Sendable, Hashable {
        public let deckID: Int64
        fileprivate let generation: UInt64
        fileprivate let intent: UInt64
        fileprivate let counts: UInt64
        fileprivate let tree: UInt64
        fileprivate let selection: UInt64
        fileprivate let pageVisit: UInt64

        /// Refreshes keep the display and action expectations within this page visit.
        func sharesPage(with other: Self) -> Bool {
            deckID == other.deckID && generation == other.generation && pageVisit == other.pageVisit
        }
    }
    private var selectedDeckEmptiness: (request: DeckPageRefreshRequest, empty: Bool)?
    /// The open generation's deck pages whose last read set `empty` (`sched/counts#C9`). Kept
    /// across later reads of the same page, so its action does not change while one runs.
    private var readEmptyDecks: (generation: UInt64, ids: Set<Int64>)?
    /// Explicit synthetic owners have no Core host; their page read stays in the model.
    @ObservationIgnored var loadFixtureDeckEmptiness: (@MainActor (Int64) async throws -> Bool)?
    /// Only the visible Home page queries storage; rows keep the normal count refresh.
    public var deckPageRefreshRequest: DeckPageRefreshRequest? {
        guard navigation.pendingDeckPage == nil, navigation.section == .home, canSaveDeckState, foreground,
              lifecycle == .ready(generation: generation) else { return nil }
        guard let deck = navigation.visibleHomeDeckPage else { return nil }
        return DeckPageRefreshRequest(deckID: deck.rawValue, generation: generation, intent: navigation.intentRevision,
            counts: countsRevision, tree: deckTreeRevision, selection: selectionRevision,
            pageVisit: navigation.homeDeckPageVisit)
    }
    public var emptyDeckPageID: Int64? {
        guard let proof = selectedDeckEmptiness, proof.empty,
              proof.request == deckPageRefreshRequest else { return nil }
        return proof.request.deckID
    }
    /// H5.4, N14.3: the deck has no card at all (no `did` or `odid` in its subtree), as its
    /// page last read it; a kept page uses the kept read's. False until a read says so: a
    /// regular deck with nothing waiting is then finished.
    public func homeDeckEmpty(_ id: Int64) -> Bool {
        if homePhase == .kept { return keptHome?.snapshot.emptyDecks?.contains(id) == true }
        guard let readEmptyDecks, readEmptyDecks.generation == generation else { return false }
        return readEmptyDecks.ids.contains(id)
    }
    private func recordDeckPageEmptiness(_ id: Int64, empty: Bool, generation read: UInt64) {
        guard read == generation else { return }
        var ids = readEmptyDecks?.generation == read ? readEmptyDecks?.ids ?? [] : Set(keptHome?.snapshot.emptyDecks ?? [])
        if empty { ids.insert(id) } else { ids.remove(id) }
        readEmptyDecks = (generation: read, ids: ids)
        saveHomeSnapshot()
    }
    public private(set) var review: ReviewCoordinator? {
        didSet {
            widgetActivity?.reviewOpenChanged(review != nil)
            if review == nil { drainStaleCounts() }
            // A review that ends, however it ends, ends Study's walk with it (N24.3).
            if review == nil, let walk { closeWalk(walk) }
            // Another session, or none, no longer waits to appear (N16.8).
            if let pending = pendingReview, pending.model !== review { pending.deadline.cancel(); pendingReview = nil }
            // The session's pages went with it: warm the next ones (R1813).
            if review == nil, oldValue != nil { studyWarmup.warm() }
        }
    }
    /// Warm card pages and the first card of the visible Study's deck (R1813, N16.8).
    let studyWarmup = StudyWarmup(makeSurface: { ReviewPages(resolver: $0) })
    /// A session Study started whose review waits for its first card (N16.8).
    private struct PendingReview {
        let model: ReviewCoordinator
        let walk: StudyWalk?
        /// The navigation Study was clicked in: another one by the time the
        /// review would show ends the session instead (R22).
        let intent: UInt64
        let deadline: Task<Void, Never>
    }
    private var pendingReview: PendingReview?
    /// How long Study's screen stays before a start that is not ready shows
    /// the review with its progress indicator (N16.8). Zero shows it at once.
    @ObservationIgnored var reviewRevealDelay: Duration = .milliseconds(500)
    /// Waits out what is left of `reviewRevealDelay` (tests hold it).
    @ObservationIgnored var reviewRevealWait: @MainActor (Duration) async -> Void = { try? await Task.sleep(for: $0) }
    /// Study was clicked and its review has not appeared yet: the Study
    /// button keeps its look meanwhile, and a second click does nothing (N16.8).
    public var studyStarting: Bool { (starting || pendingReview != nil) && navigation.review == nil }
    /// The card pages the window keeps beneath its content (R1813): a starting
    /// session's until its review appears, else the warm pages.
    public var backgroundCardPair: CardPagePair? {
        guard navigation.review == nil else { return nil }
        if let pending = pendingReview, pending.model === review { return pending.model.pair }
        guard review == nil else { return nil }
        return studyWarmup.surface?.pair
    }
    /// A screen whose primary action is Study for `deckID` appeared (or its
    /// deck changed): that deck's first card is prepared beneath it.
    public func showStudyAction(deckID: Int64?, owner: UUID) {
        studyWarmup.setTarget(deckID, owner: .init(id: owner))
    }
    /// The screen of `owner` disappeared.
    public func hideStudyAction(owner: UUID) {
        studyWarmup.clearTarget(.init(id: owner))
    }
    public private(set) var previousRecord: ReviewRecord?
    /// Today's Study while it walks the decks (N24.3); its current session is `review`.
    public private(set) var walk: StudyWalk?
    /// The last walk in this launch, for Today's Previous Session (N24.2). A walk is not
    /// stored as one record: after a relaunch Today shows the last deck's session.
    public private(set) var previousWalk: StudyWalk.Summary?
    @ObservationIgnored private var walkTask: Task<Void, Never>?
    @ObservationIgnored private var deckPageOpening: Task<Bool, Never>?
    /// Deck page opens so far, and the decks of the last few, for `DeckListStudyRequest`.
    @ObservationIgnored private var deckPageOpens: UInt64 = 0
    @ObservationIgnored private var recentDeckPageOpens: [Int64] = []
    /// `stats/studied-today` T12: the Today page's numbers, read with the counts. A read
    /// that fails keeps the last value.
    public private(set) var studiedToday: StudiedToday?
    /// N24.2: while nothing waits, when the next learning card of a top-level normal deck
    /// becomes ready (`sched/counts` C7's earliest `next_learning_ready_at`).
    public private(set) var nextLearningReadyAt: Date?
    @ObservationIgnored var studiedTodayService: any StudiedTodayService = CoreStudiedTodayService()
    @ObservationIgnored private var todayTask: Task<Void, Never>?
    /// The learning deadline belongs to the same tree snapshot as its counts.
    @ObservationIgnored private var countsNextLearningReadyAt: Int64?
    /// Moves with each applied tree read; an older Today read cannot replace it.
    @ObservationIgnored private var countsSnapshot: UInt64 = 0
    @ObservationIgnored private var todayRevision: UInt64 = 0
    /// Turns FSRS on by itself for an open collection (`sched/fsrs-policy` A1).
    public let studyPreparation = StudyPreparation()
    public var policy: FsrsPolicyStatus? { studyPreparation.status }
    public var enabling: Bool { studyPreparation.running }
    /// A study entry point was refused because the collection could not be
    /// prepared (`sched/app-coordination` F5.3). Try Again runs the step again.
    public struct StudyRefusal: Equatable, Sendable {
        public let deckID: Int64
        /// Refused at a turn of Today's Study: Try Again starts Study again (N24.3).
        public let studyAll: Bool
        public init(deckID: Int64, studyAll: Bool = false) { self.deckID = deckID; self.studyAll = studyAll }
    }
    public private(set) var studyRefusal: StudyRefusal?
    /// The parts of the last Study's way to its first card (R1813), for the test hooks' probe.
    public private(set) var lastStudyStart: StudyStartTrace.Timings?
    public private(set) var progress: CoreProgress?
    public private(set) var error: String?
    public private(set) var deferredSuspend: UInt64?
    public private(set) var foreground = true
    public private(set) var resuming = false
    /// Counts `setForeground` calls, so a lifecycle task ends only its own `resuming`.
    @ObservationIgnored private var resumeRequest: UInt64 = 0
    /// After a thrown resume too: admissions then meet the core's own
    /// refusals, rather than a flag that never clears.
    private func endResuming(_ request: UInt64) {
        if request == resumeRequest, foreground { resuming = false }
    }
    /// This foreground return's collection resume and lifecycle read succeeded
    /// (the review resumed too); sync and the opening backup may still run.
    private var localResumeDone = false
    /// Tests may substitute the journal query; production uses CoreBridge.
    @ObservationIgnored
    public var loadMediaIndex: @MainActor () async throws -> MediaNameSnapshot
    @ObservationIgnored
    var makeReviewSurface: @MainActor (MediaPathResolver) -> any ReviewCardSurface = { ReviewPages(resolver: $0) }
    @ObservationIgnored
    var reviewSessionClient: any ReviewSessionClient = CoreReviewSessionClient()
    private var mediaRevision: UInt64 = 0
    private var mediaReadiness: UInt64 = 0
    /// Readiness at the refused read; a later signal stays pending until admission.
    private var mediaRefreshDeferred: UInt64?
    private var mediaTask: Task<Void, Never>?
    private var appliedMediaIndex: (revision: UInt64, generation: UInt64, syncJobs: UInt64)?
    private var mediaLastReadAt: TimeInterval?
    private var mediaReadImmediately = false
    private var mediaDelayTask: Task<Void, any Error>?
    @ObservationIgnored var mediaRefreshSleep: @MainActor (Duration) async throws -> Void = {
        try await Task.sleep(for: $0)
    }
    private var mediaCloseTask: Task<Void, Never>?
    private var mediaArrivals = ReviewMediaArrivals()
    private weak var mediaArrivalReview: ReviewCoordinator?
    private var sceneActive = true
    private var sceneActivities: [UUID: (active: Bool, background: Bool)] = [:]
    /// A disappearing/background scene cannot suspend another foreground
    /// scene's shared collection. The last scene acquires the platform lease.
    @discardableResult public func updateSceneActivity(_ id: UUID, active: Bool, background: Bool) -> Bool {
        sceneActivities[id] = (active, background)
        return reconcileSceneActivity()
    }
    @discardableResult public func removeSceneActivity(_ id: UUID) -> Bool {
        sceneActivities[id] = nil
        return reconcileSceneActivity()
    }
    private func reconcileSceneActivity() -> Bool {
        setSceneActive(sceneActivities.values.contains { $0.active })
        if sceneActivities.values.contains(where: { !$0.background }) {
            setForeground(true)
            return false
        }
        return foreground
    }
    private var applicationActive = true
    private var windowVisible = true
    private var reviewWindowActive = true
    private var reviewVisible = true
    private var visibleReviewHosts = 0
    private var reviewPresentationAllowsInput: Bool = true
    public var reviewIsActive: Bool {
        let hostAllowsInput = sceneActive && applicationActive && windowVisible && reviewWindowActive
        let sessionAllowsInput = review == nil || reviewVisible
        return foreground && hostAllowsInput && sessionAllowsInput && reviewPresentationAllowsInput
            && !syncPresentation.statusOwnsInput
    }
    var canCompleteSyncStatusHandoff: Bool {
        foreground && sceneActive && !closed && !closing && !opening && !resuming
    }
    // Notify future U151 integrations after the local flush finishes.
    public var didFlushLocally: (() -> Void)? = nil
    public let configuration: LaunchConfiguration
    public let navigation: AppNavigation
    /// Shared by the main scene, Settings, imports and every shell layout.
    public private(set) var sync: SyncCoordinator
    private var backgroundLease: UInt64 = 0
    private static let defaultBackgroundSuspendTimeoutMilliseconds: UInt32 = 1_500
    /// Only the final suspend is replaceable; flush and foreground resume always use Core.
    @ObservationIgnored var finalBackgroundSuspend: @MainActor (UInt32) async throws(BridgeError) -> SuspendOutcome = {
        try await CoreCollectionService().suspend(timeoutMilliseconds: $0)
    }
    private var backgroundLeaseExpired = false
    private let collection: CoreCollectionService
    private let providerDirectory: URL
    private let entryService: any CollectionEntryService
    private var addFlowOwner: AddNoteFlow?
    /// One initiating candidate owns this decision, including cancellation
    /// before its editor question exists. Durable effects keep their old join.
    @MainActor final class EditorReplacementDecision {
        let id = UUID()
        private(set) var cancelled = false
        private var admitted = false
        var revokeQuestion: (@MainActor () -> Void)?
        private var finished = false
        private var waiters: [CheckedContinuation<Void, Never>] = []
        @discardableResult func cancel() -> Bool {
            guard !admitted, !finished else { return false }
            cancelled = true; revokeQuestion?()
            return true
        }
        func admitEffect() throws {
            guard !cancelled, !finished, !Task.isCancelled else { throw CancellationError() }
            admitted = true; revokeQuestion = nil
        }
        func finish() {
            finished = true; revokeQuestion = nil
            let pending = waiters; waiters.removeAll()
            for waiter in pending { waiter.resume() }
        }
        func waitForFinish() async {
            if finished { return }
            await withCheckedContinuation { waiters.append($0) }
        }
    }
    private struct EditorReplacement {
        let id: UUID
        let generation: UInt64
        let editor: AddNoteFlow?
        let decision: EditorReplacementDecision
        var handle: UUID?
    }
    private var editorReplacement: EditorReplacement?
    struct EditorReplacementAdmission {
        let id: UUID
        let accepted: Bool
    }

    /// Reserve this collection before the editor guard yields. The consumer's
    /// predicate binds its task, operation and accepted candidate, not just a generation.
    func prepareEditorReplacement(operation: String, decision: EditorReplacementDecision,
                                  current: @MainActor () -> Bool) async -> EditorReplacementAdmission? {
        // review/edit-current E2: a replacement asks as Cancel does before it starts.
        if let edit = editFlowOwner, edit.isPresented {
            guard await edit.requestCancel(), !decision.cancelled, current(), !Task.isCancelled else { return nil }
        }
        guard editorReplacement == nil, addFlowOwner?.isPresented != true || foreground, !closed, !closing, !opening,
              addFlowOwner?.opening != true, !decision.cancelled, current(), !Task.isCancelled else { return nil }
        let id = decision.id, editor = addFlowOwner, expected = generation
        editorReplacement = EditorReplacement(id: id, generation: expected, editor: editor, decision: decision,
            handle: editor == nil ? nil : id)
        if let editor {
            guard let handle = await editor.prepareForReplacement(operation: operation, decision: decision) else {
                return EditorReplacementAdmission(id: id, accepted: false)
            }
            guard editorReplacement?.id == id else { editor.finishReplacement(handle); return nil }
            editorReplacement?.handle = handle
        }
        guard !opening, editorReplacementIsCurrent(id), current() else {
            return EditorReplacementAdmission(id: id, accepted: false)
        }
        return EditorReplacementAdmission(id: id, accepted: true)
    }
    func editorReplacementIsCurrent(_ id: UUID) -> Bool {
        editorReplacement?.generation == generation && editorReplacementIsHeld(id)
    }
    private func editorReplacementIsHeld(_ id: UUID) -> Bool {
        guard let held = editorReplacement, held.id == id,
              held.editor === addFlowOwner, !held.decision.cancelled, !closed, !closing, !Task.isCancelled else { return false }
        return held.editor == nil || (held.handle != nil && held.editor?.isPresented == false && held.editor?.opening == false)
    }
    func finishEditorReplacement(_ id: UUID) {
        guard let held = editorReplacement, held.id == id else { return }
        if let handle = held.handle { held.editor?.finishReplacement(handle) }
        editorReplacement = nil
        held.decision.finish()
    }
    private func cancelPendingEditorReplacement() -> EditorReplacementDecision? {
        guard let decision = editorReplacement?.decision, decision.cancel() else { return nil }
        return decision
    }
    public var addNoteFlow: AddNoteFlow {
        if let addFlowOwner { return addFlowOwner }
        let flow = AddNoteFlow(owner: self); addFlowOwner = flow
        return flow
    }
    private var editFlowOwner: EditNoteFlow?
    /// Edit Note during a review (N20.8). Its entries all use this flow's
    /// `canOpen` and `open` (N4).
    public var editNoteFlow: EditNoteFlow {
        if let editFlowOwner { return editFlowOwner }
        let flow = EditNoteFlow(owner: self); editFlowOwner = flow
        return flow
    }
    // Accepted Add work may finish while background/close waits for it. New
    // actions require foreground admission separately from runtime ownership.
    func ownsAddGeneration(_ expected: UInt64) -> Bool {
        !closed && generation == expected && state == .ready && lifecycle == .ready(generation: expected)
    }
    var canBeginAddAction: Bool {
        let allowsSheet: Bool
        switch navigation.sheet {
        case nil, .add: allowsSheet = true
        default: allowsSheet = false
        }
        return editorReplacement == nil && ownsAddGeneration(generation) && foreground && !resuming && !closing && !opening && !starting &&
            !deckNamesReserved && !meguriSignInPreparing && !sync.providerHandoffInProgress &&
            !sync.meguriCollectionWorkHeld && entryOwner?.busy != true && entryOwner?.preview == nil &&
            entryOwner?.pickerPresented != true && manualOwner?.busy != true && manualOwner?.preview == nil &&
            exportOwner?.busy != true && allowsSheet
    }
    func refreshAfterAdding(generation expected: UInt64) async {
        guard ownsAddGeneration(expected) else { return }
        countsRevision &+= 1
        await loadCounts()
        guard ownsAddGeneration(expected), let request = deckPageRefreshRequest else { return }
        await refreshDeckPage(request)
    }
    private let maintenanceService: any MaintenanceService
    public let mediaMaintenance: MediaMaintenanceModel
    private var mediaMaintenanceContext: MediaMaintenanceModel.Context {
        .init(generation: generation > 0 && !closed ? generation : nil,
              foreground: foreground && sceneActive && applicationActive,
              idle: !closed && !closing && !opening && !resuming && !backupRecoveryRequired
                && state == .ready && lifecycle == .ready(generation: generation)
                && review == nil && !starting && !studyStarting && navigation.review == nil
                && addFlowOwner?.isPresented != true && addFlowOwner?.opening != true
                && editFlowOwner?.isPresented != true && editorReplacement == nil
                && sync.mediaMaintenanceIdle && !manualOwnerBusyForMedia
                && backupOwner?.busy != true && !backupTrigger.running
                && navigation.section != .browse && navigation.section != .noteTypes
                && deckOptionsOwner?.phase != .editing && deckOptionsOwner?.phase != .saving
                && noteTypesOwner?.selectedDraft?.isEdited != true && navigation.sheet == nil)
    }
    private var manualOwnerBusyForMedia: Bool { manualOwner?.busy == true }
    let backupTrigger: BackupTrigger
    private var backupOwner: BackupCoordinator?
    public var backups: BackupCoordinator {
        if let backupOwner { return backupOwner }
        let value = BackupCoordinator(host: self, service: maintenanceService)
        backupOwner = value
        return value
    }
    /// Persists after the restore sheet closes; only a drained close/reopen
    /// may recover an owner whose activation could not be established.
    public private(set) var backupRecoveryRequired = false
    private var backupRestoreState: (state: State, lifecycle: CollectionLifecycle, generation: UInt64)?
    private var backupEditorDecision: EditorReplacementDecision?
    private var backupEditorReservation: UUID?
    private var backupPreparationTask: Task<Void, any Error>?
    private var backupPreparationRevision: UInt64 = 0
    private var backupRestoreDrainPending = false
    @ObservationIgnored var readBackupLifecycle: @MainActor () async throws -> CollectionLifecycle = {
        try await CoreCollectionService().lifecycle()
    }
    var backupGeneration: UInt64 { generation }
    var backupsWritable: Bool { !backupRecoveryRequired && !closed && !closing && !opening && lifecycle == .ready(generation: generation) }
    var backupCancellationSafe: Bool {
        if case .exclusiveBusy(_, _, let cancellable) = lifecycle { return cancellable }
        return true
    }
    var backupsAvailable: Bool { !backupRecoveryRequired && !closed && !closing && (!opening || backupRestoreDrainPending) && !starting && !sync.providerHandoffInProgress }
    private var entryOwner: CollectionEntryCoordinator?
    public var entry: CollectionEntryCoordinator {
        if let entryOwner { return entryOwner }
        let value = CollectionEntryCoordinator(owner: self, service: entryService, recordDiagnostic: configuration.recordDiagnostic)
        entryOwner = value
        return value
    }
    private var exportOwner: CollectionExportCoordinator?
    private var deckImportOwner: DeckImportModel?
    private let deckImportService: any DeckPackageImportService
    private let deckPreviewService: any DeckPreviewService = CoreDeckPreviewService()
    /// The deck package import sheet (U162, `package/transfer-sheets` X2).
    public var deckImport: DeckImportModel {
        if let deckImportOwner { return deckImportOwner }
        let value = DeckImportModel(host: self, service: deckImportService)
        deckImportOwner = value
        return value
    }
    private var intakeOwner: ImportIntake?
    /// U162's file intake (`package/file-intake`): pickers, drops and Open in Meguri.
    public var intake: ImportIntake {
        if let intakeOwner { return intakeOwner }
        let value = ImportIntake(owner: self, service: deckImportService)
        intakeOwner = value
        return value
    }
    private var deckPreviewOwner: DeckPreviewRegistry?
    /// The open Deck Preview windows (`package/deck-preview`).
    public var deckPreviews: DeckPreviewRegistry {
        if let deckPreviewOwner { return deckPreviewOwner }
        let value = DeckPreviewRegistry(owner: self, importService: deckImportService, previewService: deckPreviewService)
        deckPreviewOwner = value
        return value
    }
    /// The window the deck import sheet shows on (K1).
    var deckImportHost: AppNavigation.SheetHost = .main
    /// Where Browse can be opened from the import result (X2.5's Show); set by the app's shell.
    public var deckImportBrowseAvailable = false
    private var deckNamesOwner: DeckActionsModel?
    public var deckActions: DeckActionsModel {
        if let deckNamesOwner { return deckNamesOwner }
        let value = DeckActionsModel(owner: self)
        deckNamesOwner = value
        return value
    }
    @ObservationIgnored public var showDeckStatistics: ((Int64) -> Void)?
    private let filteredStudyService: (any FilteredStudyService)?
    private var filteredStudyGeneration: UInt64?
    private var filteredStudyOwner: FilteredStudyModel?
    public var filteredStudy: FilteredStudyModel {
        if let filteredStudyOwner, filteredStudyGeneration == generation { return filteredStudyOwner }
        filteredStudyOwner?.invalidate()
        let value = FilteredStudyModel(owner: self, service: filteredStudyService ?? CoreFilteredStudyService())
        filteredStudyGeneration = generation
        filteredStudyOwner = value
        return value
    }
    private var deckOptionsOwner: DeckOptionsPageModel?
    /// The Deck Options page's draft (N20.9), above the layout switch.
    public var deckOptions: DeckOptionsPageModel {
        if let deckOptionsOwner { return deckOptionsOwner }
        let value = DeckOptionsPageModel(owner: self)
        deckOptionsOwner = value
        navigation.onDeckOptionsLeft = { [weak value] in value?.pageLeft() }
        return value
    }
    /// N20.9's entries: the deck's page, then its Deck Options pushed on it.
    public func openDeckOptions(deckID: Int64) {
        if deck(deckID)?.filtered == true { filteredStudy.edit(deckID); return }
        guard deckOptions.canOpen(deckID: deckID) else { return }
        Task {
            if navigation.section != .home || navigation.homeDeckPage?.rawValue != deckID {
                guard await openDeckPage(deckID: deckID).value else { return }
            }
            guard deckOptions.canOpen(deckID: deckID) else { return }
            deckOptions.open(deckID: deckID)
            navigation.setPath([.deckOptions(DeckID(deckID))], for: .home)
        }
    }
    /// Deck Options reads and saves under the deck name writers' admission.
    var deckOptionsAllowed: Bool {
        deckNamesAllowed(host: .main, route: nil) && deckNamesOwner?.busy != true
    }
    /// 4A: why `deckOptionsAllowed` is false, from the first of
    /// `deckNamesAllowed`'s conditions that fails, in the person's terms.
    var deckOptionsSaveBlocker: DeckOptionsSaveBlocker? {
        guard !deckOptionsAllowed else { return nil }
        if sync.providerHandoffInProgress || sync.meguriCollectionWorkHeld { return .sync }
        if !foreground || (resuming && !localResumeDone) || closed || closing { return .collection }
        if opening || starting || state != .ready { return .collection }
        guard case .ready(let current) = lifecycle, current == generation else { return .collection }
        if review != nil || navigation.review != nil { return .review }
        if undoOwner?.busy == true { return .undo }
        if exportOwner?.busy == true || exportOwner?.artifact != nil || exportOwner?.providerLease != nil { return .export }
        if manualOwner?.busy == true || manualOwner?.preview != nil || manualOwner?.mediaPreview != nil { return .transfer }
        return .otherChange
    }

    var browseMutationBusy: Bool { browseOwner?.tagDeletion.busy == true || browseOwner?.commands.busy == true }
    private var browseOwner: BrowseModel?
    /// Browse (U270): its query, sidebar rows and counts, above the layout
    /// switch, so leaving Browse and coming back keeps them (`browser/workspace` V1).
    /// The collection's media folder, for the field pages of Browse's
    /// inspector and Edit Note: thumbnails, sound chips and their playback.
    @ObservationIgnored public private(set) lazy var media = MediaFolder(
        directory: configuration.collectionLocation.directory.appending(path: "collection.media", directoryHint: .isDirectory))
    public var browse: BrowseModel {
        if let browseOwner { return browseOwner }
        let value = BrowseModel(backend: CoreBrowseBackend(), store: BrowseDeviceStore(defaults: configuration.deviceDefaults))
        value.ready = { [weak self] in self?.browseReadable ?? false }
        value.generation = { [weak self] in self?.generation ?? 0 }
        value.sidebarDeckTreeVersion = { [weak self] in self?.deckTreeVersion }
        value.tagDeletion.stepRecorded = { [weak self] seq, title in
            self?.collectionUndo.name(step: seq, title, ordered: true)
        }
        value.tagDeletion.refreshUndo = { [weak self] in await self?.collectionUndo.refreshNow() }
        value.takeEntrySearch = { [weak self] in
            guard let self, !self.navigation.browseSearch.isEmpty else { return nil }
            defer { self.navigation.browseSearch = "" }
            return self.navigation.browseSearch
        }
        // U275: the commands write as the deck commands do (no review, sheet or other
        // collection work), and title their undo steps after themselves (V8.3).
        value.commands.ready = { [weak self] in
            guard let self else { return false }
            return self.browseReadable && self.deckNamesAllowed(host: .main, route: nil)
        }
        value.commands.stepRecorded = { [weak self] seq, title in self?.collectionUndo.name(step: seq, title) }
        // U273: the inspector's saves are "Edit Note" steps of this collection (V8.3).
        value.inspector.stepRecorded = { [weak self] seq, title in self?.collectionUndo.name(step: seq, title) }
        value.inspector.generation = { [weak self] in self?.generation ?? 0 }
        value.inspector.preview.resolver = { [weak self] in await self?.mediaResolverForReview() }
        value.cardWindow.preview.resolver = { [weak self] in await self?.mediaResolverForReview() }
        // N21.12: the Card Preview's Show in Browse, outside review.
        value.cardWindow.showBrowse = { [weak self] in
            guard let self, self.review == nil, self.navigation.review == nil else { return }
            self.navigation.select(.section(.browse))
        }
        value.cardWindow.actionsAvailable = { [weak self] in
            guard let self else { return false }
            return self.review == nil && self.navigation.review == nil && self.navigation.sheet == nil && self.browseReadable
        }
        value.inspector.media = media
        value.commands.openNoteType = { [weak self] id in
            guard let self else { return }
            self.noteTypes.selection = id
            self.navigation.select(.section(.noteTypes))
        }
        // W17: Edit Template, from a Browse row and from the Card Preview window.
        value.commands.openTemplate = { [weak self] target in self?.openTemplateEditor(target) }
        value.cardWindow.openTemplate = { [weak self] target in self?.openTemplateEditor(target) }
        value.presentFilterPicker = { [weak self] in self?.navigation.present(.browseFilterPicker) }
        value.canDeleteNoteType = { [weak self] in self?.noteTypes.canRequestDeletion ?? false }
        value.deleteNoteType = { [weak self] id in
            guard let self else { return }
            let generation = self.generation
            Task { @MainActor in
                guard await self.browse.inspector.flushForBackground() != false,
                      self.generation == generation, self.noteTypes.canRequestDeletion else { return }
                self.navigation.select(.section(.noteTypes))
                self.noteTypes.appear()
                self.noteTypes.delete(id)
            }
        }
        browseOwner = value
        return value
    }
    /// T14: a replaced collection's next Browse open is a first open, whether
    /// or not Browse has opened in this launch.
    private func browseCollectionReplaced() {
        if let browseOwner { browseOwner.collectionReplaced() }
        else { BrowseDeviceStore(defaults: configuration.deviceDefaults).forgetCollection() }
    }
    /// Browse reads the open collection only while it is ready.
    public var browseReadable: Bool {
        guard state == .ready, !opening, !closed, !closing, case .ready(let current) = lifecycle else { return false }
        return current == generation
    }

    private var noteTypesOwner: NoteTypesModel?
    /// The Note Types section (U281): its list, drafts and Save, above the layout switch.
    public var noteTypes: NoteTypesModel {
        if let noteTypesOwner { return noteTypesOwner }
        let value = NoteTypesModel(backend: CoreNoteTypesBackend())
        value.service = { [weak self] in self?.noteTypeSaveService ?? .other }
        value.deletionService = { [weak self] in
            guard let self else { return nil }
            let sync = self.sync, generation = self.generation
            let service = await sync.noteTypeDeletionService()
            guard self.sync === sync, self.generation == generation else { return nil }
            return service
        }
        value.writable = { [weak self] in self?.noteTypeWriteAllowed ?? false }
        value.hasCollection = { [weak self] in self?.hasCollection ?? false }
        // W9: the preview binds the collection's media as review does; its toggle stays on the device.
        value.preview.resolver = { [weak self] in await self?.mediaResolverForReview() }
        value.preview.defaults = configuration.deviceDefaults
        // D6: Save and Upload runs Meguri Sync's structure save job (MP7) on the current coordinator.
        value.meguriSync = NoteTypesCurrentSync(owner: self)
        value.presentQuestion = { [weak self] in
            guard let self else { return false }
            // W17: the Save question about the note type Edit Template shows asks over the editor.
            if let editor = self.templateEditorOwner, editor.isPresented, let question = self.noteTypes.question,
               question.notetypeId == editor.notetype {
                editor.questionShown = true
                return true
            }
            guard self.navigation.sheet == nil || self.navigation.sheet == .noteTypeSave else { return false }
            self.navigation.present(.noteTypeSave)
            return true
        }
        value.dismissQuestion = { [weak self] in
            if self?.templateEditorOwner?.questionShown == true { self?.templateEditorOwner?.questionShown = false }
            if self?.navigation.sheet == .noteTypeSave { self?.navigation.dismissSheet() }
        }
        value.didDelete = { [weak self] id in
            guard let self else { return }
            // Touch returns to the actual list after deleting its open page.
            let path = self.navigation.path(.noteTypes)
            if let index = path.firstIndex(of: .noteType(id)) {
                self.navigation.setPath(Array(path.prefix(index)), for: .noteTypes)
            }
        }
        noteTypesOwner = value
        return value
    }
    private var templateEditorOwner: TemplateEditorFlow?
    /// Edit Template (W17): the template editor opened from a card, over the
    /// Note Types workspace's draft and preview.
    public var templateEditor: TemplateEditorFlow {
        if let templateEditorOwner { return templateEditorOwner }
        let value = TemplateEditorFlow(noteTypes: noteTypes)
        value.available = { [weak self] in
            guard let self else { return false }
            #if os(iOS)
            // The cover replaces no other sheet (Add, a deck form, an import).
            if let sheet = self.navigation.sheet, sheet != .templateEditor { return false }
            #endif
            // A review that started while the card was read keeps the screen (W17).
            return self.browseReadable && self.hasCollection && self.review == nil && self.navigation.review == nil
        }
        #if os(iOS)
        // iPhone and iPad: the editor covers the app (the Mac shell opens its window).
        value.present = { [weak self] in
            guard let self else { return }
            if self.navigation.sheet != .templateEditor { self.navigation.present(.templateEditor) }
        }
        #endif
        templateEditorOwner = value
        return value
    }

    /// Edit Template on a card (W17). From review the session ends first, as
    /// Back to Decks ends it (a note type is not saved while a review is
    /// open); the editor then opens on the card that was on screen.
    public func openTemplateEditor(_ target: TemplateEditorFlow.Target) {
        let expected = generation
        Task { [weak self] in
            guard let self else { return }
            if self.review != nil || self.navigation.review != nil {
                await self.finishReview()
                // Edit Note's Keep Editing, or a failed end, leaves the review open.
            }
            guard self.review == nil, self.navigation.review == nil, self.generation == expected else { return }
            #if os(iOS)
            // A review's cover leaves first: UIKit presents no cover while another is going.
            for _ in 0..<60 where self.visibleReviewHosts > 0 {
                try? await Task.sleep(for: .milliseconds(50))
            }
            guard self.visibleReviewHosts == 0 else { return }
            #endif
            guard self.review == nil, self.navigation.review == nil, self.generation == expected else { return }
            await self.templateEditor.open(target)
        }
    }

    /// Review's Edit Template: the card on screen, on the side it shows.
    public var reviewEditTemplate: ((ReviewHeadItem, CardRenderSide) -> Void)? {
        guard browseReadable else { return nil }
        return { [weak self] item, side in
            self?.openTemplateEditor(TemplateEditorFlow.Target(note: item.noteId, card: item.cardId, side: side))
        }
    }

    /// A collection exists on this device: false on first run, while Today
    /// shows the welcome (N18.3). The sections that read a collection (Browse,
    /// Note Types) are not offered until one is created, imported or synced.
    public var hasCollection: Bool { state != .noFile }
    /// Schema saves keep their setup gate. W12 deletion separately reads the
    /// current coordinator's binding, so confirmed unbound counts as Off.
    var noteTypeSaveService: NoteTypeSaveService {
        sync.providerState?.selection == .meguri ? .meguriSync : .other
    }
    /// A note type save may start: the collection is open and ready, with no
    /// review, entry, export or provider handoff holding it.
    var noteTypeWriteAllowed: Bool {
        guard foreground, !resuming, !closed, !closing, !opening, state == .ready,
              case .ready(let current) = lifecycle, current == generation,
              !sync.providerHandoffInProgress, !sync.meguriCollectionWorkHeld,
              review == nil, navigation.review == nil, undoOwner?.busy != true,
              entryOwner?.busy != true, exportOwner?.busy != true, manualOwner?.busy != true else { return false }
        return true
    }

    private var deckDeletionOwner: DeckDeletionModel?
    public var deckDeletion: DeckDeletionModel {
        if let deckDeletionOwner { return deckDeletionOwner }
        let value = DeckDeletionModel(owner: self)
        deckDeletionOwner = value
        return value
    }

    private var deckNamesReserved: Bool {
        if case .deckName = navigation.sheet { return true }
        if case .filteredStudy = navigation.sheet { return true }
        if case .customStudy = navigation.sheet { return true }
        if filteredStudyOwner?.busy == true { return true }
        if deckOptionsOwner?.phase == .saving { return true }
        return deckNamesOwner?.busy == true || undoOwner?.busy == true || deckDeletionOwner?.busy == true
    }
    private var undoOwner: CollectionUndoModel?
    /// Edit › Undo and Redo outside review (N20.4, R173).
    public var collectionUndo: CollectionUndoModel {
        if let undoOwner { return undoOwner }
        let value = CollectionUndoModel(owner: self)
        undoOwner = value
        value.scheduleRefresh()
        return value
    }
    /// After an undo or redo: the tree and the shown page read the collection again.
    /// `intent` is the navigation when the undo or redo started.
    func collectionUndoFinished(intent: UInt64) async {
        await loadCounts()
        // The page shown reads again, unless the person went elsewhere since the
        // command started, or is not on Home.
        if intent == navigation.intentRevision, navigation.section == .home, let deck = navigation.homeDeckPage?.rawValue, self.deck(deck) != nil {
            _ = await openDeckPage(deckID: deck).value
        }
    }
    /// Find…, ⇧⌘O and "/" (N20.1, N20.4): the deck workspace shows (the Home
    /// section), with no review and no sheet or panel owning the keys. The tab
    /// layout's Search belongs to its deck list (N14.2).
    public func deckSearchAvailable(layout: ShellLayout) -> Bool {
        guard case .ready = state, review == nil, navigation.review == nil, navigation.sheet == nil,
              navigation.section == .home || navigation.pendingDeckPage != nil else { return false }
        return layout == .sidebar || !decks.isEmpty
    }
    func collectionUndoFailed() { error = "Couldn’t undo or redo that change. Try again." }
    func deckNamesAllowed(host: AppNavigation.SheetHost, route: SheetRoute?, ignoringUndoReservation: Bool = false) -> Bool {
        guard host == .main, foreground, !resuming || localResumeDone, !closed, !closing, !sync.providerHandoffInProgress,
              !sync.meguriCollectionWorkHeld,
              !opening, !starting, state == .ready,
              case .ready(let current) = lifecycle, current == generation,
              review == nil, navigation.review == nil, (ignoringUndoReservation || undoOwner?.busy != true),
              entryOwner?.busy != true, entryOwner?.pickerPresented != true, entryOwner?.preview == nil,
              exportOwner?.busy != true,
              exportOwner?.artifact == nil, exportOwner?.providerLease == nil,
              manualOwner?.busy != true, manualOwner?.preview == nil, manualOwner?.mediaPreview == nil,
              deckOptionsOwner?.phase != .saving,
              (filteredStudyOwner?.busy != true || route == .filteredStudy || route.map { if case .customStudy = $0 { true } else { false } } == true),
              deckDeletionOwner?.busy != true,
              navigation.sheet == route else { return false }
        return route == nil || navigation.sheetHost == .main
    }
    /// A deck write with no sheet of its own (N20.7): no other deck write runs.
    func deckWriteAllowed(host: AppNavigation.SheetHost) -> Bool {
        deckNamesOwner?.busy != true && deckNamesAllowed(host: host, route: nil)
    }
    /// After a deck write outside the name form: Edit's titles peek again.
    func deckWriteFinished() { undoOwner?.scheduleRefresh() }
    /// The deck and its descendants in the tree.
    func deckSubtree(_ id: Int64) -> Set<Int64> {
        func ids(_ node: CountedDeckNode) -> [Int64] { [node.id] + node.children.flatMap(ids) }
        return Set(deck(id).map(ids) ?? [id])
    }

    public func fullDeckName(_ id: Int64) -> String? {
        // Even a cache hit observes tree replacements, as the former walk did.
        _ = decks
        return deckNameIndex[id] ?? currentSelectedDeckDetail.flatMap { $0.id == id ? $0.name : nil }
    }
    func refreshDeckNames(generation expected: UInt64) async throws -> Bool {
        deckTreeRevision &+= 1; countsRevision &+= 1
        let revision = deckTreeRevision
        let tree = try await loadDeckTree()
        guard expected == generation, tree.generation == expected, revision == deckTreeRevision,
              foreground, !closed, !closing, !resuming else { return false }
        decks = tree.nodes
        countsNextLearningReadyAt = tree.nextLearningReadyAt
        countsSnapshot &+= 1
        deckTreeGeneration = tree.generation
        // A Today read already on its way belongs to the older tree and is dropped.
        refreshTodayNumbers()
        return true
    }
    private let exportService: any CollectionExportService
    public var collectionExport: CollectionExportCoordinator {
        if let exportOwner { return exportOwner }
        let value = CollectionExportCoordinator(owner: self, service: exportService, defaults: configuration.deviceDefaults, recordDiagnostic: configuration.recordDiagnostic)
        exportOwner = value
        return value
    }
    private var manualOwner: ManualTransferCoordinator?
    private var releasedManualHostState: State?
    public var manualTransfers: ManualTransferCoordinator {
        if let manualOwner { return manualOwner }
        let location = CoreBridge.CollectionLocation(collectionDirectory: configuration.collectionLocation.directory,
            backupsDirectory: configuration.collectionLocation.backupsDirectory,
            appGroupSnapshot: configuration.collectionLocation.directory.appending(path: "meguri-widget-unavailable.json"),
            manualTransferDirectory: providerDirectory)
        let value = ManualTransferCoordinator(owner: self, service: CoreManualTransferService(location: location,
            clock: LaunchCollectionClock(clock: configuration.clock, zone: configuration.timeZone)))
        manualOwner = value
        return value
    }
    /// A failed first server preparation must not reserve the host against Files.
    /// Called after terminal drain only, with no remaining preview authority.
    func releaseEmptyManualHost() async {
        guard !opening else { return }
        guard let current = try? await collection.lifecycle() else { return }
        let restored: State
        switch current {
        case .noCollection: restored = .noFile
        case .failed(let reason): restored = .failed(Self.explanation(reason))
        default: return
        }
        releasedManualHostState = restored
        guard await sync.cancelAndDrain() else { return }
        do { try await collection.close() }
        catch { self.error = "Couldn’t close the collection. Try again."; return }
        lifecycle = .noCollection; state = restored
    }
    var exportAllowed: Bool {
        guard !opening, !deckNamesReserved, !sync.providerHandoffInProgress,
              !sync.meguriCollectionWorkHeld, state == .ready, case .ready = lifecycle else { return false }
        return true
    }
    @ObservationIgnored var loadDeckTree: @MainActor () async throws -> CountedDeckTree
    @ObservationIgnored var saveSelectedDeck: @MainActor (Int64) async throws -> UInt64
    @ObservationIgnored var saveStudyCollapse: @MainActor ([Int64], Bool) async throws -> UInt64
    private var selectionRevision: UInt64 = 0
    private var selectionTask: Task<Bool, Never>?
    private var deckSelectionIntent: UInt64?
    private var firstReadSelectionIntent: UInt64?
    private var collapseRevision: UInt64 = 0
    private var collapseTask: Task<Void, Never>?
    private var pendingStudyCollapse: [Int64: (revision: UInt64, collapsed: Bool)] = [:]
    private let records: ReviewRecordStore
    private var resolver: MediaPathResolver?
    private var countsTask: Task<Void, Never>?
    /// Lets review exit reuse a read already requested for this presentation.
    @ObservationIgnored private var reviewCountsRevision: UInt64 = 0
    private var countTimer: Timer?
    private var countsRevision: UInt64 = 0
    private var deckTreeRevision: UInt64 = 0
    private var lifecycleTask: Task<Void, Never>?
    private var openTask: Task<Void, Never>?
    private var providerPreparationTasks: [ObjectIdentifier: Task<Void, any Error>] = [:]
    private var providerHostPreparationTask: Task<Void, any Error>?
    private var meguriSignInPreparationTask: Task<Void, Never>?
    public private(set) var meguriSignInPreparing = false
    private var collectionActivationCompletion: Task<Void, Never>?
    private var meguriActivationAttachment: (sync: SyncCoordinator, generation: UInt64, noFile: Bool)?
    private var opening = false {
        didSet { if !opening { drainDeferredMediaRefresh() } }
    }
    private var preparedGeneration: UInt64?
    private var starting = false
    @ObservationIgnored private var studySyncFacts: StudyPreparationSyncFacts?
    private var closed = false
    private var closing = false
    var isClosingForImports: Bool { closed || closing }
    private var closeTask: Task<Bool, Never>?
    private var day: ReviewDayMonitor?
    /// The activity heatmap's cache (N14.11), kept above the layouts so a revisited page draws at once.
    public let activity = ActivityHeatmapStore()
    /// The widget's file, fed the same events as the heatmap's cache.
    // Internal injection keeps lifecycle tests on synthetic widget files.
    @ObservationIgnored var widgetActivity = WidgetActivityPublisher.forAppGroup(service: CoreActivityService()) {
        didSet { widgetActivity?.reviewOpenChanged(review != nil) }
    }
    private var recoveryDrops: [Int64] = []

    // MARK: Home before its first read (N27)

    /// Where Home's last read is kept between launches; nil keeps nothing (tests, hook launches).
    @ObservationIgnored let homeSnapshots: HomeSnapshotStore?
    /// This collection's last read, shown until this launch's own first read arrives (N27.2).
    public private(set) var keptHome: KeptHome?
    /// Whether the collection file existed when the app started: a launch that will open a
    /// collection lays out the shell for one from its first frame (N27.6).
    public let collectionFileAtLaunch: Bool
    /// The open generation's file, which a snapshot written for it names.
    @ObservationIgnored private var snapshotIdentity: (generation: UInt64, identity: CollectionFileIdentity)?
    @ObservationIgnored private var lastSnapshot: HomeSnapshot?
    /// The day end the applied counts were read for.
    @ObservationIgnored private var countsDayEndsAt: Int64?
    /// The day end Today's numbers were read for.
    @ObservationIgnored private var studiedDayEndsAt: Int64?
    /// The generation whose first deck-tree read failed, until a read succeeds.
    private(set) var deckTreeFailedGeneration: UInt64?
    /// The open applied the record's recovery drops: later ones apply as they come.
    @ObservationIgnored private var recordDropsApplied = false
    /// The generation Today's numbers (T12, the next learning card) were last read for.
    private(set) var todayNumbersGeneration: UInt64?
    /// R1818's interval: the launch until its first deck tree is shown.
    @ObservationIgnored private var deckListInteractive: IntervalToken?
    /// How long a press on kept content waits for the first read before it is dropped (N27.4).
    @ObservationIgnored var firstReadWait: Duration = .seconds(3)

    public init(configuration: LaunchConfiguration, navigation: AppNavigation, entryService: (any CollectionEntryService)? = nil, exportService: (any CollectionExportService)? = nil, sync: SyncCoordinator? = nil, providerDirectory: URL? = nil, deckImportService: (any DeckPackageImportService)? = nil, filteredStudyService: (any FilteredStudyService)? = nil, maintenanceService: (any MaintenanceService)? = nil, mediaMaintenanceService: (any MediaMaintenanceService)? = nil) {
        let maintenance = maintenanceService ?? CoreMaintenanceService()
        self.maintenanceService = maintenance
        backupTrigger = BackupTrigger(service: maintenance, clock: configuration.clock)
        mediaMaintenance = MediaMaintenanceModel(service: mediaMaintenanceService ?? CoreMediaMaintenanceService(),
            clock: configuration.clock, defaults: configuration.deviceDefaults,
            identity: { MediaMaintenanceModel.collectionIdentity(at: configuration.collectionLocation.collectionFile) })
        self.filteredStudyService = filteredStudyService
        self.deckImportService = deckImportService ?? CoreDeckPackageImportService()
        loadMediaIndex = { @MainActor in try await CoreMediaService().trackedNames() }
        loadDeckTree = { @MainActor in try await CoreDeckService().treeWithCounts() }
        saveSelectedDeck = { @MainActor id in try await CoreDeckService().selectDeck(id: id).generation }
        saveStudyCollapse = { @MainActor ids, collapsed in
            try await CoreDeckService().collapseDecks(ids: ids, scope: .study, collapsed: collapsed).generation
        }
        self.exportService = exportService ?? CoreCollectionExportService()
        self.configuration = configuration; self.navigation = navigation
        // One stat and a few kilobytes, before the first frame: the launch draws the last read (N27.2).
        let collectionFile = configuration.collectionLocation.collectionFile
        let fileAtLaunch = FileManager.default.fileExists(atPath: collectionFile.path(percentEncoded: false))
        let snapshots = configuration.homeSnapshotFile.map(HomeSnapshotStore.init(file:))
        collectionFileAtLaunch = fileAtLaunch
        homeSnapshots = snapshots
        // A snapshot for another file, or with no file at all, is deleted here.
        if let snapshot = snapshots?.load(for: collectionFile) {
            keptHome = KeptHome(snapshot: snapshot, now: configuration.clock.now())
        }
        if fileAtLaunch { deckListInteractive = Signposts.begin(IntervalNames.launchToDeckListInteractive) }
        self.providerDirectory = providerDirectory ?? CoreBridge.CollectionLocation(
            collectionDirectory: configuration.collectionLocation.directory,
            backupsDirectory: configuration.collectionLocation.backupsDirectory,
            appGroupSnapshot: configuration.collectionLocation.directory.appending(path: "meguri-widget-unavailable.json")).manualTransferDirectory
        self.sync = sync ?? SyncCoordinator(directory: configuration.collectionLocation.directory, clock: configuration.clock,
            recordDiagnostic: configuration.recordDiagnostic)
        self.entryService = entryService ?? CoreCollectionEntryService(clock: LaunchCollectionClock(clock: configuration.clock, zone: configuration.timeZone),
            inspectionSeed: { [input = configuration.nativeReviewInput] in
                if let input { return try await input.inspectionSeed() }
                return UInt64.random(in: 0...UInt64.max)
            })
        collection = CoreCollectionService(clock: LaunchCollectionClock(clock: configuration.clock, zone: configuration.timeZone))
        records = ReviewRecordStore(file: configuration.collectionLocation.directory.appending(path: "meguri-review-session.json"))
        backupTrigger.willRun = { [weak self] in await self?.mediaMaintenance.cancelAndDrain() }
        backupTrigger.didRun = { [weak self] in
            guard let self, self.foreground, !self.opening, !self.closing, self.backupOwner != nil else { return }
            await self.backupOwner?.refresh()
        }
        configureSyncOwnership()
        configureStudyPreparation()
        configureStudyWarmup()
        // The next Study or preview reads the index again.
        mediaMaintenance.filesMayHaveChanged = { [weak self] in self?.mediaRevision &+= 1 }
        mediaMaintenance.start { [weak self] in
            self?.mediaMaintenanceContext ?? .init(generation: nil, foreground: false, idle: false)
        }
        navigation.deckSelectionAction = { [weak self] deck in
            self?.openDeckPage(deckID: deck.rawValue)
        }
    }

    private func configureSyncOwnership() {
        sync.configureProviderDirectory(providerDirectory)
        sync.drainMediaMaintenance = { [weak self] in await self?.mediaMaintenance.cancelAndDrain() }
        // D7: a completed upload clears the undo history, which the Edit menu reads again.
        sync.meguriStructureJobEnded = { [weak self] in self?.undoOwner?.scheduleRefresh() }
        let originalSync = sync
        sync.prepareEditorReplacement = { [weak self, weak originalSync] operation, decision, current in
            guard let self, let originalSync, self.sync === originalSync else { return nil }
            return await self.prepareEditorReplacement(operation: operation, decision: decision) {
                self.sync === originalSync && current()
            }
        }
        sync.finishEditorReplacement = { [weak self] id in self?.finishEditorReplacement(id) }
        sync.editorReplacementIsCurrent = { [weak self, weak originalSync] id in
            guard let self, let originalSync, self.sync === originalSync else { return false }
            return self.editorReplacementIsCurrent(id)
        }
        sync.beginMeguriActivation = { [weak self, weak originalSync] reservation in
            guard let self, let originalSync, self.sync === originalSync else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
            try self.beginManualActivation(replacement: reservation)
            self.meguriActivationAttachment = (self.sync, self.generation,
                self.state == .noFile && self.lifecycle == .noCollection)
        }
        sync.finishMeguriActivation = { [weak self] candidateActive in
            guard let self else { return nil }
            let original = self.meguriActivationAttachment
            defer { self.meguriActivationAttachment = nil }
            await self.sync.waitForReplacement()
            await self.mediaCloseTask?.value
            // Lifecycle is actual evidence even when cancellation or a thrown
            // terminal read could not report whether activation happened.
            let resulting: CollectionLifecycle
            do { resulting = try await self.collection.lifecycle() }
            catch { _ = await self.finishEntryActivation(candidateActive: candidateActive); return nil }
            let changed: Bool
            if case .ready(let next) = resulting { changed = next != self.preparedGeneration }
            else { changed = false }
            let adopted = await self.finishEntryActivation(candidateActive: candidateActive || changed)
            guard !self.closing, !self.closed else { return nil }
            if adopted { return self.sync }
            // A failed first download can retain the original valid Host with
            // no collection. This is local refresh authority, not activation or
            // permission to reprepare. A new/failed/retired attachment refuses.
            guard !candidateActive, !changed, let original, original.noFile,
                  self.sync === original.sync, self.generation == original.generation,
                  self.state == .noFile, self.lifecycle == .noCollection else { return nil }
            do {
                guard try await original.sync.validateRetainedMeguriAttachment(generation: original.generation),
                      self.sync === original.sync, self.generation == original.generation,
                      !self.closing, !self.closed, self.state == .noFile,
                      self.lifecycle == .noCollection else { return nil }
                return original.sync
            } catch { return nil }
        }
        sync.providerChangeAllowed = { [weak self] in
            guard let self else { return false }
            return self.backupOwner?.busy != true && !closed && !closing && !opening && !starting && !enabling && !resuming && !meguriSignInPreparing
                && review == nil && navigation.review == nil && !deckNamesReserved
                && entryOwner?.busy != true && entryOwner?.preview == nil && entryOwner?.pickerPresented != true
                && exportOwner?.busy != true && exportOwner?.artifact == nil && exportOwner?.providerLease == nil
                && manualOwner?.busy != true && manualOwner?.preview == nil && manualOwner?.mediaPreview == nil
        }
        sync.drainManualProviderOwner = { [weak self] in await self?.manualOwner?.cancelAndDrain() }
        sync.attachProviderSuccessor = { [weak self] original in
            guard let self, self.sync === original, !self.closing, !self.closed else {
                throw BridgeError.unavailable(reason: "collectionUnavailable")
            }
            let expected = self.generation
            let current = try await original.makeProviderSuccessor(generation: expected)
            guard self.sync === original, self.generation == expected, !self.closing, !self.closed else {
                throw BridgeError.unavailable(reason: "collectionUnavailable")
            }
            self.sync = current
            self.configureSyncOwnership()
            try await self.attachCurrentProvider(current)
        }
        sync.retryProviderAttachment = { [weak self] current in
            guard let self, self.sync === current, !self.closing, !self.closed else {
                throw BridgeError.unavailable(reason: "collectionUnavailable")
            }
            let expected = self.generation
            // A failed refresh may still own a fresh native backend. Join that
            // successor before retrying its factory; the original stays closed.
            guard await current.drainProviderAttachment() else {
                throw BridgeError.unavailable(reason: "Provider attachment drain failed")
            }
            guard self.sync === current, expected == self.generation, !self.closing, !self.closed else {
                throw BridgeError.unavailable(reason: "collectionUnavailable")
            }
            try await self.attachCurrentProvider(current)
        }
    }

    private func attachCurrentProvider(_ current: SyncCoordinator) async throws {
        let expected = generation
        do {
            guard sync === current, !closing, !closed else {
                throw BridgeError.unavailable(reason: "collectionUnavailable")
            }
            await current.preparePlatform()
            guard sync === current, generation == expected, !closing, !closed else {
                throw BridgeError.unavailable(reason: "collectionUnavailable")
            }
            // Use the retained Host's ordinary setup path. Attachment failures
            // belong to this current coordinator and its explicit Retry action.
            try await prepareLocalProviderHost()
            guard sync === current, generation == expected, !closing, !closed else {
                throw BridgeError.unavailable(reason: "collectionUnavailable")
            }
            try current.requireProviderAttachment()
        } catch {
            if sync === current, generation == expected, !closing, !closed {
                current.providerAttachmentFailed(error)
            }
            throw error
        }
    }

    #if os(macOS)
    @ObservationIgnored private var miningOwner: SentenceMining?
    @ObservationIgnored private var miningBackgroundGeneration: UInt64?
    public var sentenceMining: SentenceMining {
        if let miningOwner { return miningOwner }
        let value = SentenceMining(defaults: configuration.deviceDefaults,
            collectionKey: configuration.collectionLocation.directory.path,
            ports: (configuration.migakuPort ?? 44432, configuration.ankiConnectPort ?? 8765))
        value.collectionActivityChanged = { [weak self] in self?.miningActivityChanged() }
        miningOwner = value
        return value
    }

    private func miningActivityChanged() {
        // Only release a suspension we deferred. Enabling never resumes or
        // opens a collection, including one manually suspended or replaced.
        guard !foreground, miningOwner?.enabled == false, miningBackgroundGeneration != nil else { return }
        let previous = lifecycleTask
        lifecycleTask = Task {
            await previous?.value
            // Disable fences new requests synchronously. Join listener teardown
            // and admitted writes before releasing the background collection.
            await miningOwner?.settle()
            guard !foreground, !closed, !closing, state == .ready,
                  miningOwner?.enabled == false,
                  miningBackgroundGeneration == generation else { return }
            miningBackgroundGeneration = nil
            do { try await suspendCollectionForBackground() }
            catch { self.error = String(describing: error) }
        }
    }
    #endif

    public func start() async {
        guard state == .unopened || state == .noFile || isFailed, !opening else { return }
        backupPreparationRevision &+= 1
        #if DEBUG
        openFailureDiagnosticValue = nil
        #endif
        opening = true
        let task = Task { await openCollection() }
        openTask = task
        await task.value
        // The collection is presented and usable by now (F5.1). Only this
        // caller waits, so that a launch ends with the step that follows it.
        await studyPreparation.waitForJob()
    }
    /// Start Empty can run now: what the welcome shows, while the app and its
    /// window are active. Creation starts only then.
    public var canStartEmpty: Bool {
        startEmptyAvailable && foreground && sceneActive && applicationActive
    }
    /// What the welcome's Start Empty row shows (N18.3). It leaves out the app's
    /// and the window's activity: they change with focus alone, which leaves the
    /// other rows as they are and must not dim this one. On the Mac the click
    /// that activates the window comes before the action, which `canStartEmpty`
    /// still guards.
    public var startEmptyAvailable: Bool {
        state == .noFile && lifecycle == .noCollection
            && !closed && !closing && !resuming && entryAllowed
            && navigation.sheet == nil && navigation.review == nil
            && entryOwner?.preview == nil && entryOwner?.pickerPresented != true
            && entryOwner?.requiresRecovery != true
            && exportOwner?.artifact == nil && exportOwner?.providerLease == nil
            && manualOwner?.preview == nil && manualOwner?.mediaPreview == nil
            && !startEmptyWaitsForSync
    }
    /// Start Empty waits for sync work (a service change not finished, Meguri
    /// Sync working). Nothing else on the welcome shows that, so its row says so.
    public var startEmptyWaitsForSync: Bool { sync.meguriBusy || sync.deviceSettingsSettling }
    /// The welcome row's press (N18.3). A click in an inactive Mac window activates
    /// it and reaches the row at once, while the app's and the scene's activity
    /// arrive by notification just after: wait briefly for them instead of dropping
    /// the press, so this row acts on that click as Set Up Sync and Import do.
    public func startEmptyFromPress(activationWait: Duration = .milliseconds(500)) async {
        // Elapsed time, not the sum of the sleeps asked for: a wake can come late.
        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: activationWait)
        while !canStartEmpty, startEmptyAvailable, clock.now < deadline {
            try? await Task.sleep(for: .milliseconds(25))
        }
        await startEmpty()
    }
    /// Reserve synchronously before yielding, just like entry confirmation.
    /// Close/background already join openTask, including host completion.
    public func startEmpty() async {
        guard canStartEmpty else { return }
        do { try beginEntryActivation() }
        catch { return }
        state = .loading; error = nil
        let task = Task { await createEmptyCollection() }
        openTask = task
        await task.value
    }
    private func createEmptyCollection() async {
        do {
            try await drainEntryActivation()
            let location = try await prepareEntry()
            try Task.checkCancellation()
            guard foreground, sceneActive, applicationActive, !closing, !closed else {
                throw BridgeError.unavailable(reason: "collection creation is no longer foreground")
            }
            let seed = try await configuration.nativeReviewInput?.reopenSeed() ?? UInt64.random(in: 0...UInt64.max)
            let job = try await collection.startCreateEmpty(location, randomSeed: seed)
            let updates = Task { for await update in job.progress { progress = update } }
            let outcome = await job.outcome()
            await updates.value
            progress = nil
            switch outcome {
            case .succeeded:
                _ = await finishEntryActivation(candidateActive: true)
                if state != .ready {
                    state = .creationRecovery
                    error = "Meguri couldn’t finish starting an empty collection."
                }
                return
            case .cancelled: throw BridgeError.cancelled
            case .failed(let error): throw error
            }
        } catch {
            progress = nil
            await reconcileEmptyCreationFailure(error)
        }
    }
    // Also exercised with real retained lifecycles by the focused regression.
    func reconcileEmptyCreationFailure(_ failure: any Error) async {
        // Tracking can fail after Rust retained/opened the Host. Complete
        // only the actual ready lifecycle; never invent a generation.
        let actual = try? await collection.lifecycle()
        let ready: Bool = { if case .ready? = actual { true } else { false } }()
        _ = await finishEntryActivation(candidateActive: ready)
        // Keep reconciled NoCollection/Ready usable. A failed or unknown
        // lifecycle may retain a published file and Host: ordinary startOpen
        // cannot reserve that Host, and creation must never be repeated there.
        if state != .noFile && state != .ready { state = .creationRecovery }
        error = Self.emptyCreationExplanation(failure)
    }
    static func emptyCreationExplanation(_ error: any Error) -> String {
        if let bridge = error as? BridgeError {
            switch bridge {
            case .cancelled: return "Starting an empty collection was cancelled."
            case .busy, .unavailable, .sessionActive:
                return "Meguri couldn’t start an empty collection while the collection is busy or unavailable."
            case .insufficientSpace:
                return "There isn’t enough free space to start an empty collection."
            case .open:
                return "Meguri couldn’t open the collection while starting empty."
            default: break
            }
        }
        return "Meguri couldn’t finish starting an empty collection."
    }
    private func openCollection() async {
        opening = true; state = .loading; error = nil; closed = false; releasedManualHostState = nil
        recordDropsApplied = false
        defer {
            opening = false
            #if os(macOS)
            sentenceMining.firstOpenAttemptEnded()
            #endif
        }
        configuration.recordDiagnostic(.init(component: .startup, operation: .open, stage: .requested, outcome: .observed))
        #if DEBUG
        var openPhase = OpenFailureDiagnostic.Phase.platformPreparation
        #endif
        do {
            await sync.preparePlatform()
            startupStep?("platformPrepared")
            try await configuration.nativeReviewInput?.prepare()
            #if DEBUG
            openPhase = .eventSubscription
            #endif
            try await subscribe()
            #if DEBUG
            openPhase = .pathPreparation
            #endif
            let location = try await Self.prepareOpenLocation(configuration.collectionLocation, providerDirectory: providerDirectory)
            guard await Self.exists(configuration.collectionLocation.collectionFile) else {
                dropKeptHome(replaced: true)
                state = .noFile
                configuration.recordDiagnostic(.init(component: .startup, operation: .open, stage: .admission, outcome: .refused, failure: .unavailable))
                return
            }
            #if DEBUG
            openPhase = .seedPreparation
            #endif
            let seed = try await configuration.nativeReviewInput?.reopenSeed() ?? UInt64.random(in: 0...UInt64.max)
            #if DEBUG
            openPhase = .coreStartOpen
            do {
                let job = try await collection.startOpen(location, randomSeed: seed)
                openPhase = .coreResult
                try await job.value()
            }
            openPhase = .postOpenHostSetup
            #else
            try await collection.startOpen(location, randomSeed: seed).value()
            #endif
            startupStep?("coreOpened")
            try await completeStartupHost()
            #if DEBUG
            openFailureDiagnosticValue = nil
            #endif
        } catch {
            configuration.recordDiagnostic(.init(component: .startup, operation: .open, stage: .activation, outcome: .failed, failure: .other))
            let message = Self.openExplanation(error)
            state = .failed(message); self.error = message
            #if DEBUG
            // Query the global lifecycle, including when no ready Host survived.
            // Event delivery may already have been replaced by the generic catch.
            let snapshot = try? await collection.lifecycle()
            openFailureDiagnosticValue = OpenFailureDiagnostic.value(phase: openPhase, error: error, lifecycle: snapshot)
            #endif
        }
    }
    // Also used by focused tests with the real retained lifecycle, including
    // the nonthrowing unavailable exit of host completion.
    func completeStartupHost() async throws {
        try await completeOpenedHost(loadRecord: true)
        let ready = state == .ready && lifecycle == .ready(generation: generation)
        configuration.recordDiagnostic(.init(component: .startup, operation: .open, stage: .activation,
            outcome: ready ? .succeeded : .unknown, failure: ready ? nil : .unavailable))
    }
    private func subscribe() async throws {
        try await ChangeFanout.shared.subscribe(self)
    }
    /// Called only after the FFI job retains the host, for open AND first import.
    private func completeOpenedHost(loadRecord: Bool) async throws {
        #if os(macOS)
        defer { sentenceMining.firstOpenAttemptEnded() }
        #endif
        lifecycle = try await collection.lifecycle()
        guard case .ready(let value) = lifecycle else { state = .unavailable; return }
        let changed = generation != value
        if changed {
            invalidateDeckActions(keepingFirstReadSelection: firstReadSelectionIntent != nil)
            exportOwner?.generationChanged()
        }
        generation = value; state = .ready; error = nil; closed = false; releasedManualHostState = nil
        // The file this generation opened, which Home's snapshot names (N27.2).
        snapshotIdentity = CollectionFileIdentity.of(configuration.collectionLocation.collectionFile).map { (value, $0) }
        // The file opened is not the one the kept read names (replaced while opening): drop it.
        if let keptHome, keptHome.snapshot.collection != snapshotIdentity?.identity { self.keptHome = nil }
        // The retained host's history, also after a replacement that kept the generation.
        undoOwner?.scheduleRefresh()
        try sync.releaseEntryActivation()
        sync.setMeguriLocalCollection(true)
        let startupForeground: (@MainActor () -> Bool)?
        if loadRecord {
            startupForeground = { [weak self] in
                guard let self else { return false }
                return self.foreground && !self.closed && !self.closing && self.state == .ready
            }
        } else {
            startupForeground = nil
        }
        // The open-time exchange may end before the steps below do (F5.1).
        studyPreparation.hostOpened()
        startupStep?("ready")
        // N27.5: Home's first deck tree comes first. The session record is one small file and
        // the day check settles the day the counts are for (a rollover unburies); the sync
        // attachment, the media index and study preparation follow the tree, never before it.
        // A failed save still ends the completion, as before, once the sync attachment has run.
        var recordFailure: (any Error)?
        if loadRecord {
            do { previousRecord = try await records.load() }
            catch { self.error = "Couldn’t read the previous session record. \(error)" }
            if var previousRecord, !recoveryDrops.isEmpty {
                for card in recoveryDrops { previousRecord.reject(cardID: card) }
                self.previousRecord = previousRecord
                // Taken before the save: a drop that arrives during it applies on its own.
                recoveryDrops.removeAll(); recordDropsApplied = true
                do { try await records.save(previousRecord, version: 1) } catch { recordFailure = error }
            }
        }
        if !recordDropsApplied { recoveryDrops.removeAll() }
        if loadRecord { recordDropsApplied = true }
        startupStep?("recordLoaded")
        day?.close()
        day = ReviewDayMonitor(clock: configuration.clock, zone: { [configuration] in configuration.timeZone ?? .autoupdatingCurrent },
            didCheck: { [weak self] in self?.refreshCounts(); self?.review?.requestRefresh() })
        if foreground { await day?.checkNow() }
        startupStep?("dayChecked")
        // Changes committed during the open (an open-time exchange, a rollover) cannot
        // refresh the counts while it runs: read once more at its end if any came.
        let countsAtRead = countsRevision
        await loadCounts()
        startupStep?("treeRead")
        await sync.completeOpenedHost(generation: value, startupForeground: startupForeground)
        startupStep?("syncAttached")
        if let recordFailure { throw recordFailure }
        await refreshMedia(freshOpportunity: true)
        startupStep?("mediaRead")
        // Presented whatever the status: the read never waits for the job (F5.1).
        await studyPreparation.collectionOpened()
        startupStep?("studyPrepared")
        if countsRevision != countsAtRead || deckTreeGeneration != generation { await loadCounts() }
        preparedGeneration = generation
        backupTrigger.own(generation)
        if foreground, !closing, !backupRecoveryRequired { await backupTrigger.run(.opened) }
        studyWarmup.warm()
    }
    /// Each step of a host's completion as it ends (`launchTimingFirstDeckTreeIsReadBeforeTheRestOfTheHostCompletes` (AppModelTests)).
    @ObservationIgnored var startupStep: (@MainActor (String) -> Void)?
    func prepareEntry() async throws -> CoreBridge.CollectionLocation {
        await sync.preparePlatform()
        try await configuration.nativeReviewInput?.prepare()
        try await subscribe()
        return try await Self.prepareOpenLocation(configuration.collectionLocation, providerDirectory: providerDirectory)
    }
    func prepareBackups() async throws {
        // A refused pre-write drain retains the already prepared predecessor.
        if backupRestoreDrainPending { return }
        if let backupPreparationTask { try await backupPreparationTask.value; return }
        let task = Task {
            defer { backupPreparationTask = nil }
            try await prepareBackupHost()
        }
        backupPreparationTask = task
        try await task.value
    }
    private func prepareBackupHost() async throws {
        if let openTask { await openTask.value }
        guard !closing, !closed, !opening else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
        let prior = state, expected = backupPreparationRevision, originalGeneration = generation
        func requireCurrent() throws {
            guard !closing, !closed, !opening, expected == backupPreparationRevision, generation == originalGeneration else {
                throw CancellationError()
            }
        }
        let location = try await prepareEntry()
        try requireCurrent()
        let recovery = CoreManualTransferService(location: location,
            clock: LaunchCollectionClock(clock: configuration.clock, zone: configuration.timeZone))
        try await recovery.prepareLocalRecoveryHost()
        try requireCurrent()
        let seed = try await configuration.nativeReviewInput?.reopenSeed() ?? UInt64.random(in: 0...UInt64.max)
        try requireCurrent()
        let retained = try await collection.prepareProviderHost(location, randomSeed: seed)
        try requireCurrent()
        let actual = try await readBackupLifecycle()
        try requireCurrent()
        // Preparing the local recovery host neither opens the damaged file nor
        // takes away its recovery presentation. No account/network is required.
        let presentation: State
        switch actual {
        case .ready(let next):
            guard next == retained else { throw CancellationError() }
            presentation = .ready
        case .failed(let reason):
            if case .failed = prior { presentation = prior }
            else { presentation = .failed(Self.explanation(reason)) }
        case .noCollection: presentation = .noFile
        default: throw BridgeError.busy(runningOperation: "collection preparation")
        }
        // No suspension between validating the owner and publishing its state.
        // Core's setup job drains and releases its open reservation itself; a
        // stale preparation must never close a successor's retained host.
        generation = retained; lifecycle = actual; state = presentation
    }
    func beginBackupRestore() async throws {
        if backupRestoreDrainPending {
            guard !closing, !closed else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
            // Only a successful retry may release the old sync capability.
            try await drainEntryActivation()
            backupRestoreDrainPending = false
            _ = await finishBackupRestore(candidateActive: false, generation: nil)
        }
        // Retry may have been cancelled while draining, before an editor
        // decision existed. Reconcile the drained predecessor before stopping.
        try Task.checkCancellation()
        guard !closing, !closed, !opening else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
        guard review == nil, !starting else { throw BridgeError.sessionActive }
        let decision = EditorReplacementDecision()
        backupEditorDecision = decision
        let admission = await prepareEditorReplacement(operation: "Restore from Backup", decision: decision) {
            !decision.cancelled && !Task.isCancelled
        }
        guard let admission else { backupEditorDecision = nil; throw CancellationError() }
        backupEditorReservation = admission.id
        guard admission.accepted else {
            finishEditorReplacement(admission.id); backupEditorReservation = nil; backupEditorDecision = nil
            throw CancellationError()
        }
        let previous = (state: state, lifecycle: lifecycle, generation: generation)
        var drained = false
        do {
            try beginManualActivation(replacement: admission.id)
            backupRestoreState = previous
            sync.beginEntryActivation()
            backupTrigger.pauseTimer()
            try await drainEntryActivation()
            drained = true
            try decision.admitEffect()
        } catch {
            if backupRestoreState != nil, !drained {
                // No collection write ran. Keep input and sync held, but retain
                // the healthy predecessor's presentation and permit drain retry.
                backupRestoreDrainPending = true
                finishEditorReplacement(admission.id); backupEditorReservation = nil; backupEditorDecision = nil
            } else if backupRestoreState != nil { _ = await finishBackupRestore(candidateActive: false, generation: nil) }
            else { finishEditorReplacement(admission.id); backupEditorReservation = nil; backupEditorDecision = nil }
            throw error
        }
    }
    func cancelBackupRestoreAdmission() { _ = backupEditorDecision?.cancel() }
    func finishBackupRestore(candidateActive reportedActive: Bool?, generation expected: UInt64?) async -> BackupRestoreCompletion {
        // Cancellation still owns admission and the active restore job. Its
        // terminal facts and provider reattachment must finish on an independent
        // task, including rollback from a cancelled admission after sync drained.
        await Task {
            await reconcileBackupRestore(candidateActive: reportedActive, generation: expected)
        }.value
    }
    private func reconcileBackupRestore(candidateActive reportedActive: Bool?, generation expected: UInt64?) async -> BackupRestoreCompletion {
        let previous = backupRestoreState
        defer {
            if let reservation = backupEditorReservation { finishEditorReplacement(reservation) }
            backupEditorReservation = nil; backupEditorDecision = nil; backupRestoreState = nil
        }
        // A terminal-read failure may lack activation facts. Reconcile the
        // retained lifecycle before releasing any collection-bound state.
        let actual = try? await collection.lifecycle()
        let candidateActive: Bool?
        if let reportedActive { candidateActive = reportedActive }
        else if case .ready(let next)? = actual, let previous { candidateActive = next != previous.generation }
        else if let actual, let previous, actual == previous.lifecycle { candidateActive = false }
        else { candidateActive = nil }
        // Typed activation evidence wins over cancellation. Completion reattaches
        // the selected provider through its existing publication-fence handling.
        if candidateActive == true, let expected, let previous,
           generation != previous.generation && generation != expected {
            // A different replacement already owns the workspace. Never apply
            // an older terminal result or its publication state to that owner.
            opening = false
            return BackupRestoreCompletion(candidateActive: true, ready: false)
        }
        guard let candidateActive else {
            opening = false
            backupRecoveryRequired = true
            backupTrigger.own(nil)
            state = .unavailable
            return BackupRestoreCompletion(candidateActive: nil, ready: false)
        }
        let finished = await finishEntryActivation(candidateActive: candidateActive)
        if !candidateActive, let previous, generation == previous.generation {
            switch previous.lifecycle {
            case .failed, .noCollection:
                state = previous.state
                // Keep the actual retained host's lifecycle; its Failed/NoCollection
                // state is a valid restore host even when ordinary entry refuses it.
            default: break
            }
        }
        if !candidateActive, state == .ready, foreground, !closing, !closed {
            // Early inspection/cancel may leave Core's armed deadline unchanged,
            // so no MaintenanceDeadline event will rearm our paused timer.
            backupTrigger.own(generation)
            await backupTrigger.run(.opened)
        }
        return BackupRestoreCompletion(candidateActive: candidateActive, ready: finished)
    }
    public func presentBackupRestore(host: AppNavigation.SheetHost = .main) {
        guard backups.canOpenRestore, navigation.sheet == nil else { return }
        navigation.present(.backupRestore); navigation.sheetHost = host
    }
    func backupRestoreSucceeded() {
        if navigation.sheet == .backupRestore { navigation.dismissSheet() }
        navigation.show(.home)
    }

    /// Selection needs local Host admission before handoff can cancel the old
    /// account owner. It must not join that owner's account-authority wait.
    public func prepareSyncServiceSelection() async throws { try await prepareLocalProviderHost() }
    /// Explicit account action only. Preparing a NoCollection Host grants no
    /// collection choice, transfer or permission to create a collection.
    public func signInMeguri(endpoint: String, username: String, password: String) {
        prepareMeguriLocalAction { original in
            guard original.meguriSignInAvailable else { throw MeguriSignInLocalFailure.busy }
            original.signInMeguri(endpoint: endpoint, username: username, password: password)
        }
    }
    /// Sign-in has one local preparation owner. The attached
    /// coordinator retains its ordinary authentication and settings-write lanes.
    private func prepareMeguriLocalAction(action: @escaping @MainActor (SyncCoordinator) throws -> Void) {
        guard meguriSignInPreparationTask == nil else { return }
        let original = sync
        guard foreground, !closing, !closed,
              original.providerState?.selection == .meguri, !original.providerNeedsAttention,
              !original.settings.paused, !original.meguriBusy else { return }
        guard !opening, !starting, !enabling, !resuming else {
            original.failMeguriSignInPreparation(.busy); return
        }
        let edit = original.meguriSignInAddressRevision
        let initialGeneration = generation, initialRevision = original.meguriSignInAttachmentRevision
        original.clearMeguriSignInPreparationError()
        meguriSignInPreparing = true
        meguriSignInPreparationTask = Task {
            defer { meguriSignInPreparing = false; meguriSignInPreparationTask = nil }
            @MainActor func current() -> Bool {
                sync === original && foreground && !closing && !closed && !opening && !starting
                    && !enabling && !resuming && !Task.isCancelled
                    && edit == original.meguriSignInAddressRevision
            }
            do {
                guard current(), generation == initialGeneration,
                      original.meguriSignInAttachmentRevision == initialRevision else { return }
                if !original.meguriSignInAttached { try await prepareProviderHost() }
                guard current() else { return }
                let expected = generation, revision = original.meguriSignInAttachmentRevision
                // Attachment may have issued its ordinary offline connection
                // load. Join that actual task before the explicit local action.
                await original.waitForMeguriAction()
                guard current(), generation == expected, original.generation == expected,
                      original.meguriSignInAttachmentRevision == revision else { return }
                guard original.meguriSignInAttached else { throw MeguriSignInLocalFailure.attachment }
                guard original.meguriLocalActionAvailable else { throw MeguriSignInLocalFailure.busy }
                try action(original)
            } catch {
                guard current() else { return }
                let failure: MeguriSignInLocalFailure
                if let local = error as? MeguriSignInLocalFailure { failure = local }
                else if case BridgeError.busy = error { failure = .busy }
                else if error is MeguriProviderCredentialFailure { failure = .credentialStore }
                else { failure = .attachment }
                original.failMeguriSignInPreparation(failure)
            }
        }
    }
    func waitForMeguriSignInPreparation() async { await meguriSignInPreparationTask?.value }
    /// Account-dependent callers share this wait, separately from local Host
    /// readiness so selection can reach the guarded handoff's cancellation.
    func prepareProviderHost() async throws {
        let original = sync, owner = ObjectIdentifier(sync)
        if let task = providerPreparationTasks[owner] { try await task.value; return }
        guard !closing, !closed else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
        let task = Task {
            defer { providerPreparationTasks[owner] = nil }
            try await prepareLocalProviderHost()
            let expected = generation, revision = original.meguriSignInAttachmentRevision
            guard sync === original, original.generation == expected else { throw CancellationError() }
            await original.waitForInputs()
            guard sync === original, generation == expected, original.generation == expected,
                  original.meguriSignInAttachmentRevision == revision else { throw CancellationError() }
            guard original.syncOwnerAttached else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
        }
        // Keep retired waits retained until their actual completion, without
        // making a successor join them or letting their cleanup erase its wait.
        providerPreparationTasks[owner] = task
        try await task.value
    }
    private func prepareLocalProviderHost() async throws {
        if let providerHostPreparationTask { try await providerHostPreparationTask.value; return }
        guard !closing, !closed else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
        let task = Task {
            defer { providerHostPreparationTask = nil }
            if let openTask { await openTask.value }
            guard !closing, !closed, !opening else { throw BridgeError.busy(runningOperation: "collection preparation") }
            let location = try await prepareEntry()
            try Task.checkCancellation()
            guard !closing, !closed else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
            // Off and Meguri Sync attach the same local provider owner.
            if sync.syncOwnerAttached { return }
            // An existing file follows the owner's ordinary open path. Neither
            // discovery nor its UI may create or replace that file.
            if await Self.exists(configuration.collectionLocation.collectionFile), state != .ready {
                await start()
                guard sync.syncOwnerAttached else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
                return
            }
            let seed = try await configuration.nativeReviewInput?.reopenSeed() ?? UInt64.random(in: 0...UInt64.max)
            let retainedGeneration = try await collection.prepareProviderHost(location, randomSeed: seed)
            guard !closing, !closed else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
            lifecycle = try await collection.lifecycle()
            if case .noCollection = lifecycle { state = .noFile; generation = retainedGeneration }
            sync.setMeguriLocalCollection(false)
            await sync.completeOpenedHost(generation: retainedGeneration)
            try sync.requireProviderAttachment()
            guard sync.syncOwnerAttached else { throw BridgeError.unavailable(reason: "collectionUnavailable") }
        }
        providerHostPreparationTask = task
        try await task.value
    }
    var entryAllowed: Bool { allowsEntryActivation() }
    var manualAllowed: Bool { allowsManualActivation() }
    private func allowsManualActivation(entry: CollectionEntryCoordinator? = nil) -> Bool {
        (backupOwner?.busy != true || backupOwner?.work == .restore) && !meguriSignInPreparing && !sync.providerHandoffInProgress && providerPreparationTasks.isEmpty && providerHostPreparationTask == nil && !deckNamesReserved &&
            (entryOwner?.busy != true || (entry != nil && entryOwner === entry)) && exportOwner?.busy != true &&
            !backupRecoveryRequired && !opening && !starting && review == nil && (state == .ready || state == .noFile || state == .unavailable || isFailed)
    }
    private func allowsEntryActivation(entry: CollectionEntryCoordinator? = nil) -> Bool {
        !sync.meguriCollectionWorkHeld && (state == .ready || manualOwner?.preview == nil) &&
            allowsManualActivation(entry: entry) && state != .unavailable
    }
    func beginManualActivation(replacement: UUID? = nil, discovery: Bool = false) throws {
        if let replacement, !editorReplacementIsCurrent(replacement) { throw BridgeError.busy(runningOperation: "Add Note") }
        guard !closed, !closing, addFlowOwner?.opening != true,
              editorReplacement?.id == replacement,
              discovery || addFlowOwner?.isPresented != true else { throw BridgeError.busy(runningOperation: "Add Note") }
        guard review == nil, !starting else { throw BridgeError.sessionActive }
        guard manualAllowed else { throw BridgeError.busy(runningOperation: "collection preparation") }
        backupPreparationRevision &+= 1
        opening = true
        // A transfer may replace the collection: its last read is not kept for it.
        dropKeptHome(replaced: false)
        day?.pause(); countTimer?.invalidate(); countsTask?.cancel()
    }
    func beginEntryActivation(replacement: UUID? = nil, entry: CollectionEntryCoordinator? = nil,
                              recovering activation: CollectionActivation? = nil) throws {
        if let activation {
            // Only failed host setup for this entry's actual committed receipt
            // can outlive the predecessor generation in its editor reservation.
            guard let entry, entryOwner === entry, entry.canContinueRecovery,
                  entry.lastActivation == activation, entry.failure?.completedActivation == activation,
                  generation == activation.generation, lifecycle == .ready(generation: activation.generation),
                  let replacement, editorReplacementIsHeld(replacement) else {
                throw BridgeError.busy(runningOperation: "collection recovery")
            }
        } else if let replacement, !editorReplacementIsCurrent(replacement) {
            throw BridgeError.busy(runningOperation: "Add Note")
        }
        guard !closed, !closing, addFlowOwner?.opening != true,
              editorReplacement?.id == replacement,
              addFlowOwner?.isPresented != true else { throw BridgeError.busy(runningOperation: "Add Note") }
        guard review == nil, !starting else { throw BridgeError.sessionActive }
        guard (replacement == nil && entry == nil && entryAllowed) ||
                (replacement != nil && entryOwner === entry && allowsEntryActivation(entry: entry)) else {
            throw BridgeError.busy(runningOperation: "collection preparation")
        }
        backupPreparationRevision &+= 1
        opening = true
        // An import or a first download replaces the collection: its last read is not kept for it.
        dropKeptHome(replaced: false)
        day?.pause(); countTimer?.invalidate(); countsTask?.cancel()
        sync.beginEntryActivation()
    }
    func drainEntryActivation() async throws {
        guard await sync.drainEntryActivation() else { throw BridgeError.busy(runningOperation: "sync drain") }
    }
    @discardableResult func finishEntryActivation(candidateActive: Bool) async -> Bool {
        defer { opening = false }
        do {
            if candidateActive {
                navigation.collectionReplaced()
                browseCollectionReplaced()
                noteTypesOwner?.invalidate(); templateEditorOwner?.invalidate()
                previousRecord = nil; recoveryDrops.removeAll(); dropWalk()
                try await records.remove()
                try await completeOpenedHost(loadRecord: false)
            } else {
                lifecycle = try await collection.lifecycle()
                let syncWasHeld = try sync.releaseEntryActivation()
                switch lifecycle {
                case .ready(let next): generation = next; state = .ready
                    if syncWasHeld { await sync.completeOpenedHost(generation: next) }
                    if foreground { await day?.checkNow() }
                    await loadCounts()
                case .noCollection: state = .noFile
                default: state = .unavailable
                }
            }
            return state == .ready && error == nil
        } catch {
            let message = Self.openExplanation(error)
            self.error = message; state = .failed(message); return false
        }
    }
    // Open/lifecycle presentation accepts typed failures only; diagnostic detail
    // can contain paths or internal messages and must never reach Home.
    static func openExplanation(_ error: any Error) -> String {
        if let bridge = error as? BridgeError {
            switch bridge {
            case .open(let failure): return explanation(failure)
            case .busy, .unavailable:
                return "The collection is busy or unavailable. Wait for the current operation to finish, then try again."
            default: break
            }
        }
        return "Meguri couldn’t open this collection. Try again, or import a collection in Settings."
    }
    static func explanation(_ reason: CollectionFailedReason) -> String {
        switch reason {
        case .open(let failure): return explanation(failure)
        case .corrupt: return explanation(CollectionOpenFailure.corrupt(detail: ""))
        case .openStep:
            return "Meguri couldn’t finish opening this collection. Try again, or quit and reopen Meguri."
        case .replace:
            return "Meguri couldn’t finish replacing this collection. Try opening it again, or import a collection in Settings."
        }
    }
    static func explanation(_ failure: CollectionOpenFailure) -> String {
        switch failure {
        case .openInAnotherProgram:
            return "This collection is open in another app. Close it there, then try again."
        case .tooOld:
            return "This collection uses an older format that Meguri can’t open. Update it in a compatible app, then import a latest-format .colpkg in Settings."
        case .tooNew:
            return "This collection uses a newer format than Meguri supports. Check for a Meguri update."
        case .v1Scheduler:
            return "This collection uses an unsupported older scheduler. Update its scheduler in a compatible app before opening it in Meguri."
        case .notACollection:
            return "This file isn’t a supported collection. Import a latest-format .colpkg in Settings."
        case .corrupt:
            return "This collection appears to be damaged or incomplete. Import a known-good .colpkg in Settings."
        case .upgradeFailed:
            return "Meguri couldn’t finish updating this collection’s format. Check free space and file access, then try again."
        case .connectionInit:
            return "Meguri couldn’t prepare this collection for use. Quit and reopen Meguri, then try again."
        case .notFound:
            return "The collection file is no longer available. Try again, or import a collection in Settings."
        case .io:
            return "Meguri couldn’t read this collection. Check free space and file access, then try again."
        }
    }
    private var isFailed: Bool { if case .failed = state { return true }; return false }

    /// A change that only saved the selected deck (`curDeck`, `decks/decks` D11): it
    /// moves no card, state token or render key (`sched/review-session` C5, C6), so
    /// Study's own selection keeps the card prepared for that deck.
    static func onlySelectsDeck(_ changes: ChangeSet) -> Bool {
        !changes.wholeCollection && !changes.collectionRow && !changes.configKeys.isEmpty
            && changes.configKeys.allSatisfy { $0.name == "curDeck" }
            && changes.cards.isEmpty && changes.notes.isEmpty && changes.notetypes.isEmpty
            && changes.decks.isEmpty && changes.deckConfigs.isEmpty && changes.tags.isEmpty
            && changes.revlogAdded.isEmpty && changes.revlogRemoved.isEmpty
            && changes.mediaAdded.isEmpty && changes.mediaRemoved.isEmpty
            && changes.skippedIncomingCards.isEmpty && changes.skippedIncomingNotes.isEmpty
            && changes.skippedIncomingDecks.isEmpty
    }
    /// A review that covers the counts. Its last screen shows them again.
    private var reviewHoldsCounts: Bool {
        guard let review, navigation.review != nil else { return false }
        return review.phase != .waiting && review.phase != .finished
    }
    /// An answer (or its undo) changes counts while the review owns the whole
    /// workspace. Structural edits have no revlog rows and still refresh at once.
    private func defersAnswerCounts(_ changes: ChangeSet, generation: UInt64) -> Bool {
        reviewHoldsCounts && generation == self.generation
            && (changes.source == .userUndoable || changes.source == .userNonUndoable)
            && !changes.wholeCollection && !changes.collectionRow
            && (!changes.revlogAdded.isEmpty || !changes.revlogRemoved.isEmpty)
            && changes.notes.isEmpty && changes.notetypes.isEmpty && changes.deckConfigs.isEmpty
            && changes.tags.isEmpty && changes.mediaAdded.isEmpty && changes.mediaRemoved.isEmpty
            && changes.decks.allSatisfy { $0.change == .updated }
            // sched/answering A1: sibling burial may write only lastUnburied.
            // No other answer-owned config key is admitted here.
            && changes.configKeys.allSatisfy { $0.name == "lastUnburied" }
    }
    /// The Statistics page's change signals (U296; `stats/graphs-common` G10): the open
    /// collection's change sets and day changes, and every replacement. Set by the page's host
    /// only while Statistics can be reached; nothing else listens.
    @ObservationIgnored public var statsStaleness: (@MainActor (StatsStaleness) -> Void)?

    func receive(_ event: CoreEvent) {
        guard !closed else { return }
        // A direct Ready snapshot can overtake queued replacement delivery.
        if case .collectionReplaced(let next) = event.kind, next < generation { return }
        if let statsStaleness, let staleness = StatsStaleness(event.kind),
           staleness == .collectionReplaced || event.generation == generation {
            statsStaleness(staleness)
        }
        // Never drop review commit failures behind a coalesced deck refresh.
        review?.receive(event)
        sync.coreEvent(event)
        routeActivity(event)
        switch event.kind {
        case .maintenanceDeadline(let at):
            if event.generation == generation { backupTrigger.event(deadline: at) }
        case .lifecycle(let value):
            // A published snapshot has authority over older queued lifecycle events.
            guard event.generation >= generation else { return }
            receiveLifecycle(value)
        case .available:
            if event.generation == generation { mediaCollectionReady() }
            #if os(macOS)
            if event.generation == generation, !closing { miningOwner?.collectionAvailable() }
            #endif
        case .nextDayAtChanged(let instant):
            if !opening { day?.event(nextDayAt: instant) }
            studyWarmup.invalidate()
        case .rolledOver, .timeZoneChanged:
            refreshCounts()
            studyWarmup.invalidate()
            // A Today-only limit the page shows may no longer be in force.
            if event.generation == generation { deckOptionsOwner?.dayChanged() }
            // Day values (Due Today, Added in Last 7 Days) count another day now.
            browseOwner?.dayChanged()
        case .changes(let changes):
            if event.generation == generation, changes.wholeCollection || !changes.cards.isEmpty || !changes.decks.isEmpty {
                deckSearchRevision &+= 1
            }
            if defersAnswerCounts(changes, generation: event.generation) {
                countsStale = true
            } else {
                refreshCounts()
            }
            // Any change, a sync's or an options save included, may move the first card;
            // new or removed media make a prepared page's resources stale (R1813).
            if !changes.mediaAdded.isEmpty || !changes.mediaRemoved.isEmpty || changes.wholeCollection {
                studyWarmup.mediaChanged()
            } else if !Self.onlySelectsDeck(changes) {
                studyWarmup.invalidate()
            }
            // Any write may be a new step (a text-only note edit changes no count); coalesced.
            if event.generation == generation { undoOwner?.scheduleRefresh() }
            if event.generation == generation { deckOptionsOwner?.changesCommitted(changes, generation: event.generation) }
            if event.generation == generation { browseOwner?.changesCommitted(changes, seq: event.seq) }
            if event.generation == generation { noteTypesOwner?.changesCommitted(changes) }
            #if os(macOS)
            if changes.wholeCollection || !changes.notetypes.isEmpty || !changes.decks.isEmpty { miningOwner?.collectionChanged() }
            #endif
            // MP7 step 6: undoing a structure save withdraws its waiting upload.
            if event.generation == generation, changes.wholeCollection || !changes.notetypes.isEmpty { sync.notetypesChanged() }
            if event.generation == generation,
               changes.wholeCollection || !changes.notetypes.isEmpty || !changes.decks.isEmpty {
                addFlowOwner?.selectionChanged(generation: event.generation)
            }
            if event.generation == generation {
                editFlowOwner?.receive(changes, seq: event.seq, generation: event.generation)
            }
            if changes.wholeCollection || !changes.mediaAdded.isEmpty || !changes.mediaRemoved.isEmpty {
                scheduleMediaRefresh(names: changes.mediaAdded, generation: event.generation)
            }
            if event.generation == generation, !opening,
               changes.source == .syncIncoming {
                Task { await studyPreparation.changesCommitted(changes) }
            }
        case .mediaArrived(let names):
            scheduleMediaRefresh(names: names, generation: event.generation, coalescingArrivals: true)
            studyWarmup.mediaChanged()
        case .collectionReplaced(let next):
            #if os(macOS)
            miningOwner?.collectionChanged(replaced: true)
            #endif
            // D7: a preview's "in your collection" marks read the collection that was replaced.
            if let deckPreviewOwner { Task { await deckPreviewOwner.closeAll() } }
            backupTrigger.own(next)
            backupOwner?.collectionChanged()
            sync.collectionReplaced(next)
            guard preparedGeneration != next else { return }
            exportOwner?.generationChanged()
            invalidateDeckActions()
            addFlowOwner?.generationEnded()
            editFlowOwner?.generationEnded()
            noteTypesOwner?.invalidate(); templateEditorOwner?.invalidate()
            generation = next; day?.pause()
            invalidateMedia()
            // The new collection's opening reads its own counts.
            countsStale = false
            review?.generationEnded(); review = nil; navigation.endReview()
            previousRecord = nil; studyRefusal = nil; dropWalk()
            studyPreparation.collectionEnded()
            decks = []; countsNextLearningReadyAt = nil; deckTreeGeneration = nil; countTimer?.invalidate(); countsTask?.cancel()
            dropKeptHome(replaced: true)
            navigation.collectionReplaced(keepingEntrySheet: opening)
            browseCollectionReplaced()
            if !opening {
                if navigation.sheet != .backupRestore, navigation.sheet != .meguriChoice { navigation.dismissSheet() }
                entryOwner?.destinationChanged()
                collectionActivationCompletion = Task { [weak self] in
                    guard let self else { return }
                    defer { self.collectionActivationCompletion = nil }
                    // The original NoCollection Host is retained already, but
                    // R6 reopen/step 9 and the old SDK drain must finish first.
                    await self.sync.waitForReplacement()
                    await self.mediaCloseTask?.value
                    guard self.generation == next, !self.closed, !self.closing, !self.opening else { return }
                    do { try await self.completeOpenedHost(loadRecord: false) }
                    catch { if self.generation == next { self.error = Self.openExplanation(error) } }
                }
            }
        case .recoveryDropped(_, let cardID, _):
            // A drop that arrives after the open applied the record's drops is applied now.
            if recordDropsApplied, var record = previousRecord {
                record.reject(cardID: cardID)
                previousRecord = record
                let records = records
                Task { try? await records.save(record, version: 1) }
            } else {
                recoveryDrops.append(cardID)
            }
        case .sessionEnded:
            if !opening { Task { await studyPreparation.sessionEnded() } }
        default: break
        }
    }

    /// The heatmap cache follows the collection's own change events (N14.11).
    private func routeActivity(_ event: CoreEvent) {
        switch event.kind {
        case .changes(let changes): activity.changesCommitted(changes); widgetActivity?.changesCommitted(changes)
        case .rolledOver, .timeZoneChanged, .nextDayAtChanged: activity.dayChanged(); widgetActivity?.dayChanged()
        case .collectionReplaced(let next): activity.generationChanged(to: next); widgetActivity?.generationChanged(to: next)
        case .sessionEnded: activity.sessionEnded(); widgetActivity?.sessionEnded()
        // A long op released the collection: a read it refused is asked again.
        case .available: activity.collectionReady(); widgetActivity?.collectionReady()
        default: break
        }
    }

    // Also used by focused owner tests; the event consumer is the production caller.
    func receiveLifecycle(_ value: CollectionLifecycle) {
        sync.receiveLifecycle(value)
        let wasReady: Bool = { if case .ready = lifecycle { true } else { false } }()
        lifecycle = value
        if backupRecoveryRequired { return }
        switch value {
        case .ready(let next): backupTrigger.own(next)
        case .opening, .upgrading, .noCollection: backupTrigger.own(nil)
        case .exclusiveBusy, .failed: backupTrigger.pauseTimer()
        }
        #if os(macOS)
        if case .ready = value, !closed, !closing, state != .creationRecovery {
            miningOwner?.collectionAvailable()
        }
        #endif
        // Late create events may update observed lifecycle, but cannot restore
        // Retry against the retained Host. Recovery ends with an explicit close.
        if state == .creationRecovery { return }
        switch value {
        case .ready(let next):
            activity.generationChanged(to: next)
            activity.collectionReady()
            widgetActivity?.generationChanged(to: next)
            widgetActivity?.collectionReady()
            let renewed = !wasReady || generation != next
            if generation != next {
                addFlowOwner?.generationEnded()
                editFlowOwner?.generationEnded()
                noteTypesOwner?.invalidate(); templateEditorOwner?.invalidate()
                invalidateDeckActions(keepingFirstReadSelection: firstReadSelectionIntent != nil); invalidateMedia(); exportOwner?.generationChanged()
            }
            generation = next
            // A new collection has its own history, even with the same deck tree,
            // and a collection ready again reads its history again.
            undoOwner?.scheduleRefresh()
            if !opening {
                state = .ready
            }
            mediaCollectionReady()
            if !opening {
                if let review { review.onVisibleMediaChanged?(review.visibleMediaNames) }
                if !reviewHoldsCounts { drainStaleCounts() }
                if !wasReady && foreground { Task { await day?.checkNow() } }
                if renewed {
                    browseOwner?.collectionReady()
                    if foreground { Task {
                        guard !closing, !backupRecoveryRequired else { return }
                        await backupTrigger.run(.opened)
                    } }
                }
            }
        case .opening, .upgrading: invalidateDeckActions(keepingFirstReadSelection: firstReadSelectionIntent != nil); state = .loading
        case .exclusiveBusy: invalidateDeckActions(); state = .unavailable; review?.requestRefresh()
        case .failed(let reason): invalidateDeckActions(); state = .failed(Self.explanation(reason))
        case .noCollection:
            invalidateDeckActions(); noteTypesOwner?.invalidate(); templateEditorOwner?.invalidate()
            activity.generationChanged(to: nil); widgetActivity?.generationChanged(to: nil); state = releasedManualHostState ?? .unopened
        }
    }

    private var canSaveDeckState: Bool { state == .ready && !opening && !closed && !closing && !resuming }
    /// The open has finished: a deck can be selected and studied (N27.4).
    var deckActionsReady: Bool { canSaveDeckState }
    /// Home shows decks (kept, or read during the rest of the open) that cannot act yet: a
    /// press waits for the read and the open's end (N27.4).
    public var awaitingOpen: Bool { homePhase.unknown || (homePhase == .decks && opening) }

    private func invalidateDeckActions(keepingFirstReadSelection: Bool = false) {
        if let intent = deckSelectionIntent,
           !keepingFirstReadSelection || firstReadSelectionIntent != intent {
            navigation.cancelDeckSelection(intent: intent)
            deckSelectionIntent = nil
            firstReadSelectionIntent = nil
        }
        undoOwner?.generationEnded()
        deckNamesOwner?.invalidate()
        deckOptionsOwner?.invalidate()
        filteredStudyOwner?.invalidate()
        deckDeletionOwner?.invalidate()
        selectedDeckDetail = nil
        selectionRevision &+= 1; collapseRevision &+= 1; countsRevision &+= 1; deckTreeRevision &+= 1
        pendingStudyCollapse.removeAll()
    }

    /// Admission is synchronous so a later row/section click wins even before a task runs.
    @discardableResult public func openDeckPage(deckID: Int64) -> Task<Bool, Never> {
        if awaitingOpen {
            // A row of the kept list, or of the read one before the open ends (N27.4): the press waits for the read and opens the deck
            // only if the read tree has it; a later press or selection supersedes it.
            let intent = navigation.beginDeckSelection(deck: DeckID(deckID))
            deckSelectionIntent = intent
            firstReadSelectionIntent = intent
            let task = Task { () -> Bool in
                defer { navigation.finishDeckSelection(intent: intent) }
                guard await awaitFirstRead(intent: intent), deck(deckID) != nil else { return false }
                return await openDeckPage(deckID: deckID).value
            }
            deckPageOpening = task
            return task
        }
        let detail = currentSelectedDeckDetail
        return openDeckPage(deckID: deckID, detail: detail?.id == deckID ? detail : nil)
    }

    func openDeckPage(_ detail: DeckPageDetail) -> Task<Bool, Never> {
        openDeckPage(deckID: detail.id, detail: detail)
    }

    private func openDeckPage(deckID: Int64, detail: DeckPageDetail?,
                              admission: @escaping @MainActor () -> Bool = { true },
                              didOpen: @escaping @MainActor () -> Void = {}) -> Task<Bool, Never> {
        let intent = navigation.beginDeckSelection(deck: navigation.homeDeckPage == DeckID(deckID) && navigation.section == .home ? nil : DeckID(deckID))
        deckSelectionIntent = intent
        firstReadSelectionIntent = nil
        let selection = selectDeck(deckID: deckID, intent: intent, admission: admission)
        let expected = generation, revision = selectionRevision
        let task = Task {
            defer { navigation.finishDeckSelection(intent: intent) }
            guard await selection.value, expected == generation, revision == selectionRevision,
                  canSaveDeckState, admission(), navigation.intentRevision == intent else { return false }
            navigation.finishDeckSelection(intent: intent)
            if navigation.sidebarSelection != .deck(DeckID(deckID)) {
                navigation.openDeckPage(DeckID(deckID))
            }
            selectedDeckDetail = deck(deckID) == nil
                ? detail.map { (page: $0, generation: expected, intent: navigation.intentRevision) } : nil
            didOpen()
            return true
        }
        deckPageOpening = task
        deckPageOpens &+= 1
        recentDeckPageOpens.append(deckID)
        if recentDeckPageOpens.count > 16 { recentDeckPageOpens.removeFirst() }
        return task
    }

    /// Waits until no deck page is opening. A page that opens after a review started ends
    /// it, so a double-click's second click and Return or S just after a selection wait
    /// for the open their first click or the selection asked for (H12).
    public func deckPageOpened() async {
        while let task = deckPageOpening {
            _ = await task.value
            if deckPageOpening == task { deckPageOpening = nil; return }
        }
    }

    /// Serial writes preserve core selection order; superseded queued requests need no write.
    private func selectDeck(deckID: Int64, intent: UInt64, admission: @escaping @MainActor () -> Bool = { true }) -> Task<Bool, Never> {
        selectionRevision &+= 1
        let revision = selectionRevision, expected = generation, previous = selectionTask
        let task = Task {
            _ = await previous?.value
            guard revision == selectionRevision, expected == generation, canSaveDeckState,
                  navigation.intentRevision == intent, admission() else { return false }
            do {
                try configuration.nativeReviewInput?.selecting(deck: deckID, name: fullDeckName(deckID))
                let savedGeneration = try await saveSelectedDeck(deckID)
                guard revision == selectionRevision, expected == generation,
                      savedGeneration == expected, canSaveDeckState,
                      navigation.intentRevision == intent, admission() else { return false }
                if error == "Couldn’t select this deck. Try again." { error = nil }
                return true
            } catch {
                if revision == selectionRevision, expected == generation, canSaveDeckState,
                   navigation.intentRevision == intent, admission() {
                    self.error = "Couldn’t select this deck. Try again."
                }
                return false
            }
        }
        selectionTask = task
        return task
    }

    /// Disclosure state for a row from the tree its caller is displaying: Home's
    /// kept/current tree, or Browse's current tree. No tree lookup is needed.
    /// Recreate the row with the new node when that tree changes; only the
    /// optimistic override is live independently of the row's saved flag.
    public func studyExpanded(_ node: CountedDeckNode) -> Bool {
        if let pending = pendingStudyCollapse[node.id] { return !pending.collapsed }
        return !node.studyCollapsed
    }

    /// ID-only callers resolve Home's chosen tree. Rendering known rows uses
    /// `studyExpanded(_:)` so evaluating each disclosure does not search it again.
    public func studyExpanded(deckID: Int64) -> Bool {
        if let pending = pendingStudyCollapse[deckID] { return !pending.collapsed }
        // The kept tree keeps its saved disclosures, so the read one lands on the same rows (N27.2).
        return homeDeck(deckID).map { !$0.studyCollapsed } ?? false
    }

    public func isStudyExpansionPending(deckID: Int64) -> Bool {
        pendingStudyCollapse[deckID] != nil
    }

    /// Each native disclosure binds to the same owner in Home and the sidebar.
    @discardableResult public func setStudyExpanded(deckID: Int64, expanded: Bool,
                                                   includingDescendants: Bool = false) -> Task<Void, Never> {
        guard canSaveDeckState, let node = deck(deckID) else { return Task {} }
        func ids(_ node: CountedDeckNode) -> [Int64] { [node.id] + node.children.flatMap(ids) }
        let affected = includingDescendants ? ids(node) : [deckID]
        collapseRevision &+= 1; countsRevision &+= 1; deckTreeRevision &+= 1
        let revision = collapseRevision, expected = generation, previous = collapseTask
        for id in affected { pendingStudyCollapse[id] = (revision, !expanded) }
        let task = Task {
            await previous?.value
            guard expected == generation, canSaveDeckState else {
                clearPendingCollapse(affected, revision: revision)
                return
            }
            let current = affected.filter { pendingStudyCollapse[$0]?.revision == revision }
            guard !current.isEmpty else { return }
            do {
                let savedGeneration = try await saveStudyCollapse(current, !expanded)
                guard expected == generation, savedGeneration == expected, canSaveDeckState else {
                    clearPendingCollapse(current, revision: revision)
                    if expected == generation { deckTreeRevision &+= 1; refreshCounts() }
                    return
                }
                if current.contains(where: { pendingStudyCollapse[$0]?.revision == revision }),
                   error == "Couldn’t save deck expansion. Try again." { error = nil }
                // Keep identities/order/counts and browser state intact until the next query.
                decks = applyingStudyCollapse(Set(current), collapsed: !expanded, to: decks)
            } catch {
                if expected == generation, canSaveDeckState,
                   current.contains(where: { pendingStudyCollapse[$0]?.revision == revision }) {
                    self.error = "Couldn’t save deck expansion. Try again."
                }
            }
            guard expected == generation else { return }
            deckTreeRevision &+= 1
            clearPendingCollapse(current, revision: revision)
            refreshCounts()
        }
        collapseTask = task
        return task
    }

    private func clearPendingCollapse(_ ids: [Int64], revision: UInt64) {
        for id in ids where pendingStudyCollapse[id]?.revision == revision { pendingStudyCollapse[id] = nil }
    }
    private func applyingStudyCollapse(_ ids: Set<Int64>, collapsed: Bool, to nodes: [CountedDeckNode]) -> [CountedDeckNode] {
        nodes.map { node in
            CountedDeckNode(id: node.id, name: node.name, filtered: node.filtered,
                studyCollapsed: ids.contains(node.id) ? collapsed : node.studyCollapsed,
                browserCollapsed: node.browserCollapsed, counts: node.counts,
                children: applyingStudyCollapse(ids, collapsed: collapsed, to: node.children))
        }
    }

    /// Counts a review put off that no read has shown yet. Only a read clears it.
    @ObservationIgnored private var countsStale = false

    private func drainStaleCounts() {
        if countsStale { refreshCounts() }
    }

    public func refreshCounts() {
        countsRevision &+= 1
        guard foreground, state == .ready, !opening else {
            if review != nil { countsStale = true }
            return
        }
        guard countsTask == nil else { return }
        countsTask = Task {
            var owed = review != nil
            var observed: UInt64, shown: UInt64
            repeat {
                observed = countsRevision; shown = countsSnapshot
                // An answer can mark counts stale during the read before this one.
                owed = owed || countsStale
                countsStale = false
                await loadCounts()
            } while observed != countsRevision && foreground && state == .ready && !opening && !Task.isCancelled
            // The read failed, was dropped, or another one was due when the collection closed off.
            if owed, !Task.isCancelled, shown == countsSnapshot || observed != countsRevision { countsStale = true }
            countsTask = nil
        }
    }
    func loadCounts() async {
        let expected = generation, revision = deckTreeRevision
        // The day these counts are for: read before the tree, so a rollover meanwhile never
        // gives old counts the new day's end (N27.3).
        let dayEnd = day?.nextDayAt
        do {
            let tree = try await loadDeckTree()
            guard expected == generation, tree.generation == generation, revision == deckTreeRevision, !closed else { return }
            // New counts can mean another first card (a learning card came due).
            if tree.nodes != decks { studyWarmup.invalidate() }
            decks = tree.nodes
            countsNextLearningReadyAt = tree.nextLearningReadyAt
            // The kept read's empty pages hold until their own page reads them (N27.2).
            if readEmptyDecks?.generation != tree.generation {
                readEmptyDecks = (generation: tree.generation, ids: Set(keptHome?.snapshot.emptyDecks ?? []))
            }
            deckTreeGeneration = tree.generation
            deckTreeFailedGeneration = nil
            countsDayEndsAt = dayEnd
            countsSnapshot &+= 1
            if let token = deckListInteractive { deckListInteractive = nil; Signposts.end(token) }
            saveHomeSnapshot()
            refreshTodayNumbers()
            countTimer?.invalidate(); countTimer = nil
            if foreground && !configuration.clock.isFixed && Double(tree.nextChangeAt) < Date.distantFuture.timeIntervalSince1970 {
                let date = max(Date(timeIntervalSince1970: Double(tree.nextChangeAt)),
                    Date(timeIntervalSince1970: floor(configuration.clock.now().timeIntervalSince1970) + 1))
                countTimer = Timer(fire: date, interval: 0, repeats: false) { [weak self] _ in
                    Task { @MainActor in self?.refreshCounts() }
                }
                if let countTimer { RunLoop.main.add(countTimer, forMode: .common) }
            }
        } catch {
            if expected == generation, revision == deckTreeRevision, !closed {
                if self.error != "Couldn’t select this deck. Try again." {
                    self.error = "Couldn’t refresh decks. Try again."
                }
                // A first read that failed is known: Home says so instead of waiting (N27.1).
                if deckTreeGeneration != generation {
                    deckTreeFailedGeneration = generation
                    if let intent = firstReadSelectionIntent {
                        navigation.cancelDeckSelection(intent: intent)
                        firstReadSelectionIntent = nil
                    }
                }
            }
        }
    }
    public func deck(_ id: Int64) -> CountedDeckNode? {
        _ = decks
        return deckIndex[id]
    }

    /// What waits in the deck, from its tree or page counts. A deck outside the
    /// tree (hidden, with a page projection) counts as a regular deck.
    public func deckWaiting(_ id: Int64) -> DeckWaiting? {
        deckPage(id).map { DeckWaiting(counts: $0.counts, filtered: deck(id)?.filtered == true) }
    }
    /// F6: Study is offered when cards wait in a normal or filtered deck.
    /// An empty filtered page offers Rebuild instead.
    public func offersStudy(deckID: Int64) -> Bool { deckWaiting(deckID).map { $0.total > 0 } ?? false }

    public func deckPage(_ id: Int64) -> DeckPageDetail? {
        if let node = deck(id) {
            return DeckPageDetail(id: node.id, name: node.name, counts: node.counts)
        }
        let detail = currentSelectedDeckDetail
        return detail?.id == id ? detail : nil
    }

    public func refreshDeckPage(_ request: DeckPageRefreshRequest) async {
        let current = { self.deckPageRefreshRequest == request && !Task.isCancelled }
        guard current() else { return }
        selectedDeckEmptiness = nil
        do {
            if let loadFixtureDeckEmptiness {
                let empty = try await loadFixtureDeckEmptiness(request.deckID)
                guard current() else { return }
                selectedDeckEmptiness = (request: request, empty: empty)
                recordDeckPageEmptiness(request.deckID, empty: empty, generation: request.generation)
                return
            }
            let service = CoreDeckService()
            let before = try await service.allDeckNames()
            guard current(), before.generation == request.generation else { return }
            guard let entry = before.decks.first(where: { $0.id == request.deckID }) else {
                // N14.1: the deck is gone (deleted, or removed by a sync). Its page has
                // nothing to show, so the selection returns to the section's root.
                if navigation.review == nil, navigation.homeDeckPage?.rawValue == request.deckID {
                    navigation.select(.section(.home))
                }
                return
            }
            let state = try await service.studyState(deckID: request.deckID)
            guard current(), state.deck == request.deckID else { return }
            // studyState has no generation. Bracket it with actual stored deck
            // identity snapshots and a final ready-generation check.
            let after = try await service.allDeckNames()
            guard current(), after.generation == request.generation,
                  after.decks.first(where: { $0.id == request.deckID }) == entry else { return }
            let actualLifecycle = try await CoreCollectionService().lifecycle()
            guard current(), actualLifecycle == .ready(generation: request.generation) else { return }
            selectedDeckEmptiness = (request: request, empty: state.empty && !entry.filtered)
            recordDeckPageEmptiness(request.deckID, empty: state.empty && !entry.filtered, generation: request.generation)
            // A hidden empty deck needs a page projection. Tree counts remain
            // owned by loadCounts, including after a real card is added.
            if deck(request.deckID) == nil, navigation.homeDeckPage?.rawValue == request.deckID {
                let page = DeckPageDetail(id: entry.id, name: entry.fullName, counts: state.listCounts)
                selectedDeckDetail = (page: page, generation: request.generation, intent: request.intent)
            }
        } catch {
            if current() {
                selectedDeckEmptiness = nil
                // Keep the actionable selection failure until its save succeeds.
                if self.error != "Couldn’t select this deck. Try again." {
                    self.error = "Couldn’t refresh the deck. Try again."
                }
            }
        }
    }

    /// Rename refreshes page authority without selecting another deck or changing navigation.
    func refreshRenamedDeckPage(_ mutation: DeckMutation) async throws {
        guard navigation.homeDeckPage?.rawValue == mutation.id else { return }
        let expected = generation, intent = navigation.intentRevision
        let detail = try await resolveDeckPage(mutation)
        guard expected == generation, intent == navigation.intentRevision,
              navigation.homeDeckPage?.rawValue == mutation.id, canSaveDeckState else { return }
        selectedDeckDetail = deck(mutation.id) == nil ? (page: detail, generation: expected, intent: intent) : nil
    }

    func resolveDeckPage(_ mutation: DeckMutation) async throws -> DeckPageDetail {
        try await resolveDeckPage(id: mutation.id, fullName: mutation.name, generation: mutation.summary.generation)
    }

    private func resolveDeckPage(id: Int64, fullName: String, generation expected: UInt64) async throws -> DeckPageDetail {
        guard expected == generation, canSaveDeckState else {
            throw BridgeError.staleGeneration(planned: expected, current: generation)
        }
        if let node = deck(id) { return DeckPageDetail(id: id, name: fullName, counts: node.counts) }
        let state = try await CoreDeckService().studyState(deckID: id)
        guard expected == generation, canSaveDeckState, state.deck == id else {
            throw BridgeError.staleGeneration(planned: expected, current: generation)
        }
        return DeckPageDetail(id: id, name: fullName, counts: state.listCounts)
    }

    /// Runs the preparation now and waits for it, as a study entry point does.
    public func enableFsrs() async { _ = await studyPreparation.prepare(for: .tryAgain) }
    public func dismissStudyRefusal() { studyRefusal = nil }
    /// Try Again of F5.3: runs the step again and goes on to study when it commits.
    public func retryRefusedStudy() async {
        guard let refusal = studyRefusal else { return }
        studyRefusal = nil
        if refusal.studyAll { await startStudyAll(entry: .tryAgain) }
        else { _ = await startStudy(deckID: refusal.deckID, entry: .tryAgain) }
    }
    private func configureStudyWarmup() {
        studyWarmup.makeSurface = { [weak self] resolver in
            self?.makeReviewSurface(resolver) ?? ReviewPages(resolver: resolver)
        }
        studyWarmup.admitted = { [weak self] in
            guard let self else { return false }
            return !closed && !closing && !opening && state == .ready && foreground && !resuming
                && review == nil && walk == nil && !starting
        }
        studyWarmup.resolver = { [weak self] in self?.resolver }
    }
    private func configureStudyPreparation() {
        studyPreparation.environment = .init(
            status: { try await Core.fsrsPolicyStatus() },
            start: {
                let job = try await Core.enableFsrs()
                let reported = Task { @MainActor in
                    var last: UInt64?
                    for await value in job.progress { last = value.completed }
                    return last
                }
                return .init(cancel: { try? await job.cancel() }, finish: {
                    try await job.value()
                    return await reported.value
                })
            },
            sessionOpen: { [weak self] in self?.review?.sessionID != nil },
            syncFacts: { [weak self] in self?.sync.studyPreparationFacts ?? .none },
            nowMilliseconds: { [configuration] in Int64(configuration.clock.now().timeIntervalSince1970 * 1_000) },
            record: configuration.recordDiagnostic,
            committed: { [weak self] in self?.refreshCounts() })
        observeStudySyncFacts()
    }
    /// Reads what the service already publishes; no timer and no request (F5.1).
    private func observeStudySyncFacts() {
        let facts = withObservationTracking { sync.studyPreparationFacts } onChange: { [weak self] in
            Task { @MainActor in self?.observeStudySyncFacts() }
        }
        guard facts != studySyncFacts else { return }
        studySyncFacts = facts
        Task { await studyPreparation.syncChanged() }
    }
    public var canStudy: Bool { studyAdmissible && review == nil && walk == nil }
    /// What every start needs, a walk's later turns included (they start while its review shows).
    private var studyAdmissible: Bool { !sync.meguriCollectionWorkHeld && !deckNamesReserved && !opening && entryOwner?.busy != true && navigation.sheet != .collectionEntry && state == .ready && reviewIsActive && !resuming && !starting }
    public func startStudy(deckID: Int64) async {
        if awaitingOpen {
            // Study on a kept page, or before the open ends (N27.4): after the read, for the deck the read tree has.
            guard await awaitFirstRead(intent: navigation.intentRevision), deck(deckID) != nil else { return }
        }
        _ = await startStudy(deckID: deckID, entry: .study)
    }

    private enum StudyAttempt { case started, stopped, notReady, refusedByCore }

    /// Every study entry point ends here. A collection that is not ready for
    /// study is prepared first; the entry point shows the loading state of a
    /// starting session meanwhile and never waits for sync (F4, F5.1). When
    /// that fails, study is refused with Try Again and nothing else changes (F5.3).
    private func startStudy(deckID: Int64, entry: StudyPreparation.Entry, walk: StudyWalk? = nil) async -> Bool {
        var entry = entry
        var retry = false
        let intent = navigation.intentRevision
        while true {
            // A Study the person left while it waited is not started again (R22): a
            // deck's own, or a walk whose review has not shown yet (its first turn).
            if retry, navigation.intentRevision != intent,
               walk.map({ navigation.review?.session !== $0 }) ?? true { return false }
            switch await attemptStudy(deckID: deckID, entry: entry, walk: walk, retry: retry) {
            case .started: return true
            case .stopped: return false
            case .refusedByCore where entry != .refusedByCore:
                // The core found the switch off after our last read: read
                // again, run the step and go on (F1 item 5).
                entry = .refusedByCore; retry = true
            case .notReady, .refusedByCore:
                studyRefusal = .init(deckID: deckID, studyAll: walk != nil)
                return false
            }
        }
    }

    /// `retry`: the same start again after the core refused it; for a walk, the same turn.
    private func attemptStudy(deckID: Int64, entry: StudyPreparation.Entry, walk: StudyWalk? = nil,
                              retry: Bool = false) async -> StudyAttempt {
        // A walk's turn starts while its own review shows, never after it stopped.
        let walkCurrent: @MainActor @Sendable () -> Bool = { walk.map { self.walk === $0 && !$0.stopped } ?? true }
        let admitted = walk.map { _ in studyAdmissible && walkCurrent() && (review == nil || review === self.walk?.current) } ?? canStudy
        guard admitted, foreground,
              sceneActive, applicationActive, windowVisible, reviewWindowActive else { return .stopped }
        // Refused before anything is written: with no open collection to
        // prepare, and after a failed step, where Try Again runs it (F5.3).
        if !studyPreparation.available || (entry == .study && studyPreparation.phase == .failed) { return .notReady }
        starting = true
        defer {
            starting = false
            // A start that did not keep a session leaves the warm pages to be made again.
            if review == nil { studyWarmup.warm() }
        }
        let clicked = ContinuousClock.now
        let trace = StudyStartTrace(deckID: deckID)
        trace.finished = { [weak self] timings in self?.lastStudyStart = timings }
        let expected = generation, intent = navigation.intentRevision
        let current: @MainActor @Sendable () -> Bool = {
            expected == self.generation && intent == self.navigation.intentRevision &&
                self.canSaveDeckState && self.foreground && self.sceneActive && self.applicationActive &&
                self.windowVisible && self.reviewWindowActive && self.reviewIsActive && walkCurrent()
        }
        do {
            try configuration.nativeReviewInput?.admitStudy(deck: deckID, name: fullDeckName(deckID))
            guard await selectDeck(deckID: deckID, intent: intent, admission: current).value, current() else {
                trace.cancel(); return .stopped
            }
            trace.mark(.selected)
            guard let resolver = await mediaResolverForReview(), current() else { trace.cancel(); return .stopped }
            trace.mark(.media)
            // A deck's own session replaces the previous one, a walk's included (N24.2). A
            // walk's turn leaves it until the walk has an answer (`closeWalk`).
            if walk == nil { previousRecord = nil; previousWalk = nil }
            // The warm pages, with this deck's first card when it was prepared
            // after the last change (R1813); otherwise new pages, as before.
            let surface: any ReviewCardSurface
            if let warm = studyWarmup.take(deckID: deckID, resolver: resolver) {
                surface = warm.surface
                trace.pagesWereWarm()
            } else {
                surface = makeReviewSurface(resolver)
            }
            trace.mark(.pages)
            (surface as? ReviewPages)?.startTrace = trace
            let model = ReviewCoordinator(deckID: deckID, surface: surface,
                store: records, clock: configuration.clock, client: reviewSessionClient,
                nativeInput: configuration.nativeReviewInput, nativeGeneration: expected,
                recordDiagnostic: configuration.recordDiagnostic)
            model.startTrace = trace
            model.nativeInputEligibility = { [weak self, weak model] in
                guard let self, let model else { return false }
                return self.generation == expected && self.reviewIsActive && self.foreground &&
                    self.sceneActive && self.applicationActive && self.windowVisible && self.reviewWindowActive &&
                    self.review === model
            }
            var refusedByCore = false
            model.onPolicyRefusal = { refusedByCore = true }
            if let walk {
                // Undo reaches the open deck's answers only (N24.3), and waits while the walk
                // moves between decks.
                model.sessionScopedUndo = true
                model.undoHeld = { [weak walk] in walk?.advancing ?? false }
                model.onTerminal = { [weak self, weak walk, weak model] in
                    guard let self, let walk, let model, walk.current === model else { return }
                    self.requestAdvance(walk)
                }
            }
            // Study's screen stays until the first card is ready (N16.8): the
            // review appears with it, or after `reviewRevealDelay` with its
            // progress indicator while the collection is prepared or the
            // session starts. No session is open yet, so the step may run.
            presentReview(model, walk: walk, retry: retry, deferred: true, since: clicked)
            let prepared = await studyPreparation.prepare(for: entry)
            trace.mark(.prepared)
            guard !closed, !closing, expected == generation, review === model, model.phase != .ended else { return .stopped }
            guard prepared else {
                trace.cancel()
                navigation.endReview(); review = nil
                return .notReady
            }
            await model.start()
            #if DEBUG
            logStartupActivity("startup.complete", model: model, generation: expected)
            #endif
            guard !closed, !closing, expected == generation, review === model, model.phase != .ended else { return .stopped }
            // Startup has released its operation. Serialize with lifecycle work
            // now: a pause may have awaited it, or coalesced resumes may have
            // returned before the session ID arrived. Never await this in start().
            let previous = lifecycleTask
            var activityFailure: (any Error)?
            let reconciliation = Task {
                await previous?.value
                guard !closed, !closing, expected == generation, review === model, model.phase != .ended else { return }
                do {
                    if !reviewIsActive { try await model.pause() }
                    else if foreground, !resuming, self.resolver != nil { try await model.resume() }
                } catch { activityFailure = error }
            }
            lifecycleTask = reconciliation
            await reconciliation.value
            #if DEBUG
            logStartupActivity("startup.reconciled", model: model, generation: expected)
            #endif
            guard !closed, !closing, expected == generation, review === model, model.phase != .ended else { return .stopped }
            if let activityFailure { throw activityFailure }
            if model.sessionID == nil {
                // A walk keeps its review up while the step runs again for this turn.
                if refusedByCore, walk != nil { return .refusedByCore }
                navigation.endReview(); review = nil
                if refusedByCore { return .refusedByCore }
                error = model.notice
                return .stopped
            }
            // A started session that has not shown yet (paused at once, say) shows now.
            revealReview(model)
            return .started
        } catch {
            trace.cancel()
            self.error = String(describing: error)
            return .stopped
        }
    }
    #if DEBUG
    private func logStartupActivity(_ stage: String, model: ReviewCoordinator, generation expected: UInt64) {
        let currentOwner = !closed && !closing && expected == generation && review === model && model.phase != .ended
        let logger = Logger(subsystem: "Meguri", category: "ReviewActivityStage")
        logger.debug("\(stage, privacy: .public) currentOwner=\(currentOwner, privacy: .public) reviewIsActive=\(self.reviewIsActive, privacy: .public) paused=\(model.paused, privacy: .public) foreground=\(self.foreground, privacy: .public) sceneActive=\(self.sceneActive, privacy: .public) applicationActive=\(self.applicationActive, privacy: .public) windowVisible=\(self.windowVisible, privacy: .public) reviewWindowActive=\(self.reviewWindowActive, privacy: .public) reviewVisible=\(self.reviewVisible, privacy: .public) hostCountZero=\(self.visibleReviewHosts == 0, privacy: .public) presentationAllowsInput=\(self.reviewPresentationAllowsInput, privacy: .public)")
    }
    #endif
    func presentReview(_ model: ReviewCoordinator, walk: StudyWalk? = nil, retry: Bool = false, deferred: Bool = false,
                       since clicked: ContinuousClock.Instant = .now) {
        let onTerminal = model.onTerminal
        model.onTerminal = { [weak self, weak model] in
            if let self, self.review === model { self.drainStaleCounts() }
            onTerminal?()
        }
        reviewCountsRevision = countsRevision
        reviewVisible = true
        review = model
        // The walk is the presentation: its next deck keeps the same review on screen.
        walk?.present(model, retry: retry)
        let shown = walk.map { navigation.review?.session === $0 } ?? false
        // The wait counts from the click: the selection and the media binding are part of it.
        let delay = reviewRevealDelay - (ContinuousClock.now - clicked)
        guard deferred, !shown, delay > .zero else { return showReview(model, walk: walk) }
        let wait = reviewRevealWait
        let deadline = Task { [weak self, weak model] in
            await wait(delay)
            guard !Task.isCancelled, let self, let model else { return }
            self.revealReview(model)
        }
        pendingReview = PendingReview(model: model, walk: walk, intent: navigation.intentRevision, deadline: deadline)
        model.onFirstPresentation = { [weak self, weak model] in
            guard let self, let model else { return }
            self.revealReview(model)
        }
    }
    /// Study's review appears: with its first card, or late with its progress indicator (N16.8).
    private func revealReview(_ model: ReviewCoordinator) {
        guard let pending = pendingReview, pending.model === model else { return }
        pending.deadline.cancel()
        pendingReview = nil
        model.onFirstPresentation = nil
        guard review === model, !closed, !closing, model.phase != .ended else { return }
        // A start the core refused, or that failed before its session opened,
        // never shows: `attemptStudy` ends it (N16.8).
        guard model.sessionID != nil || model.phase != .error else { return }
        // The person went elsewhere while Study waited: as a row change ends an
        // open review (R22), the session ends without showing. One that cannot
        // end shows with its error, so Back to Decks can try again.
        guard navigation.intentRevision == pending.intent else {
            let walk = pending.walk
            Task {
                await finishReview()
                if review === model, model.phase != .ended { showReview(model, walk: walk) }
            }
            return
        }
        showReview(model, walk: pending.walk)
    }
    private func showReview(_ model: ReviewCoordinator, walk: StudyWalk?) {
        if let walk {
            if navigation.review?.session !== walk {
                navigation.startReview(ReviewPresentation(deck: DeckID(rawValue: model.record.deckID), session: walk))
            }
        } else {
            navigation.startReview(ReviewPresentation(deck: DeckID(rawValue: model.record.deckID), session: model))
        }
        model.startTrace?.mark(.revealed)
    }
    public func finishReview() async {
        guard let review else { return }
        // E7: leaving the review closes Edit Note as Cancel does, asking first.
        // The question lives in the review's form: a navigation that already
        // dropped the review (another row, another section) presents it again
        // first, so the question shows and Keep Editing leaves it on screen.
        if editFlowOwner?.isPresented == true, navigation.review == nil {
            // During a walk the presentation's session is the walk (N24.3).
            let session: AnyObject = walk ?? review
            navigation.startReview(ReviewPresentation(deck: DeckID(rawValue: review.record.deckID), session: session))
        }
        guard await editFlowOwner?.requestCancel() != false, self.review === review else { return }
        let countsBeforeEnd = reviewCountsRevision
        // Start Home's read before end() drains outstanding review work. A late
        // answer marks stale again and review's didSet requests the coalesced repeat.
        drainStaleCounts()
        // Back to Decks, Esc and Done stop the walk: no other deck starts (N24.3).
        walk?.stop()
        let expected = generation
        guard await review.end() else { return }
        // Another owner (a new collection, a successor review) can have taken over meanwhile.
        guard self.review === review, expected == generation else { return }
        // A deck page shows a previous session only for a single-deck session (N24.2), and
        // a single-deck session replaces an earlier walk on Today. A walk's is written
        // when it closes, only if it answered a card.
        if walk == nil { previousRecord = review.record; previousWalk = nil }
        self.review = nil; navigation.endReview()
        // The reads made during the review saved no snapshot for the next launch (N27.2).
        saveHomeSnapshot()
        await studyPreparation.sessionEnded()
        if countsRevision == countsBeforeEnd { refreshCounts() }
    }

    /// N16.11: the leech popover's Show in Browse, where Browse is shown. It leaves the
    /// review as Back to Decks does, then opens Browse on that one card.
    public var reviewShowInBrowse: ((Int64) -> Void)? {
        guard deckImportBrowseAvailable else { return nil }
        let expected = generation
        return { [weak self] cardID in
            Task { [weak self] in
                guard let self else { return }
                await self.finishReview()
                // Edit Note's Keep Editing, or a failed end, leaves the review open. A
                // collection that replaced this one meanwhile has no such card to show.
                guard self.review == nil, self.generation == expected else { return }
                self.navigation.browseSearch = "cid:\(cardID)"
                self.navigation.setPath([], for: .browse)
                self.navigation.scrollToTop(.section(.browse))
                self.navigation.show(.browse)
            }
        }
    }

    // MARK: Study All Decks (N24.3)

    /// The decks Today's Study walks, from the deck list's counts (N24.2's first line).
    public var studyAllDecks: [StudyWalk.Deck] { StudyWalk.decks(from: decks) }

    /// Today's Study button and its keys: available while a deck waits and Study is.
    public var studyAllAvailable: Bool {
        !studyAllDecks.isEmpty && canStudy && navigation.sheet == nil && !addNotePresentation.opening
    }

    /// Today's Study: walks the top-level normal decks with cards waiting, each as one
    /// ordinary session, in one review presentation. Its availability is read again when
    /// it runs, not only when the click or key arrived.
    public func startStudyAll() async {
        if awaitingOpen {
            // Today's Study on kept content, or before the open ends (N27.4): the walk is the read tree's.
            guard await awaitFirstRead(intent: navigation.intentRevision) else { return }
        }
        guard studyAllAvailable else { return }
        await startStudyAll(entry: .study)
    }

    // MARK: Starting a deck from the deck list (H12)

    /// A double-click, or Return or S on a selected deck row, as it was asked for.
    public struct DeckListStudyRequest: Sendable {
        public let deckID: Int64
        fileprivate let opens: UInt64
    }

    /// Taken when the click or key arrives.
    public func deckListStudyRequest(deckID: Int64) -> DeckListStudyRequest {
        DeckListStudyRequest(deckID: deckID, opens: deckPageOpens)
    }

    /// Starts the request's deck once no deck page is opening (a page that opened later would
    /// end the review), unless a later selection took the window elsewhere. The open of the
    /// double-click's own second click is the same deck's and keeps the request.
    /// A deck with nothing to study opens its page; otherwise it starts ordinary study.
    public func startFromDeckList(_ request: DeckListStudyRequest) async {
        await Task.yield()
        await deckPageOpened()
        guard deckListRequestIsCurrent(request), deck(request.deckID) != nil else { return }
        guard offersStudy(deckID: request.deckID) else {
            if navigation.homeDeckPage?.rawValue != request.deckID { openDeckPage(deckID: request.deckID) }
            return
        }
        guard canStudy, navigation.sheet == nil, !addNotePresentation.opening else { return }
        await startStudy(deckID: request.deckID)
    }

    func deckListRequestIsCurrent(_ request: DeckListStudyRequest) -> Bool {
        let since = deckPageOpens &- request.opens
        guard since <= UInt64(recentDeckPageOpens.count),
              recentDeckPageOpens.suffix(Int(since)).allSatisfy({ $0 == request.deckID }) else { return false }
        return navigation.sidebarSelection == .deck(DeckID(request.deckID))
    }

    private func startStudyAll(entry: StudyPreparation.Entry) async {
        let list = studyAllDecks
        guard canStudy, !list.isEmpty else { return }
        let walk = StudyWalk(decks: list)
        self.walk = walk
        let task = Task { await advance(walk, entry: entry) }
        walkTask = task
        await task.value
    }

    /// The open deck came to its end: move on once whatever runs now has finished.
    private func requestAdvance(_ walk: StudyWalk) {
        guard self.walk === walk, !walk.stopped else { return }
        // Synchronously, with the terminal state: no frame shows that deck's end screen.
        walk.markAdvancing()
        let previous = walkTask
        walkTask = Task { await previous?.value; await advance(walk) }
    }

    /// One step of the walk: end the open deck's session if another deck has a card ready
    /// now and start that one, or show the walk's finished screen on the open deck.
    private func advance(_ walk: StudyWalk, entry: StudyPreparation.Entry = .study) async {
        guard self.walk === walk, !walk.stopped else { return }
        let countsBeforeAdvance = countsRevision
        let open = walk.current
        // Keep Going (or an error) can take the open deck away from its end at any await.
        func openStillEnded() -> Bool {
            guard let open else { return true }
            return open.phase == .waiting || open.phase == .finished
        }
        guard openStillEnded() else { walk.settle(); return }
        walk.beginAdvance()
        while let deck = walk.nextDeck() {
            // The open deck's own Keep Going covers it.
            if open?.record.deckID == deck.id { continue }
            let readiness = await readiness(of: deck.id)
            guard self.walk === walk, !walk.stopped else { return }
            guard openStillEnded() else { walk.settle(); return }
            guard readiness.ready else { walk.skip(deck, learningLater: readiness.learningLater); continue }
            if let open {
                // Read before end(), which leaves the phase `.ended`. Counted after it: end()
                // waits for pending work, and a commit that fails meanwhile takes a rejected
                // answer out of the record.
                let leftForEnd = open.phase == .waiting
                guard await open.end() else {
                    // The session did not end: it stays on screen with its error, as after
                    // Back to Decks, which tries again; no other deck starts.
                    walk.stop()
                    return
                }
                walk.close(open, leftForEnd: leftForEnd)
                await studyPreparation.sessionEnded()
                guard self.walk === walk, !walk.stopped else { return }
            }
            let started = await startStudy(deckID: deck.id, entry: entry, walk: walk)
            guard self.walk === walk, !walk.stopped else { return }
            guard started else {
                // A start that stopped with its session open (a pause that could not save)
                // stays on screen, as a failed end does, so Back to Decks closes it.
                if let model = review, model.sessionID != nil, model.phase != .ended {
                    walk.stop()
                    return
                }
                endWalkAtToday(walk, countsBeforeAdvance: countsBeforeAdvance)
                return
            }
            // A start that found no card has asked for the next step already.
            if let model = walk.current, model.phase != .waiting, model.phase != .finished { walk.settle() }
            return
        }
        guard walk.current != nil else {
            // No deck had a card ready after all: nothing was presented.
            self.walk = nil
            if countsRevision == countsBeforeAdvance { refreshCounts() }
            return
        }
        walk.finish()
    }

    /// Whether a deck has a card to show now (`sched/counts` C7: not finished, not empty).
    /// A deck gone from the list before its turn has none. A read that fails says nothing
    /// about the deck: its start decides, and a start that finds no card is skipped.
    private func readiness(of deckID: Int64) async -> (ready: Bool, learningLater: Bool) {
        guard deck(deckID) != nil else { return (false, false) }
        guard let state = try? await reviewSessionClient.studyState(deckID: deckID), state.deck == deckID else {
            return (true, false)
        }
        return (!state.finished && !state.empty, state.learningLaterToday > 0)
    }

    /// The next deck could not start: the window returns to Today, with what was answered.
    private func endWalkAtToday(_ walk: StudyWalk, countsBeforeAdvance: UInt64) {
        if review != nil { review = nil } else { closeWalk(walk) }
        navigation.endReview()
        saveHomeSnapshot()
        if countsRevision == countsBeforeAdvance { refreshCounts() }
    }

    private func closeWalk(_ walk: StudyWalk) {
        walk.stop()
        if self.walk === walk {
            // Only a walk that answered a card replaces the previous session (N24.2).
            if let summary = walk.previousSession(at: configuration.clock.now()) {
                previousWalk = summary; previousRecord = nil
            }
            self.walk = nil
        }
    }

    /// Another collection: no walk and no record of one applies.
    private func dropWalk() {
        walk?.stop(); walk = nil; previousWalk = nil
        // Today's numbers were the other collection's.
        studiedToday = nil; nextLearningReadyAt = nil
    }

    // MARK: Today's numbers (T12, N24.2)

    /// Reads T12's numbers again, and while nothing waits uses the counted tree's learning time;
    /// coalesced, and never on the page's path (the counts show first).
    func refreshTodayNumbers() {
        todayRevision &+= 1
        guard todayTask == nil else { return }
        todayTask = Task {
            var observed: UInt64
            repeat {
                observed = todayRevision
                await loadTodayNumbers()
            } while observed != todayRevision && !closed && !Task.isCancelled
            todayTask = nil
        }
    }

    func loadTodayNumbers() async {
        let expected = generation, snapshot = countsSnapshot
        let readyAt = countsNextLearningReadyAt
        let dayEnd = day?.nextDayAt
        if let numbers = try? await studiedTodayService.numbers(),
           expected == generation, numbers.generation == expected, !closed {
            studiedToday = numbers
            studiedDayEndsAt = dayEnd
        }
        guard expected == generation, snapshot == countsSnapshot, !closed else { return }
        nextLearningReadyAt = studyAllDecks.isEmpty && deckTreeGeneration == expected
            ? readyAt.map { Date(timeIntervalSince1970: Double($0)) } : nil
        todayNumbersRead(generation: expected)
    }
    private func todayNumbersRead(generation expected: UInt64) {
        todayNumbersGeneration = expected
        saveHomeSnapshot()
        // Both reads are this launch's now: the kept one has nothing left to show.
        if deckTreeRead { keptHome = nil }
    }

    /// Keeps what Home shows for the next launch (N27.2): after each read that applied, for
    /// the file this generation opened. Writes only when something changed, off the main thread.
    private func saveHomeSnapshot() {
        // Not during a review: its answers refresh the counts after each card; its end saves.
        guard let homeSnapshots, deckTreeRead, review == nil, let identity = snapshotIdentity,
              identity.generation == generation else { return }
        let snapshot = HomeSnapshot(collection: identity.identity, dayEndsAt: countsDayEndsAt, decks: decks,
            // Today's numbers only with the counts of the same study day.
            studied: studiedDayEndsAt == countsDayEndsAt ? studiedToday : nil, nextLearningReadyAt: todayNumbersGeneration == generation ? nextLearningReadyAt : nil,
            previous: previousSession, previousAnswers: previousRecord?.answers.count,
            emptyDecks: readEmptyDecks?.generation == generation
                ? (readEmptyDecks?.ids ?? []).filter { deck($0) != nil }.sorted() : [])
        guard snapshot != lastSnapshot else { return }
        lastSnapshot = snapshot
        homeSnapshots.save(snapshot)
    }

    /// The collection is replaced, removed or about to be: its last read never shows again (N27.2).
    /// `replaced`: the open generation is another file now, whose own read writes the next one.
    private func dropKeptHome(replaced: Bool) {
        keptHome = nil; lastSnapshot = nil
        if replaced { snapshotIdentity = nil; todayNumbersGeneration = nil }
        homeSnapshots?.remove()
    }
    /// Waits for queued snapshot writes (tests).
    func flushHomeSnapshot() { homeSnapshots?.flush() }
    public func navigationChanged() {
        if navigation.review == nil, review != nil {
            drainStaleCounts()
            Task { await finishReview() }
        }
    }
    public func setSceneActive(_ active: Bool) {
        if !active { syncPresentation.cancelStatusHandoff(); widgetActivity?.startFlush() }
        sceneActive = active
        updateReviewActivity()
    }
    public func setApplicationActive(_ active: Bool) {
        guard active != applicationActive else { return }
        applicationActive = active
        updateReviewActivity()
    }
    public func setReviewVisible(_ visible: Bool) {
        visibleReviewHosts = max(0, visibleReviewHosts + (visible ? 1 : -1))
        reviewVisible = visibleReviewHosts > 0
        updateReviewActivity()
    }
    public func setReviewWindowVisible(_ visible: Bool) { windowVisible = visible; updateReviewActivity() }
    public func setReviewWindowActive(_ active: Bool) { reviewWindowActive = active; updateReviewActivity() }
    public func setReviewObscured(_ value: Bool) {
        reviewPresentationAllowsInput = !value
        updateReviewActivity()
    }
    private func updateReviewActivity() {
        if !reviewIsActive { review?.beginPause() }
        let previous = lifecycleTask
        lifecycleTask = Task {
            await previous?.value
            guard foreground, !resuming, !closed, let review else { return }
            do {
                if reviewIsActive, resolver != nil { try await review.resume() }
                else { try await review.pause() }
            } catch { self.error = String(describing: error) }
        }
    }
    public func setForeground(_ active: Bool) {
        setForeground(active, deadlineMilliseconds: nil)
    }
    private func setForeground(_ active: Bool, deadlineMilliseconds: Int64?,
                               currentBudgetMilliseconds: (@MainActor () -> Double?)? = nil) {
        guard active != foreground else { return }
        let remainingAtEntry = deadlineMilliseconds.map { Double($0) - Date().timeIntervalSince1970 * 1_000 }
        let began = ContinuousClock.now
        if !active {
            backgroundLease &+= 1
            backgroundLeaseExpired = false
        }
        foreground = active
        backupTrigger.setTimerEnabled(active)
        // MP6.10: back in the foreground, the background path stops waiting for a
        // review window's round; the foreground's own round sends what is left.
        if active { sync.endMeguriRoundWait() }
        let cancelledEditor = active ? nil : cancelPendingEditorReplacement()
        if !active { syncPresentation.cancelStatusHandoff(); meguriSignInPreparationTask?.cancel() }
        resuming = active
        localResumeDone = false
        resumeRequest &+= 1
        let request = resumeRequest
        if !active { review?.beginPause(); day?.pause(); backupTrigger.pauseTimer(); countTimer?.invalidate(); studyWarmup.release() }
        let lease = backgroundLease
        let previous = lifecycleTask
        lifecycleTask = Task {
            // Every way out of a foreground return ends `resuming`, a thrown
            // resume included: it gates the deck writers (deckNamesAllowed),
            // so a stuck flag would leave their Save disabled for good. Only
            // this request's flag: a later background or foreground owns its own.
            defer { endResuming(request) }
            await cancelledEditor?.waitForFinish()
            await previous?.value
            if !active {
                await deckPreviewOwner?.closeReading()
                await mediaMaintenance.cancelAndDrain()
                await backupOwner?.cancelAndDrain()
                _ = await backupPreparationTask?.result
                await meguriSignInPreparationTask?.value
                await filteredStudyOwner?.waitForOperation(); await deckNamesOwner?.cancelAndDrain(); await deckOptionsOwner?.cancelAndDrain(); await noteTypesOwner?.cancelAndDrain(); await deckDeletionOwner?.cancelAndDrain(); await manualOwner?.cancelAndDrain(); await entryOwner?.cancelAndDrain(); await exportOwner?.cancelAndDrain(); await deckImportOwner?.cancelAndDrain()
            }
            await openTask?.value
            guard !closed, state != .unopened else { return }
            if state == .creationRecovery || backupRecoveryRequired {
                // There may be no writer to resume/suspend. Preserve the bounded
                // create error and retained resources until the drained close.
                if !active {
                    if !backupRecoveryRequired, case .ready? = try? await collection.lifecycle() { try? await collection.flushForBackground() }
                    _ = await sync.cancelAndDrain()
                }
                return
            }
            if state == .noFile {
                // A retained NoCollection Host has provider work to drain,
                // even though there is no local writer to flush or suspend.
                if sync.syncOwnerAttached {
                    if active { await sync.foregroundAfterLocalResume() }
                    else { _ = await sync.backgroundAfterLocalFlush(deadlineMilliseconds: backgroundLeaseExpired || lease != backgroundLease ? nil : deadlineMilliseconds) }
                }
                return
            }
            do {
                if active {
                    let began = day?.beginResult()
                    let report = try await collection.resume()
                    lifecycle = try await collection.lifecycle()
                    if let began { day?.result(nextDayAt: report.nextDayAt, beganAt: began) }
                    if report.activeSession != review?.sessionID {
                        editFlowOwner?.generationEnded()
                        review?.generationEnded(); review = nil; navigation.endReview()
                    }
                    await refreshMedia(freshOpportunity: true)
                    if reviewIsActive, resolver != nil { try await review?.resume() }
                    // The collection and the review are back: the deck writers
                    // (Deck Options' Save among them) may start again while sync
                    // and the opening backup still run. Other admissions keep
                    // waiting for `resuming` to end below, after that maintenance.
                    if request == resumeRequest { localResumeDone = true }
                    await sync.foregroundAfterLocalResume()
                    if !closing, !backupRecoveryRequired { await backupTrigger.run(.opened) }
                    await addFlowOwner?.resumeInput()
                    endResuming(request)
                    deferredSuspend = nil
                    #if os(macOS)
                    miningBackgroundGeneration = nil
                    #endif
                    refreshCounts()
                    studyWarmup.warm()
                    deckNamesOwner?.resumeResult()
                    if filteredStudyOwner?.needsRefresh == true { filteredStudyOwner?.refresh() }
                } else {
                    do { try await review?.pause() }
                    catch { self.error = String(describing: error) }
                    // W3: Browse's inspector saves its note before the background.
                    guard await browseOwner?.inspector.flushForBackground() != false else {
                        throw BridgeError.unavailable(reason: "The note in Browse could not be saved. Its text has been kept.")
                    }
                    guard await addFlowOwner?.flushForBackground() != false else {
                        throw BridgeError.unavailable(reason: "The note editor could not flush. Your draft has been kept.")
                    }
                    try await collection.flushForBackground()
                    didFlushLocally?()
                    guard await sync.backgroundAfterLocalFlush(deadlineMilliseconds: backgroundLeaseExpired || lease != backgroundLease ? nil : deadlineMilliseconds) else {
                        throw BridgeError.unavailable(reason: "Sync could not suspend")
                    }
                    // The widget's file takes what the background sync brought in, while
                    // the collection is still open to read, under the backup's own conditions.
                    if !foreground, !closing, lease == backgroundLease, !backgroundLeaseExpired {
                        await widgetActivity?.flushPending()
                    }
                    if !foreground, !closing, lease == backgroundLease, !backgroundLeaseExpired {
                        await backupTrigger.run(.background)
                    }
                    // An expired lease skips Background, but still owns the
                    // cancelled automatic operation until its terminal result.
                    await backupTrigger.drain()
                    backupTrigger.pauseTimer()
                    guard !foreground, !closing, !closed, lease == backgroundLease, !backgroundLeaseExpired else { return }
                    #if os(macOS)
                    if miningOwner?.enabled == true {
                        // P1.1/H14: browser mining outlives the main window.
                        // Keep only the already-open collection; review input
                        // and sync still follow the background policy above.
                        miningBackgroundGeneration = generation
                        return
                    }
                    #endif
                    let timeout: UInt32
                    // Keep the sync event's absolute deadline, but charge local
                    // drains against monotonic time so wall-clock changes cannot
                    // extend or exhaust the original UIKit estimate.
                    let remaining = remainingAtEntry.map { $0 - (ContinuousClock.now - began) / .milliseconds(1) }
                        ?? currentBudgetMilliseconds?()
                    if let remaining {
                        guard remaining >= 1 else { return }
                        // SQLite busy_timeout accepts signed 32-bit milliseconds;
                        // keep that bound even though the bridge takes UInt32.
                        timeout = UInt32(min(remaining, Double(Int32.max)))
                    } else {
                        // S1's WAL flush does not release locks. An unknown OS
                        // estimate still needs the original bounded local suspend.
                        timeout = Self.defaultBackgroundSuspendTimeoutMilliseconds
                    }
                    try await suspendCollectionForBackground(timeoutMilliseconds: timeout)
                }
            } catch { self.error = String(describing: error) }
        }
    }
    private func suspendCollectionForBackground(
        timeoutMilliseconds: UInt32 = ReviewCollection.defaultBackgroundSuspendTimeoutMilliseconds
    ) async throws {
        do {
            switch try await finalBackgroundSuspend(timeoutMilliseconds) {
            case .suspended: deferredSuspend = nil
            case .deferred(let id): deferredSuspend = id
            }
        } catch BridgeError.suspendDeadline(let phase) {
            // S1/S4: incomplete teardown is recovered by the real foreground resume.
            // Do not overwrite (or clear) an unrelated error shown by Home.
            Logger(subsystem: "Meguri", category: "BackgroundSuspend")
                .notice("Background suspend deadline: \(phase, privacy: .private)")
        }
    }
    public func waitForLifecycle() async { await lifecycleTask?.value }
    func waitForCounts() async { await countsTask?.value }
    func waitForTodayNumbers() async { await todayTask?.value }
    /// Waits for the walk's queued steps, the ones they queue included.
    func waitForWalk() async {
        while let task = walkTask {
            await task.value
            if walkTask == task { return }
        }
    }
    func waitForCollectionActivation() async { await collectionActivationCompletion?.value }
    /// The UIKit assertion owner supplies the OS's remaining time, never a
    /// guessed duration. Tokens keep a late expiry out of a later foreground.
    public func beginBackgroundTask(deadlineMilliseconds: Int64?,
                                    currentBudgetMilliseconds: (@MainActor () -> Double?)? = nil) -> UInt64? {
        guard foreground else { return nil }
        setForeground(false, deadlineMilliseconds: deadlineMilliseconds, currentBudgetMilliseconds: currentBudgetMilliseconds)
        return backgroundLease
    }
    public func backgroundTaskExpired(_ token: UInt64) {
        guard token == backgroundLease, !foreground else { return }
        backgroundLeaseExpired = true
        backupTrigger.cancelPending()
        sync.backgroundExpired()
    }
    public func systemTimeChanged() {
        NSTimeZone.resetSystemTimeZone()
        guard foreground, state == .ready else { return }
        Task { await day?.checkNow() }
    }
    @discardableResult public func close() async -> Bool { await close(quitting: false) }
    @discardableResult public func closeForQuit() async -> Bool {
        #if os(macOS)
        await miningOwner?.shutdown()
        #endif
        let closed = await close(quitting: true)
        #if os(macOS)
        if !closed { miningOwner?.resumeAfterRefusedQuit() }
        #endif
        return closed
    }
    private func close(quitting: Bool) async -> Bool {
        syncPresentation.cancelStatusHandoff()
        if let closeTask { return await closeTask.value }
        if closed { return true }
        meguriSignInPreparationTask?.cancel()
        let task = Task { await performClose(quitting: quitting) }
        closeTask = task
        let result = await task.value
        closeTask = nil
        return result
    }
    private func performClose(quitting: Bool) async -> Bool {
        // W3: Browse's inspector saves its note before the collection closes;
        // a save that failed keeps the collection open, with the text.
        if await browseOwner?.inspector.flushForBackground() == false { return false }
        closing = true
        defer {
            closing = false
            if closed { mediaMaintenance.stop() }
            if closed, backupRestoreDrainPending {
                backupRestoreDrainPending = false; backupRestoreState = nil; opening = false
            }
            if !closed, !backupRecoveryRequired, case .ready(let next) = lifecycle {
                backupTrigger.own(next)
                backupTrigger.setTimerEnabled(foreground)
                if foreground, !backupRecoveryRequired { Task { await backupTrigger.run(.opened) } }
            }
        }
        if let cancelledEditor = cancelPendingEditorReplacement() {
            // Its guard joins accepted Add work and releases the same host;
            // its candidate cleanup owns the reservation until completion.
            await cancelledEditor.waitForFinish()
            if addFlowOwner?.isPresented == true { return false }
        }
        // The editor guard precedes cancellation, Core flush and Core close.
        // Keep Editing cancels quit without retiring the collection owner.
        guard await editFlowOwner?.requestCancel() != false else { return false }
        guard await addFlowOwner?.requestClose() != false else { return false }
        // Upload… has no Note Types owner to cancel it. Its replacement may
        // hold collectionActivationCompletion below until MP7 media drains.
        sync.cancelNotetypeStructureSave()
        // Retire automatic archives before joining lifecycle/open work that
        // may itself be waiting on one. Keep the join: no mutation is abandoned.
        await mediaMaintenance.cancelAndDrain()
        backupTrigger.setTimerEnabled(false)
        backupTrigger.pauseTimer()
        backupTrigger.cancelPending()
        meguriSignInPreparationTask?.cancel()
        await meguriSignInPreparationTask?.value
        invalidateDeckActions()
        await filteredStudyOwner?.waitForOperation()
        await deckNamesOwner?.cancelAndDrain()
        await deckOptionsOwner?.cancelAndDrain()
        await noteTypesOwner?.cancelAndDrain()
        await deckDeletionOwner?.cancelAndDrain()
        _ = await selectionTask?.value
        await collapseTask?.value
        await manualOwner?.cancelAndDrain()
        await backupOwner?.cancelAndDrain()
        _ = await backupPreparationTask?.result
        await entryOwner?.cancelAndDrain()
        await exportOwner?.cancelAndDrain()
        await deckImportOwner?.collectionClosing()
        await deckPreviewOwner?.closeAll()
        await openTask?.value
        _ = await providerHostPreparationTask?.result
        for task in Array(providerPreparationTasks.values) { _ = await task.result }
        await collectionActivationCompletion?.value
        await lifecycleTask?.value
        // Preserve the owner's no-file/unopened cleanup admission, including a
        // failed open whose absent host still has a historical failed lifecycle.
        // Other presentation states need a fresh no-collection read after joins.
        let noCollectionCleanup: Bool
        // Core close also supports a failed creation owner, drains its jobs and
        // flushes a writer if one survived. Preflush requires an open collection
        // and would otherwise prevent the recovery screen's Quit instruction.
        if state == .noFile || state == .unopened || state == .creationRecovery || backupRecoveryRequired {
            noCollectionCleanup = true
        } else {
            do {
                switch try await collection.lifecycle() {
                case .noCollection, .failed: noCollectionCleanup = true
                default: noCollectionCleanup = false
                }
            }
            catch { self.error = String(describing: error); return false }
        }
        if noCollectionCleanup {
            backupTrigger.own(nil)
            await backupTrigger.drain()
            guard await sync.cancelAndDrain() else { return false }
            do { try await collection.close() }
            catch { self.error = "Couldn’t close the collection. Try again."; return false }
            closed = true; ChangeFanout.shared.unsubscribe(self)
            review?.generationEnded(); review = nil; navigation.endReview()
            invalidateMedia(); await mediaCloseTask?.value
            return true
        }
        if review != nil { await finishReview(); if review != nil { return false } }
        do {
            try await collection.flushForBackground()
            if quitting {
                var quitAllowed = false
                await sync.quitAfterLocalFlush { quitAllowed = true }
                guard quitAllowed else { return false }
            }
            await backupTrigger.run(quitting ? .quit : .background)
            backupTrigger.own(nil)
            await backupTrigger.drain()
            guard await sync.cancelAndDrain() else { return false }
            // A close is the one reason to stop the step; the next open starts it again (F5.1).
            studyPreparation.collectionEnded(); await studyPreparation.drain()
            studyRefusal = nil
            #if os(macOS)
            // Quit can beat the widget's quiet period. Finish its read/write while the
            // collection is still open, after review and sync work have drained.
            await widgetActivity?.flushPending()
            #endif
            do { try await collection.close() }
            catch {
                // Still open: study must stay reachable.
                await studyPreparation.collectionOpened()
                throw error
            }
            ChangeFanout.shared.unsubscribe(self)
            try await configuration.nativeReviewInput?.closed()
            closed = true; day?.close(); countTimer?.invalidate(); countsTask?.cancel()
            invalidateMedia(); await mediaCloseTask?.value
            state = .unopened; lifecycle = .noCollection
            return true
        } catch { self.error = String(describing: error); return false }
    }
    private func invalidateMedia() {
        mediaRevision &+= 1
        appliedMediaIndex = nil
        mediaLastReadAt = nil
        mediaDelayTask?.cancel()
        mediaRefreshDeferred = nil
        mediaArrivals = ReviewMediaArrivals(); mediaArrivalReview = nil
        let old = resolver; resolver = nil
        // Pages bound to the old media root never serve another session.
        studyWarmup.release()
        let previous = mediaCloseTask
        mediaCloseTask = Task { await previous?.value; await old?.close() }
    }
    // The ordered event consumer and focused media-binding tests share admission.
    func scheduleMediaRefresh(names: [String], generation expected: UInt64, coalescingArrivals: Bool = false) {
        guard expected == generation, !closed, !closing else { return }
        if mediaArrivalReview !== review {
            mediaArrivals = ReviewMediaArrivals(); mediaArrivalReview = review
        }
        if review != nil, !mediaArrivals.insert(names) {
            mediaArrivals = ReviewMediaArrivals(); mediaArrivalReview = nil
            review?.mediaUnavailable()
        }
        mediaRevision &+= 1
        if !coalescingArrivals { requestImmediateMediaRead() }
        guard foreground, !opening else { return }
        guard state == .ready else {
            if case .exclusiveBusy = lifecycle, mediaRefreshDeferred == nil { mediaRefreshDeferred = mediaReadiness }
            return
        }
        // One refresh task owns all subsequent revisions; no task per event.
        if mediaTask == nil, mediaRefreshDeferred == nil { beginMediaRefresh() }
    }
    func mediaResolverForReview() async -> MediaPathResolver? {
        // Sync and maintenance register files with no event: nothing is reused while they run.
        let maintained = mediaMaintenance.work != nil && mediaMaintenance.work != .status
        if let appliedMediaIndex, appliedMediaIndex.revision == mediaRevision,
           appliedMediaIndex.generation == generation, !maintained,
           !sync.jobRunning, appliedMediaIndex.syncJobs == sync.finishedJobs, mediaTask == nil, mediaRefreshDeferred == nil,
           let resolver { return resolver }
        // A read in flight can predate files the running job registered: have it repeated.
        if mediaTask != nil, maintained || sync.jobRunning { mediaRevision &+= 1 }
        await refreshMedia()
        // The read joined here can have started before a sync job ended.
        if let appliedMediaIndex, appliedMediaIndex.syncJobs != sync.finishedJobs { await refreshMedia() }
        return resolver
    }
    private func requestImmediateMediaRead() {
        mediaReadImmediately = true
        mediaDelayTask?.cancel()
    }
    private func refreshMedia(freshOpportunity: Bool = false) async {
        requestImmediateMediaRead()
        // Host retention and foreground resume can be the last opportunity;
        // no later Ready/Available event is promised.
        if freshOpportunity { mediaCollectionReady(allowOpening: true) }
        if mediaTask == nil, mediaRefreshDeferred == nil { beginMediaRefresh() }
        await waitForMediaRefresh()
    }
    /// Joins scheduled work without creating another journal read.
    func waitForMediaRefresh() async {
        await mediaTask?.value
    }
    /// An exclusive phase may refuse a journal read. Its next Ready/Available
    /// is the next opportunity, including when it overtakes the async refusal.
    private func mediaCollectionReady(allowOpening: Bool = false) {
        mediaReadiness &+= 1
        drainDeferredMediaRefresh(allowOpening: allowOpening)
    }
    private func drainDeferredMediaRefresh(allowOpening: Bool = false) {
        guard let deferred = mediaRefreshDeferred, deferred != mediaReadiness,
              foreground, state == .ready, !opening || allowOpening, !closed, !closing else { return }
        mediaRefreshDeferred = nil
        mediaRevision &+= 1
        requestImmediateMediaRead()
        if mediaTask == nil { beginMediaRefresh() }
    }
    private func beginMediaRefresh() {
        let task = Task {
            // A caller that waits keeps skipping the delay until an index is applied, also
            // when an arrival supersedes the read it waits for.
            defer { mediaTask = nil; mediaReadImmediately = false }
            var observed: UInt64
            repeat {
                // A single owner includes the trailing read. Start/preview requests cancel
                // this delay, but do not overlap an index read already in flight.
                if !mediaReadImmediately, let last = mediaLastReadAt {
                    let remaining = 1 - (configuration.clock.uptime() - last)
                    if remaining > 0 {
                        let delay = Task { try await mediaRefreshSleep(.seconds(remaining)) }
                        mediaDelayTask = delay
                        _ = await delay.result
                        mediaDelayTask = nil
                    }
                }
                observed = mediaRevision
                let expected = generation
                let readiness = mediaReadiness
                do {
                    await mediaCloseTask?.value
                    // Recheck on every revision and after the close join: an
                    // exclusive lifecycle can arrive while a read is in flight.
                    if case .exclusiveBusy = lifecycle {
                        mediaRefreshDeferred = readiness
                        break
                    }
                    guard !closed, !closing, foreground else { break }
                    mediaLastReadAt = configuration.clock.uptime()
                    let syncJobs = sync.finishedJobs
                    let snapshot = try await loadMediaIndex()
                    let root = configuration.collectionLocation.directory.appending(path: "collection.media", directoryHint: .isDirectory)
                    guard expected == generation, observed == mediaRevision, !closed, !closing, foreground else { continue }
                    guard Self.acceptsMedia(snapshot, generation: expected, root: root) else {
                        throw BridgeError.unavailable(reason: "Media journal binding differs from the open collection")
                    }
                    let names = await Self.mappedMediaNames(snapshot.names)
                    guard expected == generation, observed == mediaRevision, !closed, !closing, foreground else { continue }
                    if let resolver {
                        await resolver.update(trackedNames: names)
                        guard expected == generation, observed == mediaRevision, !closed, !closing, foreground,
                              self.resolver === resolver else { continue }
                    } else {
                        let bound = try await MediaPathResolver.open(root: root, trackedNames: names)
                        guard expected == generation, observed == mediaRevision, !closed, !closing, foreground else { await bound.close(); continue }
                        resolver = bound
                    }
                    appliedMediaIndex = (observed, expected, syncJobs)
                    mediaReadImmediately = false
                    let arrived = mediaArrivals.take()
                    if let review, mediaArrivalReview === review { review.mediaArrived(arrived) }
                    mediaArrivalReview = nil
                } catch {
                    if expected == generation, !closed, !closing, Self.defersMediaRead(error) {
                        mediaRefreshDeferred = readiness
                        // Consume an opportunity that arrived while this read
                        // was in flight. Otherwise leave the work for an event;
                        // changes or explicit resolver requests cannot spin it.
                        drainDeferredMediaRefresh()
                        if mediaRefreshDeferred == nil { continue }
                        break
                    }
                    if expected == generation, observed == mediaRevision, !closed, !closing {
                        invalidateMedia()
                        self.error = "Couldn’t read the collection media journal. \(error)"
                        review?.mediaUnavailable()
                        break
                    }
                }
            } while observed != mediaRevision && foreground && !closed && !closing
        }
        mediaTask = task
    }
    @concurrent private nonisolated static func mappedMediaNames(_ names: [TrackedMediaName]) async -> [MediaPathResolver.TrackedName] {
        names.map { MediaPathResolver.TrackedName(name: $0.name, caseKey: $0.caseKey) }
    }
    private static func defersMediaRead(_ error: any Error) -> Bool {
        switch error as? BridgeError {
        // Engine's exclusive admission (`lifecycle/state.rs`), rather than
        // arbitrary unavailable errors such as a mismatched journal binding.
        case .unavailable(reason: "one-way sync is running")?: true
        default: false
        }
    }
    static func acceptsMedia(_ snapshot: MediaNameSnapshot, generation: UInt64, root: URL) -> Bool {
        snapshot.generation == generation && snapshot.root.isFileURL &&
            Data(snapshot.root.standardizedFileURL.path.utf8) == Data(root.standardizedFileURL.path.utf8)
    }
    @concurrent private nonisolated static func prepareOpenLocation(_ location: CollectionLocation, providerDirectory: URL) async throws -> CoreBridge.CollectionLocation {
        // Only the app-private destination root is prepared here. Rust preflights
        // the combined import budget before source copy/inspection/backup writes;
        // the real backup writer owns creation of its supplied backup parents.
        try FileManager.default.createDirectory(at: location.directory, withIntermediateDirectories: true)
        return CoreBridge.CollectionLocation(collectionDirectory: location.directory, backupsDirectory: location.backupsDirectory,
            appGroupSnapshot: location.directory.appending(path: "meguri-widget-unavailable.json"), manualTransferDirectory: providerDirectory)
    }
    @concurrent private nonisolated static func exists(_ url: URL) async -> Bool { FileManager.default.fileExists(atPath: url.path) }
    /// Synthetic navigation reads for native UI evidence. No collection is opened,
    /// no SDK is attached, and no timer or artificial wait is added to production.
    /// The hook supplies explicit gates and uses the ordinary collection/view paths.
    @_spi(MeguriTestHooks) public func configureNavigationFixture(
        generation: UInt64,
        tree: @escaping @MainActor () async throws -> CountedDeckTree,
        select: @escaping @MainActor (Int64) async throws -> UInt64,
        deckEmpty: @escaping @MainActor (Int64) async throws -> Bool,
        browse: BrowseModel, noteTypes: NoteTypesModel
    ) {
        loadDeckTree = tree
        saveSelectedDeck = select
        loadFixtureDeckEmptiness = deckEmpty
        browse.sidebarDeckTreeVersion = { [weak self] in self?.deckTreeVersion }
        browseOwner = browse
        noteTypesOwner = noteTypes
        // This explicit synthetic owner has no Core host. Production lifecycle
        // delivery starts opened-maintenance work; its backup refresh would
        // prepare a real empty recovery host and replace the fixture with noFile.
        // Seed only the fixture's read authority, then use ordinary navigation.
        self.generation = generation
        lifecycle = .ready(generation: generation)
        state = .ready
        refreshCounts()
    }

    /// Captures only (`-MeguriSyncRender`): once the collection is open, the
    /// shell shows `fixture`'s synthetic status in place of the real one. The
    /// real coordinator keeps running unseen; nothing is synced or written.
    @_spi(MeguriTestHooks) public func showSyncRenderFixtureForTestHooks(_ fixture: SyncCoordinator) {
        sync = fixture
    }
}

#if DEBUG
/// Categories only: never format an error payload or return an input step name.
enum OpenFailureDiagnostic {
    enum Phase: String, CaseIterable {
        case platformPreparation, eventSubscription, pathPreparation, seedPreparation
        case coreStartOpen, coreResult, postOpenHostSetup
    }

    static func value(phase: Phase, error: any Error, lifecycle: CollectionLifecycle?) -> String {
        let category: String
        var step = "none"
        switch lifecycle {
        case nil: category = "queryFailed"
        case .noCollection: category = "noCollection"
        case .opening: category = "opening"
        case .upgrading: category = "upgrading"
        case .ready: category = "ready"
        case .exclusiveBusy: category = "exclusiveBusy"
        case .failed(let reason):
            switch reason {
            case .open(let failure): category = "failed.open.\(openCategory(failure))"
            case .openStep(let name, _): category = "failed.openStep"; step = stepCategory(name)
            case .replace: category = "failed.replace"
            case .corrupt: category = "failed.corrupt"
            }
        }
        return "phase:\(phase.rawValue);bridge:\(bridgeCategory(error));lifecycle:\(category);step:\(step);reason:\(reasonCategory(error))"
    }

    private static func reasonCategory(_ error: any Error) -> String {
        guard let error = error as? BridgeError else { return "other" }
        guard case .invalidArgument(let message) = error else { return "none" }
        // frozen::error adds this exact prefix to journal.rs's fixed markers.
        // Match the whole message; attached details are never trusted as markers.
        switch message {
        case "review journal: pending_answer_identity_mismatch": return "pending_answer_identity_mismatch"
        case "review journal: pending_answer_identity_mismatch_path": return "pending_answer_identity_mismatch_path"
        case "review journal: pending_answer_identity_mismatch_native": return "pending_answer_identity_mismatch_native"
        case "review journal: pending_answer_identity_mismatch_path_native": return "pending_answer_identity_mismatch_path_native"
        case "review journal: pending_answer_journal_corruption": return "pending_answer_journal_corruption"
        case "review journal: pending_answer_identity_migration_io": return "pending_answer_identity_migration_io"
        default: return message.hasPrefix("review journal: ") ? "review_journal_other" : "review_service_other"
        }
    }

    static func bridgeCategory(_ error: any Error) -> String {
        guard let error = error as? BridgeError else { return "other" }
        switch error {
        case .maintenance: return "maintenance"
        case .exportSourceChanged: return "exportSourceChanged"
        case .exportSourceInvalid: return "exportSourceInvalid"
        case .exportFormatLimit: return "exportFormatLimit"
        case .deckOptionsInvalid: return "deckOptionsInvalid"
        case .stale: return "stale"
        case .staleGeneration: return "staleGeneration"
        case .undoUnavailable: return "undoUnavailable"
        case .notetypeRefused: return "notetypeRefused"
        case .deckRefused: return "deckRefused"
        case .notetypeStructureRefused: return "notetypeStructureRefused"
        case .noteNotFound: return "noteNotFound"
        case .notFound: return "notFound"
        case .insufficientSpace: return "insufficientSpace"
        case .open: return "open"
        case .suspendDeadline: return "suspendDeadline"
        case .schedOpRefused: return "schedOpRefused"
        case .sessionActive: return "sessionActive"
        case .invalidTypeAnswerReplacement: return "invalidTypeAnswerReplacement"
        case .cancelled: return "cancelled"
        case .busy: return "busy"
        case .unavailable: return "unavailable"
        case .unsupported: return "unsupported"
        case .invalidArgument: return "invalidArgument"
        case .internal: return "internal"
        case .mediaCommitPending: return "mediaCommitPending"
        case .commitCompleted: return "commitCompleted"
        case .browse: return "browse"
        case .findReplaceRefused: return "findReplaceRefused"
        }
    }

    private static func openCategory(_ failure: CollectionOpenFailure) -> String {
        switch failure {
        case .openInAnotherProgram: return "openInAnotherProgram"
        case .tooOld: return "tooOld"
        case .tooNew: return "tooNew"
        case .v1Scheduler: return "v1Scheduler"
        case .notACollection: return "notACollection"
        case .upgradeFailed: return "upgradeFailed"
        case .corrupt: return "corrupt"
        case .connectionInit: return "connectionInit"
        case .notFound: return "notFound"
        case .io: return "io"
        }
    }

    private static func stepCategory(_ name: String) -> String {
        // Engine lifecycle's fixed steps and the ports registered by Host::open.
        switch name {
        case "open": return "open"
        case "ownership": return "ownership"
        case "open_evidence": return "open_evidence"
        case "writer": return "writer"
        case "fsrs_policy": return "fsrs_policy"
        case "day_clock": return "day_clock"
        case "derived-store": return "derived-store"
        case "media": return "media"
        case "review-session": return "review-session"
        default: return "other"
        }
    }
}
#endif

private nonisolated struct LaunchCollectionClock: CollectionClock {
    let clock: AppClock
    let zone: TimeZone?
    func nowMilliseconds() -> Int64 { Int64(clock.now().timeIntervalSince1970 * 1_000) }
    func utcOffsetSeconds(atMilliseconds value: Int64) -> Int32 {
        Int32((zone ?? .autoupdatingCurrent).secondsFromGMT(for: Date(timeIntervalSince1970: Double(value) / 1_000)))
    }
    func zoneIdentifier() -> String { (zone ?? .autoupdatingCurrent).identifier }
}

/// The Note Types section's Meguri Sync: whichever coordinator is current
/// (a provider attachment can replace it); a running job's cancellation
/// reaches the coordinator that runs it.
@MainActor private final class NoteTypesCurrentSync: NoteTypesMeguriSync {
    private weak var owner: ReviewCollection?
    private weak var running: SyncCoordinator?
    init(owner: ReviewCollection) { self.owner = owner }
    var noteTypeSyncState: NoteTypeSyncState { owner?.sync.noteTypeSyncState ?? .notSetUp }
    func noteTypeSyncReachable() async -> Bool { await owner?.sync.noteTypeSyncReachable() ?? true }
    func saveNotetypeStructure(_ draft: NotetypeStructureDraft, reachable: Bool,
                               progress: @escaping @MainActor (NoteTypeSyncStage, UInt64, UInt64?) -> Void)
        async throws -> NoteTypeSyncSaveResult {
        guard let sync = owner?.sync else { return .notSaved }
        running = sync
        defer { if running === sync { running = nil } }
        return try await sync.saveNotetypeStructure(draft, reachable: reachable, progress: progress)
    }
    func removeNotetypeStructure(_ request: NotetypeRemoval, reachable: Bool,
                                 progress: @escaping @MainActor (NoteTypeSyncStage, UInt64, UInt64?) -> Void)
        async throws -> NoteTypeSyncSaveResult {
        guard let sync = owner?.sync else { return .notSaved }
        running = sync
        defer { if running === sync { running = nil } }
        return try await sync.removeNotetypeStructure(request, reachable: reachable, progress: progress)
    }
    func cancelNotetypeStructureSave() { running?.cancelNotetypeStructureSave() }
}
