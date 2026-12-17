import CardRendering
import CoreBridge
import Foundation
import Observation

/// One Deck Preview window (`package/deck-preview`, native-interface-contract
/// N33): a deck package opened from Finder, the Dock or Files, read once into
/// memory and shown read-only as Browse shows a collection. The window's
/// Import hands its inspected session to the deck package sheet, so the file
/// is never read twice.
@Observable @MainActor
public final class DeckPreviewModel: Identifiable {
    public enum Phase: Equatable {
        /// The file is being copied and read. Its view waits half a second
        /// before it says so (N27's rule that nothing flashes).
        case reading
        case failed(DeckImportRefusal)
        case ready
    }

    /// What the sidebar selects (D3).
    public enum Scope: Hashable, Sendable {
        case overview, all, notInCollection
        case deck(Int64), notetype(Int64), tag(String)
    }

    public let id = UUID()
    public let fileName: String
    public private(set) var phase: Phase = .reading
    /// The reading message shows only once the read takes long (half a second).
    public private(set) var readingVisible = false
    public private(set) var facts: DeckImportFacts?
    public private(set) var overview: DeckPreviewOverview?

    public var scope: Scope = .overview {
        didSet {
            guard scope != oldValue else { return }
            updateCardVisibility()
            if scope == .overview {
                // A search still running or waiting lands nothing on the overview.
                searching?.cancel()
                searchRevision &+= 1
            }
            search()
        }
    }
    /// Cards or Notes, as Browse's control.
    public var notesMode = false {
        didSet { if notesMode != oldValue { search() } }
    }
    /// Typing waits a moment before it searches, so each keystroke on a
    /// large deck does not run a search of its own.
    public var searchText = "" {
        didSet { if searchText != oldValue { search(after: .milliseconds(120)) } }
    }
    public private(set) var rows: [DeckPreviewRow] = []
    /// Raised with each new set of rows, so a table reloads without comparing them.
    public private(set) var rowsRevision: UInt64 = 0
    /// A search answered at least once for the current scope.
    public private(set) var searched = false
    /// The table's one selected row.
    public var selection: Int64? {
        didSet { if selection != oldValue { showSelection() } }
    }
    public private(set) var note: DeckPreviewNote?
    /// The card the pane shows: the selection, or one of its note's other cards.
    public private(set) var shownCard: Int64?
    /// The selected card as review draws it.
    public let card = BrowseCardPreview()
    /// The trailing pane, which the window's toolbar toggles.
    public var showsPreviewPane = true {
        didSet {
            guard showsPreviewPane != oldValue else { return }
            updateCardVisibility()
        }
    }

    /// Import can open its sheet: the preview is read, the collection takes
    /// imports, and no other sheet or import flow holds the app (K4).
    public var canImport: Bool {
        guard phase == .ready, session != nil, let owner else { return false }
        return owner.state == .ready && owner.acceptsImports && !owner.deckImport.active && !owner.intake.importOpen
            && owner.navigation.sheet == nil
    }

    @ObservationIgnored private let url: URL
    @ObservationIgnored private weak var owner: ReviewCollection?
    @ObservationIgnored private let importService: any DeckPackageImportService
    @ObservationIgnored private let previewService: any DeckPreviewService
    @ObservationIgnored private var release: (@MainActor () -> Void)?
    @ObservationIgnored private(set) var session: DeckImportSession?
    @ObservationIgnored private var reader: (any DeckPreviewReading)?
    @ObservationIgnored private var opening: Task<Void, Never>?
    @ObservationIgnored private var previewOpening: DeckImportTask<DeckPreviewOpened>?
    @ObservationIgnored private var inspection: DeckImportTask<DeckImportSession>?
    @ObservationIgnored private var searching: Task<Void, Never>?
    @ObservationIgnored private var noteRead: Task<Void, Never>?
    @ObservationIgnored private var searchRevision: UInt64 = 0
    @ObservationIgnored private var resolver: MediaPathResolver?
    @ObservationIgnored private var closed = false
    /// D5: whether the card is in sight; the overview comes first.
    @ObservationIgnored private var cardInSight = false
    /// Renders still running, which closing waits for (D7).
    @ObservationIgnored private var rendering = 0
    @ObservationIgnored private var renderWaiters: [CheckedContinuation<Void, Never>] = []
    /// Called once the window should close after an import; the flag asks
    /// for the main window to come forward.
    @ObservationIgnored public var onClose: (@MainActor (_ showMain: Bool) -> Void)?

