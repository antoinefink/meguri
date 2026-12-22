import AppModel
import CoreBridge
import Foundation
import Observation

/// The Statistics page over the app's collection (plan U296): it gives the page model the
/// collection's opens and closes with a per-collection identity, the deck list's tree, G10's
/// staleness, and the memory warning, and tells the cache signals when Home is idle (G9.2).
/// Made by the shell only while Statistics can be reached (`StatsRollout`), so a launch without
/// it, and a test of `ReviewCollection`, starts no background cache build.
@MainActor
public final class StatsCollectionHost {
    public let page: StatsPage
    private let signals: StatsCacheSignals
    private let identity: StatsCollectionIdentity
    private weak var collection: ReviewCollection?
    private var appliedTree: (generation: UInt64, version: UInt64)?

    /// - Parameters:
    ///   - service: the core's statistics (tests and routes pass their own).
    ///   - watchesMemory: listen to the system's memory pressure (off in tests).
    public init(collection: ReviewCollection, service: any StatsService = CoreStatsService(), watchesMemory: Bool = true) {
        let defaults = collection.configuration.deviceDefaults
        // A launch that keeps no device state (the test hooks) keeps its results in memory only.
        let kept = StatsKeptResults(directory: defaults == nil ? nil : StatsKeptResults.standardDirectory)
        let model = StatsPageModel(service: service, kept: kept, store: StatsSelectionStore(defaults: defaults))
        page = StatsPage(model: model)
        signals = StatsCacheSignals(service: service, watchesMemory: watchesMemory)
        identity = StatsCollectionIdentity(defaults: defaults)
        self.collection = collection
        signals.onMemoryWarning.append { [weak model] in model?.memoryWarning() }
        collection.statsStaleness = { [weak self] staleness in self?.received(staleness) }
        track()
    }

    /// G10's staleness from the collection's events. A replacement is another collection: its
    /// results are kept under a new identity from now on (S10.2).
    private func received(_ staleness: StatsStaleness) {
        page.model.receive(staleness)
        if staleness == .collectionReplaced {
            identity.renew()
            appliedTree = nil
            if open {
                page.model.collectionOpened(identity: identity.current)
                // The model forgot the replaced collection's decks. The collection tells this
                // before it handles the replacement itself (its old tree is still there now),
                // so the tree is offered again only once it has: the new tree when the
                // collection already holds it, else nothing until it reads it.
                Task { @MainActor [weak self] in
                    guard let self, self.open, let observed = self.observe() else { return }
                    self.apply(observed)
                }
            }
        }
    }

    // MARK: Observing the collection

    /// What the page reads from the collection, re-read after each change.
    private struct Observed: Equatable {
        /// The collection can be read now.
        var readable: Bool
        /// No collection is open at all: none on the device, a failed open, or none opened yet.
        var closed: Bool
        /// A collection is about to open, or is opening or busy for a moment (an import, Check
        /// Database).
        var opening: Bool
        var noFile: Bool
        var tree: UInt64?
        var treeVersion: UInt64
        var browseAvailable: Bool
        var homeIdle: Bool
    }

    private func observe() -> Observed? {
        guard let collection else { return nil }
        let navigation = collection.navigation
        let closed: Bool = switch collection.state {
        case .noFile, .unopened, .failed, .creationRecovery: true
        case .loading, .ready, .unavailable: false
        }
        let homeIdle = navigation.section == .home && navigation.review == nil && navigation.sheet == nil
            && collection.review == nil && collection.foreground && collection.state == .ready
        let tree = collection.deckTreeGeneration == collection.generation ? collection.deckTreeGeneration : nil
        // Read so a change of the tree's counts is seen.
        let treeVersion = collection.deckTreeVersion
        return Observed(readable: collection.browseReadable, closed: closed, opening: collection.state == .unopened || (!closed && !collection.browseReadable),
                        noFile: collection.state == .noFile, tree: tree, treeVersion: treeVersion, browseAvailable: collection.deckImportBrowseAvailable, homeIdle: homeIdle)
    }

    private func track() {
        let observed = withObservationTracking { observe() } onChange: { [weak self] in
            Task { @MainActor in self?.track() }
        }
        guard let observed else { return }
        apply(observed)
    }

    /// Whether the model has been told a collection is open.
    private var open = false
    /// No collection was on the device: the next one opened is a new collection.
    private var hadNoFile = false

    private func apply(_ observed: Observed) {
        guard let collection else { return }
        if observed.browseAvailable {
            page.model.activityBrowse = { [weak collection] ids, date, deck in
                guard let collection, collection.deckImportBrowseAvailable, collection.browseReadable,
                      collection.review == nil, collection.navigation.review == nil,
                      collection.navigation.sheet == nil, collection.navigation.section == .stats else { return }
                collection.navigation.showActivityInBrowse(cardIDs: ids, date: date, deck: deck)
            }
        } else {
            page.model.activityBrowse = nil
        }
        // While a collection is opening or busy for a moment the page keeps what it shows and
        // shows no "No Collection" (S12.1, S10.2).
        if page.opening != observed.opening { page.opening = observed.opening }
        if observed.noFile { hadNoFile = true }
        if observed.readable, !open {
            if hadNoFile {
                // Created, imported or synced onto a device that had none.
                identity.renew()
                hadNoFile = false
            }
            open = true
            page.model.collectionOpened(identity: identity.current)
            signals.collectionOpened()
        } else if observed.closed, open {
            open = false
            appliedTree = nil
            page.model.collectionClosed()
            signals.collectionClosed()
        }
        // The tree once read for this collection: before that a deck shown is not known gone.
        if open, observed.readable, let generation = observed.tree,
           appliedTree?.generation != generation || appliedTree?.version != observed.treeVersion {
            appliedTree = (generation, observed.treeVersion)
            page.model.decksChanged(collection.decks)
        }
        signals.homeIdle(observed.homeIdle)
    }
}

/// A collection's identity for the page's kept results (S10.2): a random token kept in the
/// device's defaults, renewed when the collection is replaced, so results never cross from one
/// collection to another. It names no file or path; with no defaults (test-hook launches) each
/// launch has its own.
@MainActor
final class StatsCollectionIdentity {
    static let key = "meguri.stats.collectionToken"
    private let defaults: UserDefaults?
    private(set) var current: String

    init(defaults: UserDefaults?) {
        self.defaults = defaults
        if let stored = defaults?.string(forKey: Self.key), !stored.isEmpty {
            current = stored
        } else {
            current = UUID().uuidString
            defaults?.set(current, forKey: Self.key)
        }
    }

    /// Another collection replaced the open one: its results start afresh.
    func renew() {
        current = UUID().uuidString
        defaults?.set(current, forKey: Self.key)
    }
}
