import CoreBridge
import Foundation

/// Display dates stay beside the query; the core's Studied On value remains an ids item.
public nonisolated struct BrowseEntryQuery: Sendable, Hashable {
    public let query: FilterQuery
    public let dates: [FilterValue: Date]

    public init(query: FilterQuery, dates: [FilterValue: Date] = [:]) {
        self.query = query
        self.dates = dates
    }
}