    init(url: URL, owner: ReviewCollection, importService: any DeckPackageImportService,
         previewService: any DeckPreviewService, release: (@MainActor () -> Void)?) {
        self.url = url
        fileName = url.lastPathComponent
        self.owner = owner
        self.importService = importService
        self.previewService = previewService
        self.release = release
        // A package's own scripts never start sound without the person (D5).
        card.requiresTapForPlay = true
        card.render = { [weak self] id in
            guard let self, !closed, let reader else { throw BridgeError.unavailable(reason: "The preview is closed") }
            rendering += 1
            defer {
                rendering -= 1
                if rendering == 0 {
                    let waiting = renderWaiters
                    renderWaiters = []
                    for waiter in waiting { waiter.resume() }
                }
            }
            #if os(macOS)
            let platform: CardRenderPlatform = .mac
            #else
            let platform: CardRenderPlatform = .ios
            #endif
            let rendered = try await reader.render(card: id, platform: platform)
            return CardPayload(rendered, audioPolicy: CardAudioPolicy(autoplay: false, interrupt: true, replayQuestion: false))
        }
        card.resolver = { [weak self] in await self?.mediaResolver() }
    }

    // MARK: Opening (D1)

    func open() {
        opening = Task {
            let reveal = Task {
                try? await Task.sleep(for: .milliseconds(500))
                if !Task.isCancelled, phase == .reading { readingVisible = true }
            }
            defer { reveal.cancel() }
            do {
                let inspection = importService.inspect(file: url)
                self.inspection = inspection
                let session = try await inspection.value()
                self.inspection = nil
                // The staging copy exists: the intake's hold on the file ends (K3).
                endRelease()
                guard !closed else { await importService.close(session); return }
                self.session = session
                facts = session.facts
                let work = previewService.open(session)
                previewOpening = work
                let opened = try await work.value()
                previewOpening = nil
                guard !closed else { return }
                reader = opened.reader
                overview = opened.overview
                phase = .ready
                readingVisible = false
                search()
            } catch let refusal as DeckImportRefusal {
                endRelease()
                guard !closed else { return }
                phase = .failed(refusal)
            } catch {
                endRelease()
                guard !closed else { return }
                phase = .failed(.unreadableFile)
            }
        }
    }

    /// Still reading the file.
    var reading: Bool { phase == .reading && !closed }

    private func endRelease() {
        let release = release
        self.release = nil
        release?()
    }

    // MARK: Search (D3)

    private var query: DeckPreviewQuery {
        var query = DeckPreviewQuery(text: searchText, notes: notesMode)
        switch scope {
        case .overview, .all: break
        case .notInCollection: query.notInCollection = true
        case .deck(let id): query.deck = id
        case .notetype(let id): query.notetype = id
        case .tag(let name): query.tag = name
        }
        return query
    }

    private func search(after delay: Duration = .zero) {
        guard let reader, scope != .overview else { return }
        searchRevision &+= 1
        let revision = searchRevision
        let query = query
        searching?.cancel()
        searching = Task {
            if delay > .zero {
                try? await Task.sleep(for: delay)
                guard !Task.isCancelled, revision == searchRevision else { return }
            }
            guard let rows = try? await reader.search(query), revision == searchRevision, !closed,
                  scope != .overview else { return }
            self.rows = rows
            rowsRevision &+= 1
            searched = true
            // The selection stays when its card is still a row; else the first row.
            if let selection, rows.contains(where: { $0.cardID == selection }) {
                return
            }
            selection = rows.first?.cardID
        }
    }

    /// D5: the card shows only outside the overview with the pane open.
    /// Out of sight its page pair closes, which stops its media, its scripts
    /// and any render on its way at once; back in sight the current card
    /// shows on a new pair.
    private func updateCardVisibility() {
        let visible = scope != .overview && showsPreviewPane
        guard visible != cardInSight, !closed else { return }
        cardInSight = visible
        if visible {
            if let shownCard { card.show(card: shownCard) }
        } else {
            card.close()
        }
    }

