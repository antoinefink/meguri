import CoreBridge
import Foundation
import Observation

/// The Statistics page's model (plan U294; `stats/statistics-page` S3, S4, S7, S10, S11, S12):
/// every value the page shows, written from the core's parts, with no UI. One per window: its
/// deck, period and switches are the window's, and the device keeps the last used (S3.3).
///
/// One refresh is one request for every part (H5, H15); the parts fill the boxes as they arrive
/// by tier, each box from one refresh and only for the scope on screen. Kept results show at
/// once and are replaced in place; a box whose parts have not arrived shows its progress. A
/// period change within the year re-bins with no core call (S3.2). Nothing here waits on the
/// core on the main actor, and nothing writes the collection (S17).
@Observable @MainActor
public final class StatsPageModel {
    // MARK: State

    /// The window's deck, period and switches.
    public private(set) var selection: StatsPageSelection
    /// The deck tree the page knows (the deck list's).
    public private(set) var decks: StatsDeckDirectory = .unknown
    /// A collection is open and ready (S12.1 otherwise).
    public private(set) var collectionOpen = false
    /// The page is on screen: it refreshes, and live refreshes run (S11).
    public private(set) var visible = false

    // MARK: Output

    /// What the page shows in place of its sections, or `.content`.
    public private(set) var state: StatsPageState = .noCollection
    /// Every box's content, always present (a box keeps its place, S8.5). Not observed as a
    /// whole: each box's view observes its own cell (`box(_:)`), so a part, a progress tick or a
    /// switch redraws only the boxes it changes (R2078). `boxesVersion` counts every change.
    @ObservationIgnored public private(set) var boxes: [StatsBoxID: StatsBoxContent] = [:] {
        didSet {
            guard boxes != oldValue else { return }
            for id in StatsBoxID.allCases {
                guard boxes[id] != oldValue[id] else { continue }
                cells[id]?.set(boxes[id], held: offScreen.contains(id))
            }
            boxesVersion &+= 1
            drawHeld()
            boxesWritten?()
        }
    }
    public private(set) var strip: [StatsStripID: StatsStripFigure] = [:]
    /// "<n> cards in <m> decks" with S10.4's status; nil while the count is unknown.
    public private(set) var subtitle: String?
    /// The narrow page's subtitle (N25.6): "<n> cards" with the status, without the deck count, so
    /// it never truncates under the inline title, the folded Duo's included.
    public private(set) var compactSubtitle: String?
    /// S12.6's line under the strip for a filtered deck.
    public private(set) var filteredDeckNote: String?
    /// Each box's selection, carried across a refresh and cleared by a switch or the period (S8.3).
    /// Not observed as a whole either: a hover over one chart redraws that chart alone.
    @ObservationIgnored public private(set) var selections: [StatsBoxID: StatsChartSelection] = [:] {
        didSet {
            for id in StatsBoxID.allCases {
                let selection = selections[id] ?? StatsChartSelection.none
                if let cell = cells[id], cell.selection != selection { cell.selection = selection }
            }
        }
    }
    /// Each box's content and selection, observed on their own.
    @ObservationIgnored private let cells = Dictionary(uniqueKeysWithValues: StatsBoxID.allCases.map { ($0, StatsBoxCell()) })
    /// Counts the changes of any box's content: the page's view hears it after the model's
    /// whole update (its intervals and `filled`), as it heard the dictionary itself, without
    /// reading every box.
    public private(set) var boxesVersion = 0
    /// Runs after each of those changes (`StatsPage`).
    @ObservationIgnored var boxesWritten: (@MainActor () -> Void)?

    /// The narrow page's Activity grid shows every year (Show All Years) rather than its recent
    /// lines; kept per device, never synced or written to the collection (S17). Observed on its
    /// own: only the Activity box reads it.
    public private(set) var activityShowsAllYears = false

    /// Show All Years or Show Less (the coordinator's decision of 2026-11-23, pending the owner's
    /// look): the device keeps the choice for the next page.
    public func setActivityShowsAllYears(_ value: Bool) {
        guard value != activityShowsAllYears else { return }
        activityShowsAllYears = value
        store.saveActivityAllYears(value)
    }

    /// The toolbar's controls respond (S12.1, S12.2 disable them).
    public var controlsEnabled: Bool { state != .noCollection && state != .noCards }

    /// The deck pop-up's rows after All Decks (S3.1).
    public var deckMenu: [StatsDeckDirectory.MenuItem] { decks.menu }

    public func box(_ id: StatsBoxID) -> StatsBoxContent {
        cells[id]?.content ?? skeletonContent(id, phase: .loading(fraction: nil))
    }
    /// What the box's view draws: its content without the request's state (`updating`, `source`),
    /// which no view shows. A refresh that reads the same values again redraws no chart (R2078).
    func drawn(_ id: StatsBoxID) -> StatsBoxContent {
        cells[id]?.drawn ?? skeletonContent(id, phase: .loading(fraction: nil))
    }

    // MARK: Drawing what is off screen

    /// The boxes whose views are built but out of sight. New content reaches a box in sight at
    /// once; one of these waits for its own turn, a box a frame, or until it comes into sight:
    /// a period change or a part never redraws the whole page in one frame (R2078, R2079).
    /// A box with no view is not one of them.
    @ObservationIgnored private var offScreen: Set<StatsBoxID> = []
    /// The page moves under a finger or a wheel: the boxes out of sight wait for it to rest.
    @ObservationIgnored private var scrolls = false
    @ObservationIgnored private var drawing: Task<Void, Never>?

