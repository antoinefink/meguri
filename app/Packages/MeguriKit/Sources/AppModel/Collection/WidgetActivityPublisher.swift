import CoreBridge
import Foundation
import HeatmapKit
#if os(iOS) || os(macOS)
import WidgetKit
#endif

/// Keeps the Home Screen widget's file current (`stats/widget-families` F0): after a change
/// that moves the Home scope's counts it waits for 2 s of quiet, reads the scope, and writes
/// `widget-activity.json` to the App Group only when its bytes changed, then asks WidgetKit
/// for new timelines. The read, the encoding and the write all run off the main actor. The
/// collection's background sequence flushes it before the collection suspends.
@MainActor
public final class WidgetActivityPublisher {
    private let service: any ActivityService
    private let locate: @Sendable () -> URL?
    private let firstWeekday: () -> Int
    private let debounce: Duration = .seconds(2)
    private let sleep: @Sendable (Duration) async throws -> Void
    private let reload: () -> Void
    private var pending: Task<Void, Never>?
    /// Writes run one after another, so an older read never lands after a newer one.
    private var chain: Task<Void, Never>?
    private var written: Data?
    private var failed = false
    /// An event arrived that no write has read yet.
    private var dirty = false
    /// Writes queued so far, to tell whether one was queued while a flush waited.
    private var queued = 0
    private var generation: UInt64?
    private var reviewOpen = false

    init(service: any ActivityService, locate: @escaping @Sendable () -> URL?,
         firstWeekday: @escaping () -> Int = { Calendar.current.firstWeekday },
         sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
         reload: @escaping () -> Void) {
        self.service = service; self.locate = locate; self.firstWeekday = firstWeekday
        self.sleep = sleep; self.reload = reload
    }

    convenience init(service: any ActivityService, file: URL,
                     firstWeekday: @escaping () -> Int = { Calendar.current.firstWeekday },
                     sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
                     reload: @escaping () -> Void) {
        self.init(service: service, locate: { file }, firstWeekday: firstWeekday, sleep: sleep, reload: reload)
    }

    /// The publisher for this app's App Group, or nil without an eligible group (including
    /// Mac ad hoc builds). The container itself is looked up on the first write, off the main actor.
    static func forAppGroup(service: any ActivityService) -> WidgetActivityPublisher? {
        #if os(iOS) || os(macOS)
        guard WidgetActivitySnapshot.appGroupIdentifier() != nil else { return nil }
        return WidgetActivityPublisher(service: service, locate: { WidgetActivitySnapshot.appGroupFile() }) {
            WidgetCenter.shared.reloadTimelines(ofKind: WidgetActivitySnapshot.widgetKind)
        }
        #else
        return nil
        #endif
    }

    // MARK: Events, as the activity heatmap's cache receives them

    /// Only new or removed review rows, a whole-collection change and a new day boundary
    /// move the Home scope's counts.
    func changesCommitted(_ changes: ChangeSet) {
        switch ActivityHeatmapStore.effect(of: changes) {
        case .reviews, .day:
            dirty = true
            if !reviewOpen { schedule() }
        case .membership, .none: break
        }
    }
    /// The collection owns this fact; opening a review also cancels a quiet-period read.
    func reviewOpenChanged(_ open: Bool) {
        reviewOpen = open
        if open { cancelPending() }
        else if dirty { schedule() }
    }
    func sessionEnded() { schedule() }
    func dayChanged() { schedule() }
    func collectionReady() {
        guard failed else { return }
        failed = false
        schedule()
    }
    /// Another collection: its own counts replace the last one's. With none open the last
    /// file stays, so the widget keeps the last data it had.
    func generationChanged(to next: UInt64?) {
        guard let next else {
            generation = nil
            cancelPending()
            return
        }
        guard next != generation else { return }
        generation = next
        schedule()
    }

    /// Writes now and waits for the write: the collection is about to suspend.
    func flushNow() async {
        cancelPending()
        await enqueue().value
    }

    /// Writes anything pending and waits for it, or waits for the write in flight when nothing
    /// is pending: the background sequence's flush, which must not use up the background time
    /// on a read that cannot change the file.
    func flushPending() async {
        var attempted = false
        while true {
            let before = queued
            await chain?.value
            // Let every queued write settle before deciding whether another read is needed.
            if before != queued { continue }
            // Retry a previous failure once, but only new events justify further reads.
            guard dirty || (!attempted && failed) else { return }
            attempted = true
            cancelPending()
            _ = enqueue()
        }
    }

    /// Starts a write of anything pending without waiting for it: the scene is leaving the
    /// screen, and the background sequence awaits its own flush later.
    func startFlush() {
        guard dirty || failed else { return }
        cancelPending()
        _ = enqueue()
    }

    private func schedule() {
        dirty = true
        pending?.cancel()
        pending = Task { [sleep, debounce] in
            do { try await sleep(debounce) } catch { return }
            guard !Task.isCancelled else { return }
            await self.enqueue().value
        }
    }

    private func cancelPending() {
        pending?.cancel()
        pending = nil
    }

    private func enqueue() -> Task<Void, Never> {
        dirty = false
        queued += 1
        let previous = chain
        let next = Task { await previous?.value; await self.publish() }
        chain = next
        return next
    }

    private func publish() async {
        let days: ActivityDays
        do { days = try await service.heatmapHistory(deckID: nil) } catch {
            failed = true
            return
        }
        guard let result = await Self.write(days, firstWeekday: firstWeekday(), locate: locate, previous: written) else {
            failed = true
            return
        }
        failed = false
        written = result.data
        if result.wrote { reload() }
    }

    /// Encodes the file and writes it when its bytes differ from the last ones written.
    @concurrent private nonisolated static func write(_ days: ActivityDays, firstWeekday: Int, locate: @Sendable () -> URL?,
                                                      previous: Data?) async -> (data: Data, wrote: Bool)? {
        guard let file = locate() else { return nil }
        let data = snapshot(from: days, firstWeekday: firstWeekday).encoded()
        guard data != (previous ?? (try? Data(contentsOf: file))) else { return (data, false) }
        do { try data.write(to: file, options: .atomic) } catch { return nil }
        return (data, true)
    }

    /// The file's content from one Home-scope read: the window's counts for the grid and the
    /// whole history for the streak.
    nonisolated static func snapshot(from days: ActivityDays, firstWeekday: Int) -> WidgetActivitySnapshot {
        var counts = Array(days.counts.prefix(WidgetActivitySnapshot.dayCount))
        counts += [UInt32](repeating: 0, count: WidgetActivitySnapshot.dayCount - counts.count)
        let history = days.history ?? Dictionary(uniqueKeysWithValues: days.counts.enumerated().map { ($0.offset, $0.element) })
        // A review dated after today counts on today.
        let studiedToday = history.contains { $0.key <= 0 && $0.value > 0 }
        let streak = ActivityStreak.current { $0 == 0 ? studiedToday : (history[$0] ?? 0) > 0 }
        let longest = ActivityStreak.longest(history.filter { $0.value > 0 }.keys.map { max($0, 0) })
        let today = days.today
        return WidgetActivitySnapshot(
            state: history.values.contains { $0 > 0 } ? .ready : .noHistory,
            today: .init(year: today.year, month: today.month, day: today.day, weekday: today.weekday),
            firstWeekday: firstWeekday, nextDayAt: days.nextDayAt, counts: counts, streak: streak,
            longestStreak: longest)
    }
}
