import CoreBridge
import Observation
import Synchronization
import Testing
@testable import AppModel

@MainActor @Suite struct DeckListPerformanceTests {
    private func node(_ id: Int64, _ name: String, _ children: [CountedDeckNode] = []) -> CountedDeckNode {
        CountedDeckNode(id: id, name: name, filtered: false, studyCollapsed: false, browserCollapsed: false,
                        counts: ReviewCounts(new: 1, learning: 2, review: 3), children: children)
    }

    private func replace(_ owner: ReviewCollection, with nodes: [CountedDeckNode]) async throws {
        let generation = owner.generation
        owner.loadDeckTree = { CountedDeckTree(generation: generation, nextChangeAt: Int64.max, nodes: nodes) }
        let applied = try await owner.refreshDeckNames(generation: generation)
        #expect(applied)
    }

    @Test func indexedLookupsEqualAWalkAfterNestedDuplicateAndReplacementWrites() async throws {
        let owner = ReviewCollection(configuration: LaunchConfiguration(), navigation: AppNavigation())
        let original = [
            node(1, "Root", [node(2, "Branch", [node(3, "Leaf")]), node(4, "Other::Full", [node(5, "Child")])]),
            node(2, "Duplicate", [node(6, "Unique child"), node(3, "Duplicate leaf")]),
            node(1, "Duplicate root"),
        ]
        let replacement = [node(6, "Replacement", [node(2, "New child")])]
        for tree in [original, replacement, []] {
            try await replace(owner, with: tree)
            let walked = flatten(tree)
            for id in Int64(1)...7 {
                #expect(owner.deck(id) == walked.first { $0.node.id == id }?.node)
                #expect(owner.fullDeckName(id) == walked.first { $0.node.id == id }?.name)
            }
        }
    }

    private func flatten(_ tree: [CountedDeckNode], parents: [String] = []) -> [(node: CountedDeckNode, name: String)] {
        tree.flatMap { node in
            let components = node.name.contains("::") ? node.name.components(separatedBy: "::") : parents + [node.name]
            return [(node: node, name: components.joined(separator: "::"))] + flatten(node.children, parents: components)
        }
    }

    @Test func cachedLookupsStillObserveDeckChanges() async throws {
        let owner = ReviewCollection(configuration: LaunchConfiguration(), navigation: AppNavigation())
        try await replace(owner, with: [node(1, "Before")])
        _ = owner.deck(1)
        _ = owner.fullDeckName(1)
        let nodeChanges = Mutex(0), nameChanges = Mutex(0), missingChanges = Mutex(0)
        withObservationTracking { _ = owner.deck(1) } onChange: { nodeChanges.withLock { $0 += 1 } }
        withObservationTracking { _ = owner.fullDeckName(1) } onChange: { nameChanges.withLock { $0 += 1 } }
        withObservationTracking { _ = owner.deck(7); _ = owner.fullDeckName(7) } onChange: { missingChanges.withLock { $0 += 1 } }
        try await replace(owner, with: [node(1, "After"), node(7, "Arrived")])
        #expect(nodeChanges.withLock { $0 } == 1)
        #expect(nameChanges.withLock { $0 } == 1)
        #expect(missingChanges.withLock { $0 } == 1)
        #expect(owner.fullDeckName(1) == "After")
        #expect(owner.fullDeckName(7) == "Arrived")
    }

    @Test func browseTreeFilteringRunsOncePerTextRootMatchAndVersion() {
        let cache = BrowseSidebarTreeCache<CountedDeckNode>()
        let tree = [node(1, "Root", [node(2, "Branch", [node(3, "Leaf")])])]
        var labelsRead = 0
        func read(_ text: String = "Leaf", rootMatched: Bool = false, version: UInt64 = 1) -> [BrowseSidebarFilter.Node<CountedDeckNode>] {
            cache.nodes(BrowseSidebarFilter(text), tree: tree, version: version, rootMatched: rootMatched,
                        label: { labelsRead += 1; return $0.name }, children: \.children)
        }
        #expect(read().first?.children.first?.children.first?.item.id == 3)
        _ = read(); _ = read()
        #expect(labelsRead == 3)
        _ = read("Root")
        #expect(labelsRead == 6)
        _ = read("Root", rootMatched: true)
        #expect(labelsRead == 9)
        _ = read("Root", rootMatched: true, version: 2)
        _ = read("Root", rootMatched: true, version: 2)
        #expect(labelsRead == 12)
        #expect(read(" ").isEmpty)
        #expect(labelsRead == 12)
    }

    @Test func standaloneBrowseTreesInvalidateByValueWithoutAnOwnerVersion() {
        let cache = BrowseSidebarTreeCache<CountedDeckNode>()
        let filter = BrowseSidebarFilter("Leaf")
        var labelsRead = 0
        func read(_ tree: [CountedDeckNode]) -> [BrowseSidebarFilter.Node<CountedDeckNode>] {
            cache.nodes(filter, tree: tree, version: nil, rootMatched: false,
                        label: { labelsRead += 1; return $0.name }, children: \.children)
        }
        #expect(read([node(1, "Leaf")]).first?.item.id == 1)
        _ = read([node(1, "Leaf")])
        #expect(labelsRead == 1)
        #expect(read([node(2, "Leaf")]).first?.item.id == 2)
        #expect(labelsRead == 2)
    }

    @Test func browseCacheHitsObserveTheCollectionsDeckVersion() async throws {
        let owner = ReviewCollection(configuration: LaunchConfiguration(), navigation: AppNavigation())
        try await replace(owner, with: [node(1, "Leaf")])
        let model = owner.browse
        let filter = BrowseSidebarFilter("Leaf")
        _ = model.filteredDecks(filter, decks: owner.decks, rootMatched: false)
        // Do not read owner.decks inside tracking: the cache's version read must subscribe.
        let before = owner.decks
        let changes = Mutex(0)
        withObservationTracking {
            _ = model.filteredDecks(filter, decks: before, rootMatched: false)
        } onChange: { changes.withLock { $0 += 1 } }
        try await replace(owner, with: [node(2, "Leaf")])
        #expect(changes.withLock { $0 } == 1)
        #expect(model.filteredDecks(filter, decks: owner.decks, rootMatched: false).first?.item.id == 2)
    }
}