    /// A view of `boxes` came into sight or left it.
    func setNear(_ near: Bool, _ boxes: [StatsBoxID]) {
        if near {
            offScreen.subtract(boxes)
            for id in boxes { cells[id]?.drawHeld() }
        } else {
            offScreen.formUnion(boxes)
        }
    }

    func setScrolls(_ value: Bool) {
        scrolls = value
        drawHeld()
    }

    private func drawHeld() {
        guard drawing == nil, !scrolls, cells.values.contains(where: \.holds) else { return }
        drawing = Task { [weak self] in
            while true {
                try? await Task.sleep(for: Self.drawPause)
                guard let self else { return }
                guard !self.scrolls, let next = StatsBoxID.allCases.first(where: { self.cells[$0]?.holds == true }) else {
                    self.drawing = nil
                    return
                }
                self.cells[next]?.drawHeld()
            }
        }
    }

    /// Between two charts built or redrawn out of sight: long enough for the frame of the last one
    /// and an event to get in.
    static let drawPause = Duration.milliseconds(34)

    public func strip(_ id: StatsStripID) -> StatsStripFigure { strip[id] ?? .loading }
    public func selection(for box: StatsBoxID) -> StatsChartSelection { cells[box]?.selection ?? .none }

    // MARK: Refresh state

    private struct Running {
        enum Stage { case single, allFirst, allSecond }
        let refresh: UInt64
        let scope: StatsPageScope
        let stage: Stage
        var set: StatsPartSet
        var progress: [StatsPart: StatsProgress] = [:]
        var task: Task<Void, Never>?
        var stream: StatsPageStream?
    }

    /// How the last refresh of this visit ended, for S10.4's status.
    private enum Ended { case none, completed, interrupted, failed }

    /// A page-level end of a request (S12.7, S12.8), for the scope it was read for.
    private enum PageEnd { case deckMissing, unavailable }

    @ObservationIgnored private var running: Running?
    @ObservationIgnored private var refreshes: UInt64 = 0
    @ObservationIgnored private var ended: Ended = .none
    @ObservationIgnored private var completedAt: Date?
    @ObservationIgnored private var pageEnd: (scope: StatsPageScope, end: PageEnd)?
    @ObservationIgnored private var live: StatsTimerToken?
    @ObservationIgnored private var justNow: StatsTimerToken?
    @ObservationIgnored private var lastBins: [StatsBoxID: [StatsPeriod]] = [:]
    /// Counts each box's writes, so a box written off the main actor is published only when no
    /// newer write came first.
    @ObservationIgnored private var writes: [StatsBoxID: UInt64] = [:]
    /// The boxes whose latest write runs off the main actor and has not published yet: the
    /// status stays Updating until they show what the request read.
    @ObservationIgnored private var unpublished: Set<StatsBoxID> = []
    /// The presenters of the sets shown, kept while the inputs they were made for hold: a set's
    /// axis, formatters and streaks are made once, not on every part. For the strip, the subtitle
    /// and the page's state, which no box's switch changes: a switch keeps them, so nothing that
    /// reads a switch may come from here (the boxes' presenters are `StatsBoxWriter`'s).
    @ObservationIgnored private var presenters: [StatsRenderKey: StatsPresenter] = [:]
    /// One undecorated presentation per box. A visit's progress and Updating mark can change
    /// without re-binning or formatting the same records (S10.2, S10.5, S19).
    @ObservationIgnored private var rendered: [StatsBoxID: (key: StatsBoxKey, outcome: StatsPresenter.Outcome)] = [:]
    /// Cheap characterization of actual box work on the normal model paths, including work
    /// before appearance. Detached jobs run once even if their publication is superseded.
    @ObservationIgnored private(set) var boxBuilds = 0
    @ObservationIgnored private(set) var synchronousBoxBuilds = 0
    @ObservationIgnored private var inputs: UInt64 = 0
    /// A refresh waits for the device's kept sets of its scope (S10.3 decides on them).
    @ObservationIgnored private var refreshAfterLoad = false
    /// The collection this model was told is open (the kept results are shared by every window).
    @ObservationIgnored private var openedIdentity: String?

    // MARK: Seams

    @ObservationIgnored private let service: any StatsService
    @ObservationIgnored public let kept: StatsKeptResults
    @ObservationIgnored private let store: StatsSelectionStore
    @ObservationIgnored private let timers: any StatsTimers
    @ObservationIgnored private var calendar: Calendar
    @ObservationIgnored private var locale: Locale
    @ObservationIgnored private let followsCalendar: Bool
    @ObservationIgnored private let followsLocale: Bool
    @ObservationIgnored private let notificationCenter: NotificationCenter
    @ObservationIgnored private var preferenceObservers: [NSObjectProtocol] = []
    @ObservationIgnored private let currentFormatting: @MainActor () -> (calendar: Calendar, locale: Locale)
    @ObservationIgnored private var text: StatsText { StatsText(locale: locale) }

    /// S11: a visible page refreshes this long after the last change.
    static let liveDelay = Duration.milliseconds(500)
    /// S10.4: "Updated just now" lasts a minute.
    static let justNowSpan: TimeInterval = 60

