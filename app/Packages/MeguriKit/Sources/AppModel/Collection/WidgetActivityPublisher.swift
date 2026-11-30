import CoreBridge
import Foundation
import HeatmapKit
#if os(iOS)
import WidgetKit
#endif

/// Keeps the Home Screen widget's file current (`stats/widget-families` F0): after a change
/// that moves the Home scope's counts it waits for 2 s of quiet, reads the scope off the main
/// actor, and writes `widget-activity.json` to the App Group only when its bytes changed, then
/// asks WidgetKit for new timelines. The collection's background sequence flushes it before
/// the collection suspends. iOS only: the widget is offered on iPhone and iPad.
@MainActor
public final class WidgetActivityPublisher {
    private let service: any ActivityService
    private let file: URL
    private let firstWeekday: () -> Int
    private let debounce: Duration
    private let sleep: @Sendable (Duration) async throws -> Void
    private let reload: () -> Void
    private var pending: Task<Void, Never>?
    /// Writes run one after another, so an older read never lands after a newer one.
    private var chain: Task<Void, Never>?
    private var written: Data?
    private var failed = false

    init(service: any ActivityService, file: URL, firstWeekday: @escaping () -> Int = { Calendar.current.firstWeekday },
         debounce: Duration = .seconds(2),
         sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) },
         reload: @escaping () -> Void) {
        self.service = service; self.file = file; self.firstWeekday = firstWeekday
        self.debounce = debounce; self.sleep = sleep; self.reload = reload
    }

    /// The publisher for this app's App Group, or nil where there is none (the Mac, a build
    /// without the group).
    static func forAppGroup(service: any ActivityService) -> WidgetActivityPublisher? {
        #if os(iOS)
        guard let group = Bundle.main.object(forInfoDictionaryKey: "MeguriAppGroupIdentifier") as? String, !group.isEmpty,
              let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
        else { return nil }
        return WidgetActivityPublisher(service: service, file: container.appending(path: WidgetActivitySnapshot.fileName)) {
            WidgetCenter.shared.reloadTimelines(ofKind: WidgetActivitySnapshot.widgetKind)
        }
        #else
        return nil
        #endif
    }

    // MARK: Events, as the activity heatmap's cache receives them

    /// A committed op: only new or removed review rows, a whole-collection change and a new
    /// day boundary move the Home scope's counts.
    func changesCommitted(_ changes: ChangeSet) {
        switch ActivityHeatmapStore.effect(of: changes) {
        case .reviews, .day: schedule()
        case .membership, .none: break
        }
    }
    func sessionEnded() { schedule() }
    func dayChanged() { schedule() }
    /// The collection is ready again: a read refused meanwhile is tried again.
    func collectionReady() {
        guard failed else { return }
        failed = false
        schedule()
    }
    /// Another collection: its own counts replace the last one's. With none open the last
    /// file stays, so the widget keeps the last data it had.
    func generationChanged(to next: UInt64?) {
        guard next != nil else { pending?.cancel(); pending = nil; return }
        schedule()
    }

    /// Writes now, without waiting for quiet: the collection is about to suspend.
    func flushNow() async {
        pending?.cancel()
        pending = nil
        await enqueue().value
    }

    /// Starts a write now, without waiting for it: the scene is leaving the screen, and the
    /// background sequence awaits its own flush later.
    func flushSoon() {
        pending?.cancel()
        pending = nil
        _ = enqueue()
    }

    private func schedule() {
        pending?.cancel()
        pending = Task { [sleep, debounce] in
            do { try await sleep(debounce) } catch { return }
            guard !Task.isCancelled else { return }
            await self.enqueue().value
        }
    }

    private func enqueue() -> Task<Void, Never> {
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
        let data = Self.snapshot(from: days, firstWeekday: firstWeekday()).encoded()
        let previous = written ?? (try? Data(contentsOf: file))
        guard data != previous else { written = data; return }
        do { try data.write(to: file, options: .atomic) } catch { return }
        written = data
        reload()
    }

    /// The file's content from one Home-scope read: the window's counts for the grid and the
    /// whole history for the streak.
    nonisolated static func snapshot(from days: ActivityDays, firstWeekday: Int) -> WidgetActivitySnapshot {
        var counts = Array(days.counts.prefix(WidgetActivitySnapshot.dayCount))
        counts += [UInt32](repeating: 0, count: WidgetActivitySnapshot.dayCount - counts.count)
        let history = days.history ?? Dictionary(uniqueKeysWithValues: days.counts.enumerated().map { ($0.offset, $0.element) })
        // A review dated after today counts on today, as the Statistics page counts it.
        let studiedToday = history.contains { $0.key <= 0 && $0.value > 0 }
        let streak = ActivityStreak.current { $0 == 0 ? studiedToday : (history[$0] ?? 0) > 0 }
        let today = days.today
        return WidgetActivitySnapshot(
            state: history.values.contains { $0 > 0 } ? .ready : .noHistory,
            today: .init(year: today.year, month: today.month, day: today.day, weekday: today.weekday),
            firstWeekday: firstWeekday, nextDayAt: days.nextDayAt, counts: counts, streak: streak)
    }
}
