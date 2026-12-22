import DesignSystem
import SwiftUI

/// N14.11's shared day details. Only its action joins the accessibility tree.
public struct ActivityDayCallout: View {
    public let details: ActivityDayDetails
    private let showInBrowse: (() -> Void)?
    private let actionIdentifier: String
    private static let minimumWidth: CGFloat = 220
    private static let barHeight: CGFloat = 4
    private static let minimumSegment: CGFloat = 2

    public init(details: ActivityDayDetails, showInBrowse: (() -> Void)? = nil,
                actionIdentifier: String = "home.activity.showInBrowse") {
        self.details = details
        self.showInBrowse = showInBrowse
        self.actionIdentifier = actionIdentifier
    }

    private var rows: [(name: String, count: Int, color: StatsSeriesColor)] {
        [(String(localized: "activity.day.new", bundle: .module, locale: details.locale), details.new, .new),
         (String(localized: "activity.day.learning", bundle: .module, locale: details.locale), details.learning, .learning),
         (String(localized: "activity.day.review", bundle: .module, locale: details.locale), details.review, .mature)]
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Spacing.xSmall) {
            VStack(alignment: .leading, spacing: Spacing.xxSmall) {
                Text(verbatim: details.title).font(.caption).foregroundStyle(.secondary)
                Text(verbatim: details.headline).font(.headline).monospacedDigit()
                if details.total > 0 {
                    splitBar
                    Grid(alignment: .leading, horizontalSpacing: Spacing.xSmall, verticalSpacing: Spacing.xxSmall) {
                        ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                            GridRow {
                                StatsLegendSwatch(color: row.color)
                                Text(verbatim: row.name)
                                Text(verbatim: row.count.formatted(.number.locale(details.locale)))
                                    .monospacedDigit().gridColumnAlignment(.trailing)
                                    .frame(maxWidth: .infinity, alignment: .trailing)
                            }
                            .foregroundStyle(row.count == 0 ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
                        }
                    }
                    .font(.caption)
                }
            }
            .accessibilityHidden(true)
            if details.total > 0, let showInBrowse {
                Button(action: showInBrowse) { Text("activity.day.showInBrowse", bundle: .module) }
                    .font(.caption)
                    .controlSize(.small)
                    .accessibilityIdentifier(actionIdentifier)
            }
        }
        .frame(minWidth: Self.minimumWidth, alignment: .leading)
        .padding(Spacing.xSmall)
        .materialPanel(in: Radius.rounded(Radius.small))
    }

    private var splitBar: some View {
        let segments = rows.filter { $0.count > 0 }
        return GeometryReader { proxy in
            let gap = Spacing.xxSmall / 2
            let available = max(0, proxy.size.width - CGFloat(max(0, segments.count - 1)) * gap)
            let widths = Self.widths(segments.map { $0.count }, available: available)
            HStack(spacing: gap) {
                ForEach(Array(segments.enumerated()), id: \.offset) { index, segment in
                    Capsule().fill(segment.color.color).frame(width: widths[index])
                }
            }
        }
        .frame(height: Self.barHeight)
    }

    private static func widths(_ counts: [Int], available: CGFloat) -> [CGFloat] {
        var widths = [CGFloat](repeating: 0, count: counts.count)
        var remaining = Array(counts.indices)
        var room = available
        while !remaining.isEmpty {
            let sum = remaining.reduce(0) { $0 + counts[$1] }
            let small = remaining.filter { room * CGFloat(counts[$0]) / CGFloat(max(1, sum)) < minimumSegment }
            if small.isEmpty {
                for index in remaining { widths[index] = room * CGFloat(counts[index]) / CGFloat(max(1, sum)) }
                break
            }
            for index in small { widths[index] = minimumSegment; room -= minimumSegment }
            remaining.removeAll { small.contains($0) }
        }
        return widths
    }
}