    /// - Parameters:
    ///   - selection: the window's restored selection (scene state); nil starts from the
    ///     device's last one (S3.3).
    ///   - kept: the kept results, shared by every window.
    public convenience init(service: any StatsService, kept: StatsKeptResults, store: StatsSelectionStore,
                selection: StatsPageSelection? = nil, timers: any StatsTimers = StatsSystemTimers(),
                calendar: Calendar = .autoupdatingCurrent, locale: Locale = .autoupdatingCurrent) {
        self.init(service: service, kept: kept, store: store, selection: selection, timers: timers,
                  calendar: calendar, locale: locale, notificationCenter: .default,
                  currentFormatting: { (.current, .current) })
    }

    /// Isolated notification and preference sources let tests change formatting without
    /// changing system preferences. Explicit, fixed inputs never follow these sources.
    init(service: any StatsService, kept: StatsKeptResults, store: StatsSelectionStore,
         selection: StatsPageSelection? = nil, timers: any StatsTimers = StatsSystemTimers(),
         calendar: Calendar = .autoupdatingCurrent, locale: Locale = .autoupdatingCurrent,
         notificationCenter: NotificationCenter,
         currentFormatting: @escaping @MainActor () -> (calendar: Calendar, locale: Locale)) {
        self.service = service
        self.kept = kept
        self.store = store
        self.timers = timers
        followsCalendar = calendar == .autoupdatingCurrent
        followsLocale = locale == .autoupdatingCurrent
        let current = currentFormatting()
        self.calendar = followsCalendar ? current.calendar : calendar
        self.locale = followsLocale ? current.locale : locale
        self.notificationCenter = notificationCenter
        self.currentFormatting = currentFormatting
        self.selection = selection ?? store.load()
        activityShowsAllYears = store.loadActivityAllYears()
        rebuild()
        if followsCalendar || followsLocale {
            for name in [NSLocale.currentLocaleDidChangeNotification, .NSSystemTimeZoneDidChange] {
                preferenceObservers.append(notificationCenter.addObserver(forName: name, object: nil, queue: nil) { [weak self] _ in
                    Task { @MainActor [weak self] in self?.formattingChanged() }
                })
            }
        }
    }

    isolated deinit {
        for observer in preferenceObservers { notificationCenter.removeObserver(observer) }
        kept.show(nil, by: ObjectIdentifier(self))
        // A window that goes away without leaving the page still ends its request.
        running?.task?.cancel()
        if let stream = running?.stream { Task.detached { await stream.cancel() } }
    }

    private func formattingChanged() {
        let current = currentFormatting()
        if followsCalendar { calendar = current.calendar }
        if followsLocale { locale = current.locale }
        // Notifications also cover format overrides that keep the same locale identifier.
        // Rebuild every box, including hidden ones, so all pending writes are superseded.
        inputs &+= 1
        presenters = [:]
        rendered = [:]
        rebuild()
    }

    // MARK: Inputs from the shell

    /// A collection is open and ready; `identity` names it, so kept results never cross
    /// collections (S10.2).
    public func collectionOpened(identity: String) {
        let changed = !collectionOpen || kept.collection != identity
        // Another collection in place of the open one: its deck tree is not this one's.
        if collectionOpen, openedIdentity != identity { forgetDecks() }
        if openedIdentity != identity {
            rendered = [:]
            presenters = [:]
        }
        openedIdentity = identity
        collectionOpen = true
        kept.open(collection: identity)
        kept.show(selection.scope, by: ObjectIdentifier(self))
        guard changed else { return }
        cancelRunning()
        pageEnd = nil
        ended = .none
        completedAt = nil
        prepareKept()
        rebuild()
        if visible { refresh() }
    }

    /// No collection is open (the welcome screen, an opening, a failed open): S12.1.
    public func collectionClosed() {
        cancelRunning()
        live?.cancel()
        live = nil
        collectionOpen = false
        openedIdentity = nil
        kept.show(nil, by: ObjectIdentifier(self))
        kept.close()
        rendered = [:]
        presenters = [:]
        // The next collection's tree is read when it opens; until then no deck is known, so the
        // pop-up never offers the closed collection's decks (the page shows S12.1 meanwhile).
        forgetDecks()
        rebuild()
    }

    private func forgetDecks() {
        guard decks != .unknown else { return }
        decks = .unknown
        inputs &+= 1
    }

    /// The deck list's tree with its counts (C5), each time it is read.
    public func decksChanged(_ nodes: [CountedDeckNode]) {
        let next = StatsDeckDirectory(nodes: nodes)
        guard next != decks else { return }
        decks = next
        inputs &+= 1
        // A deck restored (an undo, a sync) is shown again.
        if let pageEnd, pageEnd.end == .deckMissing, case let .deck(id) = pageEnd.scope, next.deck(id) != nil {
            self.pageEnd = nil
            if visible, pageEnd.scope == selection.scope { refresh() }
        }
        rebuild()
    }

    /// The page appears: every open refreshes (R1294, S11).
    public func appear() {
        visible = true
        prepareKept()
        refresh()
    }

    /// The page is left: its request is cancelled (H16) and what it showed is kept.
    public func disappear() {
        visible = false
        live?.cancel()
        live = nil
        if running != nil {
            cancelRunning()
            ended = .interrupted
        }
        kept.persist(selection.scope)
        rebuild()
    }

