import CoreBridge
import Foundation
import Synchronization
import Testing
@testable import AppModel

@MainActor @Suite struct ActivityDayCardsTests {
    private nonisolated final class Service: ActivityService {
        struct Request: Sendable {
            let deck: Int64?
            let daysAgo: Int
            let boundary: Int64
        }
        struct State {
            var requests: [Request] = []
            var waiting: [Int: CheckedContinuation<[Int64], Never>] = [:]
        }
        private let state = Mutex(State())
        var requests: [Request] { state.withLock { $0.requests } }
        var held: Int { state.withLock { $0.waiting.count } }

        func heatmap(deckID: Int64?) async throws(BridgeError) -> ActivityDays { throw .cancelled }

        func dayCards(deckID: Int64?, daysAgo: Int, nextDayAt: Int64) async throws(BridgeError) -> [Int64] {
            await withCheckedContinuation { continuation in
                state.withLock {
                    let index = $0.requests.count
                    $0.requests.append(Request(deck: deckID, daysAgo: daysAgo, boundary: nextDayAt))
                    $0.waiting[index] = continuation
                }
            }
        }

        func finish(_ index: Int, ids: [Int64]) {
            state.withLock { $0.waiting.removeValue(forKey: index) }?.resume(returning: ids)
        }
    }

    private var days: ActivityDays {
        ActivityDays(generation: 1, schedulerDay: 100, nextDayAt: 1_791_856_800,
                     today: .init(year: 2026, month: 10, day: 12, weekday: 2), counts: [])
    }

    @Test func aDayReadUsesTheDisplayedBoundaryAndOnlyTheLatestRequestReturns() async throws {
        let service = Service()
        let store = ActivityHeatmapStore(service: service)
        store.generationChanged(to: 1)
        let days = days
        let first = Task { await store.dayCards(scope: .deck(5), daysAgo: 3, days: days) }
        await until { service.held == 1 }
        let second = Task { await store.dayCards(scope: .collection, daysAgo: 0, days: days) }
        await until { service.held == 2 }
        #expect(service.requests.count == 2)
        let request = try #require(service.requests.first)
        #expect(request.deck == 5 && request.daysAgo == 3 && request.boundary == days.nextDayAt)
        service.finish(0, ids: [12])
        service.finish(1, ids: [38])
        #expect(await first.value == nil)
        #expect(await second.value == [38])
    }

    @Test func aReplacedCollectionDiscardsAnInFlightDayRead() async {
        let service = Service()
        let store = ActivityHeatmapStore(service: service)
        store.generationChanged(to: 1)
        let days = days
        let read = Task { await store.dayCards(scope: .collection, daysAgo: 1, days: days) }
        await until { service.held == 1 }
        store.generationChanged(to: 2)
        service.finish(0, ids: [12])
        #expect(await read.value == nil)
    }
}
