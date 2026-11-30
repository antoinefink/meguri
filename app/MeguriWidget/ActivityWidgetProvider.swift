import ActivityWidget
import Foundation
import HeatmapKit
import SwiftUI
import WidgetKit

/// One timeline entry: what the widget draws from its date on.
struct ActivityEntry: TimelineEntry {
    let date: Date
    let content: ActivityWidgetContent

    init(date: Date, content: ActivityWidgetContent) { self.date = date; self.content = content }
    init(_ entry: ActivityWidgetTimeline.Entry) { self.init(date: entry.date, content: entry.content) }
}

/// Reads the file the app writes to the App Group (`stats/widget-families` F0) and turns it
/// into a timeline whose days come from the clock. It never links the core (KTD16).
struct ActivityWidgetProvider: TimelineProvider {
    func placeholder(in context: Context) -> ActivityEntry {
        ActivityEntry(date: .now, content: .activity(ActivityWidgetSamples.typical))
    }

    func getSnapshot(in context: Context, completion: @escaping (ActivityEntry) -> Void) {
        let timeline = ActivityWidgetTimeline(snapshot: Self.read(), now: .now)
        let entry = ActivityEntry(timeline.entries[0])
        // The gallery shows the widget at its best before Meguri has written anything.
        completion(context.isPreview && entry.content == .missing ? placeholder(in: context) : entry)
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<ActivityEntry>) -> Void) {
        let timeline = ActivityWidgetTimeline(snapshot: Self.read(), now: .now)
        completion(Timeline(entries: timeline.entries.map(ActivityEntry.init),
                            policy: timeline.reloadAt.map(TimelineReloadPolicy.after) ?? .never))
    }

    static func read() -> WidgetActivitySnapshot? {
        guard let file = WidgetActivitySnapshot.appGroupFile(), let data = try? Data(contentsOf: file) else { return nil }
        return WidgetActivitySnapshot.decode(data)
    }
}

/// The medium Home Screen widget: the review heatmap and the current streak.
struct ActivityHomeWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: WidgetActivitySnapshot.widgetKind, provider: ActivityWidgetProvider()) { entry in
            ActivityWidgetEntryView(entry: entry)
        }
        .configurationDisplayName(ActivityWidgetGallery.name)
        .description(ActivityWidgetGallery.description)
        .supportedFamilies([.systemMedium])
    }
}

private struct ActivityWidgetEntryView: View {
    let entry: ActivityEntry
    @Environment(\.widgetRenderingMode) private var renderingMode

    var body: some View {
        ActivityWidgetView(content: entry.content, monochrome: renderingMode != .fullColor)
            .containerBackground(.background, for: .widget)
            .widgetURL(URL(string: "meguri://home"))
    }
}