    /// G10's staleness: a visible page refreshes half a second after the last one (S11); a
    /// hidden page refreshes when it appears. `CollectionReplaced` drops the kept results.
    public func receive(_ staleness: StatsStaleness) {
        if staleness == .collectionReplaced {
            cancelRunning()
            kept.collectionReplaced()
            rendered = [:]
            presenters = [:]
            pageEnd = nil
            ended = .none
            completedAt = nil
            rebuild()
        }
        guard visible, collectionOpen else { return }
        live?.cancel()
        live = timers.schedule(after: Self.liveDelay) { [weak self] in
            self?.live = nil
            self?.refresh()
        }
    }

    /// A memory warning: the core's caches go (G9.5, H14.4) through `StatsCacheSignals`; the
    /// model keeps only the shown scope's kept sets in memory.
    public func memoryWarning() {
        kept.trim()
        // The presenters hold their sets; the next rebuild makes the shown ones again.
        presenters = [:]
        rendered = [:]
    }

    // MARK: Controls

    /// The deck pop-up, a By Deck row or a way in from a deck (S3.1, S13): the period stays.
    public func selectDeck(_ id: Int64?) {
        guard id != selection.deck else { return }
        cancelRunning()
        selection.deck = id
        store.save(selection)
        if collectionOpen { kept.show(selection.scope, by: ObjectIdentifier(self)) }
        inputs &+= 1
        selections = [:]
        lastBins = [:]
        pageEnd = nil
        ended = .none
        completedAt = nil
        prepareKept()
        rebuild()
        if visible { refresh() }
    }

    /// S3.2: a change among 1M to 1Y re-bins what is there; a change to or from All is a new
    /// refresh (S10.5).
    public func selectPeriod(_ period: StatsPagePeriod) {
        let previous = selection.period
        guard period != previous else { return }
        selection.period = period
        store.save(selection)
        inputs &+= 1
        // Activity keeps a pinned day while it is still drawn (its view lets go of one the new
        // window leaves out); every other box's selection goes (S8.3).
        selections = selections.filter { $0.key == .activity }
        if period.needsNewRequest(after: previous) {
            cancelRunning()
            rebuild()
            if visible { refresh() }
        } else {
            rebuild()
        }
    }

    public func setReviewsMode(_ mode: StatsReviewsMode) {
        guard mode != selection.reviewsMode else { return }
        selection.reviewsMode = mode
        switched(.reviewsOverTime)
    }

    public func setReviewsMeasure(_ measure: StatsReviewsMeasure) {
        guard measure != selection.reviewsMeasure else { return }
        selection.reviewsMeasure = measure
        switched(.reviewsOverTime)
    }

    public func setRetentionKind(_ kind: StatsRetentionKind) {
        guard kind != selection.retentionKind else { return }
        selection.retentionKind = kind
        switched(.retention)
    }

    private func switched(_ box: StatsBoxID) {
        store.save(selection)
        // Not `inputs`: the switch is part of its own box's key (`StatsBoxKey`), so the other
        // boxes keep their presentation (S19).
        selections[box] = nil
        rebuild()
    }

    /// The page started to scroll: a hovered bar is let go (R2078), a pinned one stays.
    public func endHover() {
        let next = selections.filter(\.value.pinned)
        if next != selections { selections = next }
    }

    /// The box's selection, from the chart (pointer, touch, keys).
    public func select(_ selection: StatsChartSelection, in box: StatsBoxID) {
        selections[box] = selection == .none ? nil : selection
    }

    /// A click outside every chart: no box keeps a pinned bar (S8.3).
    /// Whether any box has a pinned selection (Esc on the page clears it, S8.3).
    public var hasPin: Bool { selections.values.contains { $0.pinned } }

    public func unpinAll() {
        let next = selections.filter { !$0.value.pinned }
        if next != selections { selections = next }
    }

    // MARK: Refresh

    /// Starts a refresh of the scope and period on screen, cancelling the one before (H16).
    public func refresh() {
        guard collectionOpen, visible else { return }
        live?.cancel()
        live = nil
        let scope = selection.scope
        if decks.isMissing(scope) {
            cancelRunning()
            rebuild()
            return
        }
        cancelRunning()
        // S10.3 decides on what is kept: wait for the device's sets of the scope.
        if kept.isLoading(scope) {
            refreshAfterLoad = true
            return
        }
        refreshAfterLoad = false
        // S10.3: All with nothing kept reads the last year first, then all history.
        if selection.period == .all, !kept.hasComplete(scope, .allHistory), !kept.hasComplete(scope, .last12Months) {
            start(scope: scope, period: .oneYear, stage: .allFirst)
        } else {
            start(scope: scope, period: selection.period, stage: .single)
        }
    }

    private func start(scope: StatsPageScope, period: StatsPagePeriod, stage: Running.Stage) {
        refreshes += 1
        let refresh = refreshes
        let request = StatsPageRequest(scope: scope, period: period, parts: StatsPart.allCases, refresh: refresh)
        running = Running(refresh: refresh, scope: scope, stage: stage,
                          set: StatsPartSet(scope: scope, history: period.history, refresh: refresh))
        let service = service
        running?.task = Task { [weak self] in
            let stream: StatsPageStream
            do throws(BridgeError) {
                stream = try await service.page(request)
            } catch {
                self?.finish(refresh, .failed(error))
                return
            }
            guard self?.running?.refresh == refresh else {
                await stream.cancel()
                return
            }
            self?.running?.stream = stream
            var ended = false
            for await message in stream {
                // Held only for one message: a window that goes away is not kept by its request.
                guard let model = self, model.running?.refresh == refresh else { break }
                switch message {
                case let .part(result): model.received(result, refresh: refresh)
                case let .progress(part, progress): model.progressed(part, progress, refresh: refresh)
                case let .end(end):
                    ended = true
                    model.finish(refresh, end)
                }
            }
            // A stream left before its end (the window went away) cancels its request.
            if !ended { await stream.cancel() }
        }
        // Off the main actor: a refresh starts while the page may be scrolling, and a change of
        // the user's has already written its boxes in its own frame (S19).
        rebuild(offMain: true)
    }

