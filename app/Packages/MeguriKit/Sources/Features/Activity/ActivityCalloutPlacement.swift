import CoreGraphics

public nonisolated enum ActivityCalloutPlacement {
    public enum Side: Sendable { case above, below }

    /// Outside the grid when possible; a short container can overflow rather than cover the day.
    public static func origin(day: CGRect, grid: CGRect, callout: CGSize, container: CGSize,
                              preferred: Side, margin: CGFloat) -> CGPoint {
        let top = max(0, grid.minY - margin)
        let bottom = max(0, container.height - grid.maxY - margin)
        let aboveFits = top >= callout.height
        let belowFits = bottom >= callout.height
        let below: Bool
        if aboveFits && belowFits { below = preferred == .below }
        else if aboveFits || belowFits { below = belowFits }
        else { below = bottom == top ? preferred == .below : bottom > top }
        let x = min(max(margin, day.midX - callout.width / 2), max(margin, container.width - margin - callout.width))
        let y: CGFloat
        if below {
            y = max(day.maxY + margin, min(grid.maxY + margin, container.height - margin - callout.height))
        } else {
            y = min(day.minY - margin - callout.height, max(margin, grid.minY - margin - callout.height))
        }
        return CGPoint(x: x, y: y)
    }
}
