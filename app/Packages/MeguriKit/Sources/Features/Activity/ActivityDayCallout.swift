import DesignSystem
import SwiftUI

/// N14.11's shared day details. Only its action joins the accessibility tree.
public struct ActivityDayCallout: View {
    public let details: ActivityDayDetails
    private let showInBrowse: (() -> Void)?
    private let actionIdentifier: String
    private let maximumWidth: CGFloat
    private static let minimumWidth: CGFloat = 220
    private static let barHeight: CGFloat = 4
    private static let minimumSegment: CGFloat = 2

    public init(details: ActivityDayDetails, showInBrowse: (() -> Void)? = nil,
                actionIdentifier: String = "home.activity.showInBrowse", maximumWidth: CGFloat = .infinity) {
        self.details = details
        self.showInBrowse = showInBrowse
        self.actionIdentifier = actionIdentifier
        self.maximumWidth = maximumWidth
    }

    private var rows: [(name: String, count: Int, color: StatsSeriesColor)] {
        [(String(localized: "activity.day.new", bundle: .module, locale: details.locale), details.new, .new),
         (String(localized: "activity.day.learning", bundle: .module, locale: details.locale), details.learning, .learning),
         (String(localized: "activity.day.review", bundle: .module, locale: details.locale), details.review, .mature)]
    }

    public var body: some View {
        ActivityDayCalloutLayout(maximumWidth: maximumWidth) {
            content
        }
        .materialPanel(in: Radius.rounded(Radius.small))
    }

    private var content: some View {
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
                                    .fixedSize(horizontal: false, vertical: true)
                                Text(verbatim: row.count.formatted(.number.locale(details.locale)))
                                    .monospacedDigit().gridColumnAlignment(.trailing)
                                    .fixedSize(horizontal: true, vertical: true)
                                    .layoutPriority(1)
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
                Button(action: showInBrowse) {
                    Text("activity.day.showInBrowse", bundle: .module)
                        .fixedSize(horizontal: false, vertical: true)
                }
                    .font(.caption)
                    .controlSize(.small)
                    .accessibilityIdentifier(actionIdentifier)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(minWidth: min(Self.minimumWidth, max(0, maximumWidth - 2 * Spacing.xSmall)), alignment: .leading)
        .padding(Spacing.xSmall)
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

/// The callout's ideal width, or the maximum width with wrapped text when that is smaller.
private struct ActivityDayCalloutLayout: Layout {
    let maximumWidth: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        let width = max(0, min(maximumWidth, proposal.width ?? .infinity, content.sizeThatFits(.unspecified).width))
        let size = content.sizeThatFits(ProposedViewSize(width: width, height: nil))
        return CGSize(width: width, height: size.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
    }
}