    private func cancelRunning() {
        guard let running else { return }
        self.running = nil
        running.task?.cancel()
        if let stream = running.stream { Task { await stream.cancel() } }
    }

    private func received(_ result: StatsPartResult, refresh: UInt64) {
        guard var current = running, current.refresh == refresh else { return }
        guard current.set.receive(result) else { return }
        current.progress[result.part] = nil
        running = current
        kept.keep(current.set)
        // A part returned: the scope reads again (a repaired row, a restored deck).
        if pageEnd?.scope == current.scope { pageEnd = nil }
        rebuild(after: result.part, offMain: true)
    }

    private func progressed(_ part: StatsPart, _ progress: StatsProgress, refresh: UInt64) {
        guard running?.refresh == refresh, running?.set.parts[part] == nil else { return }
        running?.progress[part] = progress
        updateLoadingPhases()
    }

    private func finish(_ refresh: UInt64, _ end: StatsPageEnd) {
        guard let current = running, current.refresh == refresh else { return }
        running = nil
        var set = current.set
        switch end {
        case .complete:
            set.complete = true
            if pageEnd?.scope == current.scope { pageEnd = nil }
            kept.keep(set)
            kept.persist(current.scope)
            if current.stage == .allFirst, selection.period == .all, selection.scope == current.scope, visible {
                start(scope: current.scope, period: .all, stage: .allSecond)
                return
            }
            ended = .completed
            completedAt = timers.now()
            justNow?.cancel()
            justNow = timers.schedule(after: .seconds(Self.justNowSpan)) { [weak self] in
                self?.justNow = nil
                // Only the status line changes: no box is written again.
                self?.updateSubtitles()
            }
        case .contextChanged:
            // The parts that returned hold for their context; the page reads again (G10).
            kept.keep(set)
            kept.persist(current.scope)
            ended = .interrupted
            rebuild(offMain: true)
            if live == nil, visible { self.refresh() }
            return
        case .cancelled:
            ended = .interrupted
        case .scopeError(.unknownDeck):
            pageEnd = (current.scope, .deckMissing)
            ended = .failed
        case .scopeError(.search), .unreadableRow:
            pageEnd = (current.scope, .unavailable)
            ended = .failed
        case .failed:
            kept.keep(set)
            ended = .failed
        }
        // The request's end: a set complete now may change every box's phase, written off the
        // main actor as the parts were.
        rebuild(offMain: true)
    }

    private func prepareKept() {
        guard collectionOpen else { return }
        kept.prepare(selection.scope) { [weak self] in
            guard let self else { return }
            self.rebuild()
            if self.refreshAfterLoad, self.visible, !self.kept.isLoading(self.selection.scope) { self.refresh() }
        }
    }

    // MARK: Building the content

    /// The newest set of the scope that has `parts`, preferring one complete for the period.
    private func chosenSet(_ parts: [StatsPart]) -> StatsPartSet? {
        let usable = kept.sets(for: selection.scope).filter { $0.has(parts) }
        return usable.first { isComplete($0, parts) } ?? usable.first
    }

    /// A `last12Months` set is partial on All's axis for the parts that depend on the window.
    private func isComplete(_ set: StatsPartSet, _ parts: [StatsPart]) -> Bool {
        selection.period != .all || set.history == .allHistory || !parts.contains(where: \.dependsOnWindow)
    }

    /// The newest set of the scope with data for `part`: a box's extra value (Retrievability's
    /// desired retention, Reviews' streak) when its own set lacks it.
    private func extra(_ part: StatsPart) -> StatsPartSet? {
        kept.sets(for: selection.scope).first { $0.value(part) != nil }
    }

    /// Both presenter and box caches use the same source versions and model inputs.
    private func presentation(_ set: StatsPartSet) -> (key: StatsRenderKey, extras: [StatsPartSet]) {
        let extras = [StatsPart.retentionByDay, .activityDays].compactMap { set.value($0) == nil ? extra($0) : nil }
        return (StatsRenderKey(set: StatsSetVersion(set), inputs: inputs, extras: extras.map(StatsSetVersion.init)), extras)
    }

    private func presenter(_ set: StatsPartSet) -> StatsPresenter? {
        let (key, extras) = presentation(set)
        if let cached = presenters[key] { return cached }
        let made = StatsPresenter(set: set, period: selection.period, selection: selection, decks: decks, calendar: calendar,
                                  locale: locale, extras: extras)
        if presenters.count > 24 { presenters = [:] }
        presenters[key] = made
        return made
    }

    /// The progress the running request reports for the parts of a box it has not returned.
    private func fraction(_ parts: [StatsPart]) -> Double? {
        guard let running else { return nil }
        let waiting = parts.filter { running.set.parts[$0] == nil }
        var fractions: [Double] = []
        for part in waiting {
            switch running.progress[part] {
            case let .fraction(value)?: fractions.append(min(max(value, 0), 1))
            case .indeterminate?: return nil
            case nil: continue
            }
        }
        return fractions.min()
    }

