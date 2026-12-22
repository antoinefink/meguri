import Activity
import DesignSystem
import SwiftUI

/// A selected day contributes an anchor only while it is drawn. Scrolling moves the anchor
/// without rebuilding the squares or copying their frame into observable selection state.
nonisolated struct StatsActivityCalloutPreference: PreferenceKey {
    nonisolated struct Selection {
        let bounds: Anchor<CGRect>
        let day: CGRect
        let details: ActivityDayDetails
        let pinned: Bool
        let showInBrowse: (() -> Void)?
    }

    static var defaultValue: Selection? { nil }

    static func reduce(value: inout Selection?, nextValue: () -> Selection?) {
        value = nextValue() ?? value
    }
}

/// N25.8: over the visible page, within the Activity box's content width, never on the day.
struct StatsActivityCalloutOverlay: View {
    let selection: StatsActivityCalloutPreference.Selection?
    @Environment(\.layoutDirection) private var layoutDirection

    var body: some View {
        GeometryReader { proxy in
            if let selection {
                let grid = proxy[selection.bounds]
                let day = selection.day.offsetBy(dx: grid.minX, dy: grid.minY)
                if CGRect(origin: .zero, size: proxy.size).intersects(day) {
                    // Horizontal positions are local to the box; vertical positions use the page.
                    let localDay = day.offsetBy(dx: -grid.minX, dy: 0)
                    let container = CGSize(width: grid.width, height: proxy.size.height)
                    ActivityDayCallout(details: selection.details, showInBrowse: selection.showInBrowse,
                                       actionIdentifier: "stats.box.activity.showInBrowse",
                                       maximumWidth: max(0, grid.width - 2 * Spacing.xSmall))
                        .environment(\.layoutDirection, layoutDirection)
                        .fixedSize(horizontal: false, vertical: true)
                        .alignmentGuide(.leading) { dimensions in
                            -(grid.minX + StatsActivityBox.calloutOrigin(day: localDay, callout: dimensions.width,
                                                                         dimensions.height, in: container).x)
                        }
                        .alignmentGuide(.top) { dimensions in
                            -StatsActivityBox.calloutOrigin(day: localDay, callout: dimensions.width,
                                                            dimensions.height, in: container).y
                        }
                        .allowsHitTesting(selection.pinned)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
            }
        }
        .environment(\.layoutDirection, .leftToRight)
    }
}
