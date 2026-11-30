import HeatmapKit
import SwiftUI

/// The medium Home Screen widget (`stats/widget-families` F0, contract N31): the Home heatmap
/// filling the content area, and one line with a flame and the current streak. WidgetKit's
/// default content margins and container background surround it.
public struct ActivityWidgetView: View {
    let content: ActivityWidgetContent
    /// Any rendering mode but full colour: one colour, told apart by opacity.
    let monochrome: Bool
    @Environment(\.locale) private var locale

    public init(content: ActivityWidgetContent, monochrome: Bool) {
        self.content = content
        self.monochrome = monochrome
    }

    public var body: some View {
        let text = ActivityWidgetText(locale: locale)
        Group {
            switch content {
            case .activity(let snapshot):
                VStack(alignment: .leading) {
                    GeometryReader { proxy in
                        ActivityWidgetGrid(snapshot: snapshot, size: proxy.size, monochrome: monochrome)
                            .frame(width: proxy.size.width, height: proxy.size.height, alignment: .leading)
                    }
                    streakLine(snapshot.streak, text: text)
                }
            case .noHistory:
                message(text.noReviews)
            case .missing:
                message(text.openMeguri)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(text.label)
        .accessibilityValue(value(text))
    }

    private func streakLine(_ streak: Int, text: ActivityWidgetText) -> some View {
        HStack {
            Image(systemName: "flame.fill")
                .foregroundStyle(streak > 0 ? (monochrome ? AnyShapeStyle(.primary) : AnyShapeStyle(Color.green)) : AnyShapeStyle(.secondary))
            Text(text.streak(streak))
                .foregroundStyle(.secondary)
        }
        .font(.caption2.weight(.semibold))
    }

    private func message(_ words: String) -> some View {
        Text(words)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.primary)
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func value(_ text: ActivityWidgetText) -> String {
        switch content {
        case .activity(let snapshot): text.currentStreak(text.streak(snapshot.streak))
        case .noHistory: text.noReviews
        case .missing: text.openMeguri
        }
    }
}

/// The widget's square for a grid area: as tall as seven rows allow, at a pitch of at most
/// 14 pt, the gap about a fifth of the pitch, as Home's touch square is.
nonisolated enum ActivityWidgetSquare {
    static let maximumPitch: CGFloat = 14

    static func fitting(height: CGFloat) -> ActivityGrid.Square {
        let pitch = max(1, min(maximumPitch, height / 7))
        let side = (pitch * 0.79 * 2).rounded() / 2
        return ActivityGrid.Square(side: side, gap: pitch - side)
    }

    /// The whole weeks that fit `size` (up to 53) at the square that fits its height.
    static func geometry(for size: CGSize) -> ActivityGrid.Geometry {
        ActivityGrid.Geometry(width: size.width, square: fitting(height: size.height))
    }
}

/// Home's grid (N14.11) at the widget's square: weeks as columns, the newest trailing, days
/// after today not drawn, today outlined.
private struct ActivityWidgetGrid: View {
    let snapshot: WidgetActivitySnapshot
    let size: CGSize
    let monochrome: Bool
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let geometry = ActivityWidgetSquare.geometry(for: size)
        let grid = ActivityGrid(counts: snapshot.counts, weeks: geometry.weeks,
                                todayWeekday: snapshot.today.weekday, firstWeekday: snapshot.firstWeekday)
        HStack(alignment: .top, spacing: geometry.gap) {
            ForEach(0..<grid.weeks, id: \.self) { column in
                VStack(spacing: geometry.gap) {
                    ForEach(0..<7, id: \.self) { row in
                        if let daysAgo = grid.daysAgo(column: column, row: row) {
                            square(daysAgo, level: grid.level(daysAgo: daysAgo), geometry: geometry)
                        } else {
                            Color.clear.frame(width: geometry.side, height: geometry.side)
                        }
                    }
                }
            }
        }
    }

    private func square(_ daysAgo: Int, level: Int, geometry: ActivityGrid.Geometry) -> some View {
        let shape = RoundedRectangle(cornerRadius: geometry.square.cornerRadius)
        let increased = contrast == .increased && !monochrome
        return shape
            .fill(style(level: level, increasedContrast: increased))
            // N24.6: with Increase Contrast the steps lie over the empty day's own fill.
            .background { if increased && level > 0 { shape.fill(.fill.secondary) } }
            .overlay { if daysAgo == 0 { shape.strokeBorder(.primary, lineWidth: 1) } }
            .frame(width: geometry.side, height: geometry.side)
    }

    /// Full colour: Home's style, the system green at `ActivityGrid.opacity` over the secondary
    /// fill. Other modes: the mode's one colour at `ActivityGrid.monochromeOpacity`.
    private func style(level: Int, increasedContrast: Bool) -> AnyShapeStyle {
        if monochrome { return AnyShapeStyle(Color.primary.opacity(ActivityGrid.monochromeOpacity(level: level))) }
        guard let opacity = ActivityGrid.opacity(level: level, increasedContrast: increasedContrast, dark: colorScheme == .dark) else {
            return AnyShapeStyle(.fill.secondary)
        }
        return AnyShapeStyle(Color.green.opacity(opacity))
    }
}