    private func skeletonContent(_ id: StatsBoxID, phase: StatsBoxPhase) -> StatsBoxContent {
        let kit = StatsSeriesKit(text: text)
        var content = StatsBoxContent(phase: phase, data: kit.skeleton(id, selection: selection),
                                      figures: kit.skeletonFigures(id, selection: selection))
        if id == .activity, phase != .ready, let span = activitySpan() { content.detail = .activitySpan(span) }
        return content
    }

    /// Activity's span from a header's oldest review (H9) before `activity_days` returns, or
    /// after it failed, so the grid keeps its final size (S10.3, S8.5): the running request's
    /// header, else the newest kept one of the scope.
    private func activitySpan() -> StatsActivitySpan? {
        let running = running.flatMap { $0.scope == selection.scope ? $0.set.header : nil }
        guard let header = running ?? kept.sets(for: selection.scope).lazy.compactMap(\.header).first,
              case let .day(oldest) = header.oldestDay else { return nil }
        return StatsActivitySpan(firstDay: selection.period.activityFirstDay(oldest: oldest),
                                 days: StatsDays(context: header.context, calendar: calendar))
    }

    /// What a box shows: decided on the main actor where that is cheap (its progress, a failed
    /// part, the skeleton), or a job that writes its values from a set, which can run off it.
    private enum Plan {
        case done(StatsBoxContent)
        case job(StatsBoxJob)
    }

    private func plan(_ id: StatsBoxID) -> Plan {
        let parts = id.parts(reviewsMode: selection.reviewsMode)
        guard collectionOpen, let set = chosenSet(parts), let header = set.header else {
            // Nothing for this box yet: its progress while a request runs, else S12.8's line
            // after a request that failed.
            let phase: StatsBoxPhase = running == nil && ended == .failed ? .failed : .loading(fraction: fraction(parts))
            return .done(skeletonContent(id, phase: phase))
        }
        let updating = running.map { $0.set.id != set.id } ?? false
        if parts.contains(where: { if case .failed = set.parts[$0] { true } else { false } }) {
            var failed = skeletonContent(id, phase: .failed)
            failed.updating = updating
            failed.source = StatsBoxSource(scope: set.scope, context: header.context, browseScope: header.browseScope)
            return .done(failed)
        }
        var unavailable = skeletonContent(id, phase: unfinished(parts))
        unavailable.updating = updating
        let (key, extras) = presentation(set)
        return .job(StatsBoxJob(id: id, key: StatsBoxKey(id, render: key, selection: selection), set: set, extras: extras, period: selection.period, selection: selection, decks: decks,
                                calendar: calendar, locale: locale, complete: isComplete(set, parts),
                                unfinished: unfinished(parts), updating: updating, unavailable: unavailable))
    }

    /// A box whose value is not complete yet: its progress while a request runs, S12.8's line
    /// once the request that would complete it has failed (the partial values stay in `data`).
    private func unfinished(_ parts: [StatsPart]) -> StatsBoxPhase {
        running == nil && ended == .failed ? .failed : .loading(fraction: fraction(parts))
    }

    private func stripFigure(_ id: StatsStripID) -> StatsStripFigure {
        guard collectionOpen else { return .loading }
        if id == .remainingToday {
            // The deck list's counts are the app's; tomorrow's count comes with Reviews Due.
            if let figure = chosenSet([.futureDue]).flatMap(presenter)?.strip(id) { return figure }
            guard let remaining = decks.remaining(selection.scope) else { return .loading }
            let shown = remaining > 0 ? StatsChartFormat(locale: locale, calendar: calendar, now: timers.now()).count(Double(remaining))
                : text.none
            return StatsStripFigure(value: shown, unit: nil, detail: nil, loading: false, spoken: shown)
        }
        guard let set = chosenSet(id.parts) else { return .loading }
        if case .failed = set.parts[id.parts[0]] {
            return StatsStripFigure(value: text.noValue, unit: nil, detail: nil, loading: false, spoken: text.noValue)
        }
        return presenter(set)?.strip(id) ?? .loading
    }