    /// The overview's sample card: All Cards in Cards mode, with that card selected.
    public func showSample(_ cardID: Int64) {
        searchText = ""
        notesMode = false
        scope = .all
        if selection == cardID, shownCard != cardID { showSelection() }
        selection = cardID
    }

    /// The overview's Show All: every card, with no search.
    public func showAll() {
        searchText = ""
        scope = .all
    }

    // MARK: Selection

    private func showSelection() {
        noteRead?.cancel()
        guard let selection, let reader else {
            note = nil
            shownCard = nil
            card.clear()
            return
        }
        shownCard = selection
        // Out of sight the card shows once it is back in sight (updateCardVisibility).
        if cardInSight { card.show(card: selection) }
        noteRead = Task {
            let value = try? await reader.note(card: selection)
            guard !Task.isCancelled, self.selection == selection else { return }
            note = value
        }
    }

    /// The row before or after the selection, as Card Preview steps (N21.12).
    public func canStep(by offset: Int) -> Bool {
        guard let index = rows.firstIndex(where: { $0.cardID == selection }) else { return false }
        return rows.indices.contains(index + offset)
    }

    public func step(by offset: Int) {
        guard let index = rows.firstIndex(where: { $0.cardID == selection }), rows.indices.contains(index + offset) else { return }
        selection = rows[index + offset].cardID
    }

    /// One of the selected note's other cards; the table's selection stays (D4).
    public func showCard(_ cardID: Int64) {
        guard let reader, shownCard != cardID else { return }
        shownCard = cardID
        if cardInSight { card.show(card: cardID) }
        noteRead?.cancel()
        noteRead = Task {
            let value = try? await reader.note(card: cardID)
            guard !Task.isCancelled, shownCard == cardID else { return }
            note = value
        }
    }

    private func mediaResolver() async -> MediaPathResolver? {
        guard !closed else { return nil }
        if let resolver { return resolver }
        guard let overview else { return nil }
        let names = overview.mediaNames.map {
            MediaPathResolver.TrackedName(name: $0, caseKey: $0.precomposedStringWithCanonicalMapping.lowercased())
        }
        let made = try? await MediaPathResolver.open(root: overview.mediaDirectory, trackedNames: names)
        // Closed meanwhile, or another call made one first: this one goes.
        if closed || resolver != nil {
            await made?.close()
            return closed ? nil : resolver
        }
        resolver = made
        return resolver
    }

    // MARK: Import (D6)

    /// The deck package sheet on this window, with this file's session.
    public func importDeck() {
        guard canImport, let session, let owner else { return }
        owner.deckImportHost = .deckPreview(id)
        _ = owner.deckImport.begin(adopting: session) { [weak self] end in
            guard let self else { return }
            switch end {
            case .cancelled:
                return
            case .imported(let browsing):
                // D6: once imported, the preview closes and the main window shows the decks.
                if !browsing { owner.showImportedDecks() }
                onClose?(true)
            case .undone:
                // The session committed once and cannot import again: the preview closes.
                onClose?(true)
            }
        }
    }

    // MARK: Closing

    /// The window closed: the session and its staging go. An import running
    /// on the session takes it over and closes it when it ends (D7).
    /// D7, at once as the window closes: an import running on this session
    /// takes it over before anything else can tear its sheet down.
    func handOffImport() {
        guard let session, let owner, owner.deckImport.adoptedSession === session else { return }
        if owner.deckImport.previewClosed(session) { self.session = nil }
    }

    func close() async {
        guard !closed else { return }
        handOffImport()
        closed = true
        // The card's page goes first, so its sound stops at once (D5).
        card.close()
        searching?.cancel(); noteRead?.cancel()
        inspection?.cancel(); previewOpening?.cancel(); opening?.cancel()
        await opening?.value
        // A media decode still running stops; reads in flight end before the session does.
        await reader?.close()
        await searching?.value
        await noteRead?.value
        // Every render still running ends first; a stopped decode returns at once.
        while rendering > 0 { await withCheckedContinuation { renderWaiters.append($0) } }
        let resolver = self.resolver
        self.resolver = nil
        await resolver?.close()
        reader = nil
        endRelease()
        if let session { await importService.close(session) }
        session = nil
    }
}

