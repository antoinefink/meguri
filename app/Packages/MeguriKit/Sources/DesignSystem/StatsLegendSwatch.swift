import SwiftUI

/// A legend swatch: the series' colour, as the system legend draws it.
public struct StatsLegendSwatch: View {
    public init(color: StatsSeriesColor) { self.color = color }
    let color: StatsSeriesColor
    public static let side: CGFloat = 8

    public var body: some View {
        Circle()
            .fill(color.color)
            .frame(width: Self.side, height: Self.side)
            .accessibilityHidden(true)
    }
}