    /// Writes every value from the sets, the period, the switches and the decks; after a part,
    /// only the boxes and figures that read it (their "updating" mark aside, which a part never
    /// changes for another box).
    ///
    /// With `offMain` (the core's parts and ends, which arrive while the page may be scrolling),
    /// the boxes' values are written off the main actor and published together once written: a
    /// box keeps what it shows until then (S10.2), and the main actor only decides and applies
    /// (R2078; 2026-11-24, scrolling while the page reads). The user's own changes (a switch, the
    /// period) write at once, in the frame they cause (S19).
    private func rebuild(after part: StatsPart? = nil, offMain: Bool = false) {
        let scope = selection.scope
        let nextState = pageState(scope)
        if nextState != state { state = nextState }
        let note: String? = {
            guard case let .deck(id) = scope, decks.deck(id)?.filtered == true else { return nil }
            return text.filteredDeckNote
        }()
        if note != filteredDeckNote { filteredDeckNote = note }
        var next = boxes
        var jobs: [StatsBoxJob] = []
        var writer = StatsBoxWriter()
        // Activity while it is not ready: each part's header sizes its grid (S10.3), so a span
        // kept from an earlier header follows the running request's.
        for id in StatsBoxID.allCases where part.map({ id.reads($0, reviewsMode: selection.reviewsMode) }) ?? true
            || (id == .activity && boxes[id]?.phase != .ready) {
            // Any newer write of the box supersedes a job still running for it.
            writes[id, default: 0] &+= 1
            switch plan(id) {
            case let .done(content):
                unpublished.remove(id)
                next[id] = content
                carrySelection(id, to: content)
            case let .job(job):
                let outcome: StatsPresenter.Outcome
                if let cached = rendered[id], cached.key == job.key {
                    outcome = cached.outcome
                } else if offMain {
                    unpublished.insert(id)
                    jobs.append(job)
                    continue
                } else {
                    boxBuilds += 1
                    synchronousBoxBuilds += 1
                    outcome = writer.write(job)
                    rendered[id] = (job.key, outcome)
                }
                unpublished.remove(id)
                let content = job.finish(outcome)
                next[id] = content
                carrySelection(id, to: content)
            }
        }
        if next != boxes { boxes = next }
        if !jobs.isEmpty { write(jobs) }
        var figures = strip
        for id in StatsStripID.allCases where part.map({ id.parts.contains($0) || $0 == .futureDue }) ?? true {
            figures[id] = stripFigure(id)
        }
        if figures != strip { strip = figures }
        updateSubtitles()
    }

    /// Writes the jobs' boxes off the main actor, then publishes those no newer write superseded.
    private func write(_ jobs: [StatsBoxJob]) {
        let stamps = Dictionary(uniqueKeysWithValues: jobs.map { ($0.id, writes[$0.id, default: 0]) })
        boxBuilds += jobs.count
        Task.detached(priority: .userInitiated) { [weak self] in
            var writer = StatsBoxWriter()
            var written: [(StatsBoxJob, StatsPresenter.Outcome)] = []
            for job in jobs { written.append((job, writer.write(job))) }
            await self?.publish(written, stamps: stamps)
        }
    }

    private func publish(_ written: [(StatsBoxJob, StatsPresenter.Outcome)], stamps: [StatsBoxID: UInt64]) {
        var next = boxes
        for (job, outcome) in written where writes[job.id, default: 0] == stamps[job.id] {
            let id = job.id
            unpublished.remove(id)
            rendered[id] = (job.key, outcome)
            var content = job.finish(outcome)
            // Progress that arrived while the box was written stays: a loading box never goes
            // back to the fraction it had when the write began.
            if case .loading = content.phase, case let .loading(shown)? = boxes[id]?.phase {
                content.phase = .loading(fraction: shown)
            }
            next[id] = content
            carrySelection(id, to: content)
        }
        if next != boxes { boxes = next }
        // The subtitle's status reads what the boxes show (S10.4's "Updating…").
        updateSubtitles()
    }

    private func updateSubtitles() {
        let line = subtitleText()
        if line != subtitle { subtitle = line }
        let short = subtitleText(compact: true)
        if short != compactSubtitle { compactSubtitle = short }
    }

    private func carrySelection(_ id: StatsBoxID, to content: StatsBoxContent) {
        guard content.phase == .ready else { return }
        let bins = content.data.bins
        if let selection = selections[id] {
            let carried = selection.carried(from: lastBins[id] ?? [], to: bins)
            let next: StatsChartSelection? = carried == .none ? nil : carried
            if next != selection { selections[id] = next }
        }
        lastBins[id] = bins
    }

    /// Progress alone moves only the boxes that are loading.
    private func updateLoadingPhases() {
        var next = boxes
        for (id, content) in boxes {
            guard case .loading = content.phase else { continue }
            var changed = content
            changed.phase = .loading(fraction: fraction(id.parts(reviewsMode: selection.reviewsMode)))
            next[id] = changed
        }
        if next != boxes { boxes = next }
        var figures = strip
        for id in StatsStripID.allCases where strip[id]?.loading != false { figures[id] = stripFigure(id) }
        if figures != strip { strip = figures }
    }

    private func pageState(_ scope: StatsPageScope) -> StatsPageState {
        guard collectionOpen else { return .noCollection }
        if decks.isMissing(scope) { return .deckMissing }
        if let pageEnd, pageEnd.scope == scope {
            return pageEnd.end == .deckMissing ? .deckMissing : .unavailable
        }
        if scope == .allDecks, let set = chosenSet([.cardCounts]), presenter(set)?.cardTotal == 0 { return .noCards }
        return .content
    }

    // MARK: Subtitle (S3.1, S10.4)

    private func subtitleText(compact: Bool = false) -> String? {
        guard collectionOpen, let set = chosenSet([.cardCounts]), let presenter = presenter(set),
              let cards = presenter.cardTotal, let decks = decks.deckCount(selection.scope) else { return nil }
        let format = StatsChartFormat(locale: locale, calendar: calendar, now: timers.now())
        let line = compact
            ? text.cards(cards, format.count(Double(cards)))
            : text.cardsInDecks(cards, format.count(Double(cards)), decks, format.count(Double(decks)))
        guard let status = statusText(format) else { return line }
        return text.withStatus(line, status)
    }

