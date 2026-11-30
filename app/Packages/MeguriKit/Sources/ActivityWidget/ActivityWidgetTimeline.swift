import Foundation
import HeatmapKit

/// What the widget shows (`stats/widget-families` F0, F6).
public nonisolated enum ActivityWidgetContent: Sendable, Equatable {
    /// The heatmap and the streak, from the file as it reads at the entry's date.
    case activity(WidgetActivitySnapshot)
    /// The Home scope has no review: "No reviews yet".
    case noHistory
    /// No file, or one this version cannot read: "Open Meguri to get started".
    case missing

    public init(_ snapshot: WidgetActivitySnapshot?) {
        guard let snapshot else { self = .missing; return }
        switch snapshot.state {
        case .ready: self = .activity(snapshot)
        case .noHistory: self = .noHistory
        }
    }
}

/// The widget's timeline from the app's file (F0): the current day comes from the clock, so a
/// timeline built any time later still shows today. One entry now, one at each of the next two
/// day boundaries, then a new timeline. A file with nothing that changes by day has one entry
/// and waits for the app to write again.
public nonisolated struct ActivityWidgetTimeline: Sendable, Equatable {
    public nonisolated struct Entry: Sendable, Equatable {
        public let date: Date
        public let content: ActivityWidgetContent
    }

    public let entries: [Entry]
    /// When to ask for a new timeline; nil until the app writes the file again.
    public let reloadAt: Date?

    public init(snapshot: WidgetActivitySnapshot?, now: Date) {
        let content = ActivityWidgetContent(snapshot)
        guard case .activity(let file) = content else {
            entries = [Entry(date: now, content: content)]
            reloadAt = nil
            return
        }
        let passed = file.boundariesPassed(at: Int64(now.timeIntervalSince1970.rounded(.down)))
        let dayStart = { (shift: Int) in
            Date(timeIntervalSince1970: TimeInterval(file.nextDayAt + Int64(shift - 1) * WidgetActivitySnapshot.dayLength))
        }
        entries = [Entry(date: now, content: .activity(file.shifted(by: passed)))]
            + ((passed + 1)...(passed + 2)).map { Entry(date: dayStart($0), content: .activity(file.shifted(by: $0))) }
        reloadAt = dayStart(passed + 2)
    }
}