/// The open previews, one per window (D1). Opening a file that a preview
/// already shows brings that window forward instead.
@Observable @MainActor
public final class DeckPreviewRegistry {
    public private(set) var previews: [DeckPreviewModel] = []
    /// Mac: the previews whose windows have not opened yet, in order.
    public private(set) var pendingOpens: [UUID] = []
    /// iPhone and iPad: the preview that covers the app.
    public private(set) var shown: UUID?
    /// The preview whose window should come forward.
    public var focusRequest: UUID?
    /// Previews whose windows should close; the value asks for the main
    /// window to come forward first (after an import).
    public private(set) var closing: [UUID: Bool] = [:]
    /// Opens or brings forward the main window, even while it is closed
    /// (the app's shell sets it from SwiftUI's `openWindow`).
    @ObservationIgnored public var openMainWindow: (@MainActor () -> Void)?
    #if os(macOS)
    /// Only a mounted workspace can consume pending opens and focus requests.
    @ObservationIgnored public var workspaceOpenerMounted = false
    #endif

    @ObservationIgnored private weak var owner: ReviewCollection?
    @ObservationIgnored private let importService: any DeckPackageImportService
    @ObservationIgnored private let previewService: any DeckPreviewService
    @ObservationIgnored private var urls: [UUID: URL] = [:]

    init(owner: ReviewCollection, importService: any DeckPackageImportService, previewService: any DeckPreviewService) {
        self.owner = owner; self.importService = importService; self.previewService = previewService
    }

    public func preview(_ id: UUID) -> DeckPreviewModel? { previews.first { $0.id == id } }

    /// K6's deck package from Finder, the Dock or Files: a preview window.
    func open(_ url: URL, release: (@MainActor () -> Void)?) {
        #if os(macOS)
        // Classification or collection creation may have outlived the workspace.
        // Reopen only when its opener is absent, before it presents the preview.
        defer { if !workspaceOpenerMounted { openMainWindow?() } }
        #endif
        let key = url.standardizedFileURL
        if let (id, _) = urls.first(where: { $0.value == key }), preview(id) != nil {
            release?()
            focusRequest = id
            return
        }
        guard let owner else { release?(); return }
        #if os(iOS)
        // One preview covers the app at a time: a new file replaces it.
        if let current = shown { windowClosed(current) }
        #endif
        let model = DeckPreviewModel(url: url, owner: owner, importService: importService,
                                     previewService: previewService, release: release)
        model.onClose = { [weak self, weak model] showMain in
            guard let self, let model else { return }
            closing[model.id] = showMain
            #if os(iOS)
            windowClosed(model.id)
            #endif
        }
        previews.append(model)
        urls[model.id] = key
        model.open()
        #if os(macOS)
        pendingOpens.append(model.id)
        #else
        shown = model.id
        #endif
    }

    /// Mac: the main window's opener takes the windows to open.
    public func takePendingOpens() -> [UUID] {
        defer { pendingOpens = [] }
        return pendingOpens
    }

    /// The window of `id` closed.
    public func windowClosed(_ id: UUID) {
        pendingOpens.removeAll { $0 == id }
        if shown == id { shown = nil }
        closing[id] = nil
        guard let model = preview(id) else { return }
        previews.removeAll { $0.id == id }
        urls[id] = nil
        model.handOffImport()
        Task { await model.close() }
    }

    /// The collection closes or is replaced: every preview ends, and its
    /// window closes (a window whose preview is gone closes itself).
    func closeAll() async {
        let all = previews
        previews = []
        urls = [:]
        pendingOpens = []
        shown = nil
        closing = [:]
        for model in all { await model.close() }
    }

    /// The app goes to the background: previews still reading close, so no
    /// read of the file runs while the collection is suspended.
    func closeReading() async {
        let reading = previews.filter(\.reading)
        for model in reading {
            previews.removeAll { $0 === model }
            urls[model.id] = nil
            pendingOpens.removeAll { $0 == model.id }
            if shown == model.id { shown = nil }
            await model.close()
        }
    }
}