    private func statusText(_ format: StatsChartFormat) -> String? {
        let shown = StatsBoxID.allCases.compactMap { boxes[$0]?.source }
        if running != nil || !unpublished.isEmpty, !shown.isEmpty { return text.updating }
        // Nothing shown yet and the read boxes still being written: no status until they publish.
        if !unpublished.isEmpty { return nil }
        if ended == .completed, let completedAt, timers.now().timeIntervalSince(completedAt) < Self.justNowSpan {
            return text.updatedJustNow
        }
        if ended == .interrupted || ended == .failed {
            // The shown numbers are kept ones: the time they were read.
            let readAt = shown.map { Date(timeIntervalSince1970: TimeInterval($0.context.nowMilliseconds) / 1_000) }.min()
            guard let readAt else { return nil }
            let now = timers.now()
            let written = calendar.isDate(readAt, inSameDayAs: now)
                ? readAt.formatted(Date.FormatStyle(date: .omitted, time: .shortened, locale: locale, calendar: calendar,
                                                    timeZone: calendar.timeZone))
                : format.shortDate(readAt)
            return text.updated(written)
        }
        return nil
    }
}

/// One box's content and selection (`StatsPageModel.box(_:)`, `selection(for:)`): its own
/// observable, so the view that reads one box is redrawn only when that box changes.
@Observable @MainActor
final class StatsBoxCell {
    /// nil until the model writes the box.
    private(set) var content: StatsBoxContent?
    /// `content` without the request's state, set only when that changes.
    private(set) var drawn: StatsBoxContent?
    var selection = StatsChartSelection.none
    /// `drawn` is behind `content` until the box's turn or its coming into sight.
    @ObservationIgnored private(set) var holds = false

    func set(_ new: StatsBoxContent?, held: Bool) {
        if content != new { content = new }
        if held, drawn != nil {
            holds = Self.shown(new) != drawn
        } else {
            draw()
        }
    }

    func drawHeld() {
        if holds { draw() }
    }

    private func draw() {
        holds = false
        let shown = Self.shown(content)
        if shown != drawn { drawn = shown }
    }

    private static func shown(_ content: StatsBoxContent?) -> StatsBoxContent? {
        var shown = content
        shown?.updating = false
        shown?.source = nil
        return shown
    }
}

extension StatsBoxContent {
    var isLoading: Bool {
        if case .loading = phase { return true }
        return false
    }
}

/// One box's values to write from a set (`StatsPresenter.box`), with what the main actor decided
/// about it: Sendable, so the page model can write it off the main actor while the page scrolls.
nonisolated struct StatsBoxJob: Sendable {
    let id: StatsBoxID
    let key: StatsBoxKey
    let set: StatsPartSet
    let extras: [StatsPartSet]
    let period: StatsPagePeriod
    let selection: StatsPageSelection
    let decks: StatsDeckDirectory
    let calendar: Calendar
    let locale: Locale
    /// The set holds the box's values for the period (not All's first year alone, S10.3).
    let complete: Bool
    /// The phase of a box whose values are not complete yet.
    let unfinished: StatsBoxPhase
    let updating: Bool
    /// What the box shows when the set has no value for the period yet.
    let unavailable: StatsBoxContent

    func presenter() -> StatsPresenter? {
        StatsPresenter(set: set, period: period, selection: selection, decks: decks, calendar: calendar,
                       locale: locale, extras: extras)
    }

    /// Apply the current request's state even when its values were already presented.
    func finish(_ outcome: StatsPresenter.Outcome) -> StatsBoxContent {
        switch outcome {
        case .unavailable:
            return unavailable
        case var .content(content):
            if !complete {
                // Partial (S10.3's first refresh of All): the values stay in `data`, the box
                // shows its progress, never the year as all history.
                content.phase = unfinished
            }
            content.updating = updating
            return content
        }
    }
}

/// Stable across copies of a set, different after any accepted part, including a replacement
/// of a part with the same count and context. These keys never go into the public/cache format.
nonisolated struct StatsSetVersion: Hashable, Sendable {
    let id: UUID
    let revision: UInt64

    init(_ set: StatsPartSet) {
        id = set.presentationID
        revision = set.revision
    }
}

nonisolated struct StatsRenderKey: Hashable, Sendable {
    let set: StatsSetVersion
    let inputs: UInt64
    let extras: [StatsSetVersion]
}

/// What one box's values depend on: the set and the model's inputs, and for a box with switches
/// its own switches alone.
nonisolated struct StatsBoxKey: Hashable, Sendable {
    let render: StatsRenderKey
    let reviewsMode: StatsReviewsMode?
    let reviewsMeasure: StatsReviewsMeasure?
    let retentionKind: StatsRetentionKind?

    init(_ id: StatsBoxID, render: StatsRenderKey, selection: StatsPageSelection) {
        self.render = render
        reviewsMode = id == .reviewsOverTime ? selection.reviewsMode : nil
        reviewsMeasure = id == .reviewsOverTime ? selection.reviewsMeasure : nil
        retentionKind = id == .retention ? selection.retentionKind : nil
    }
}

/// Writes the boxes of one rebuild: those of one set share a presenter, so its axis, streaks and
/// formatters are made once rather than for every box. Every job of a rebuild has the same
/// selection, so the set's key alone tells their presenters apart.
nonisolated struct StatsBoxWriter {
    private var presenters: [StatsRenderKey: StatsPresenter] = [:]

    mutating func write(_ job: StatsBoxJob) -> StatsPresenter.Outcome {
        if let made = presenters[job.key.render] { return made.box(job.id) }
        guard let made = job.presenter() else { return .unavailable }
        presenters[job.key.render] = made
        return made.box(job.id)
    }
}
