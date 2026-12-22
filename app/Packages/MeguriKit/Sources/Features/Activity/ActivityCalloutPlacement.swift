import CoreGraphics

public nonisolated enum ActivityCalloutPlacement {
    public enum Side: Sendable { case above, below, beside }

    /// Outside the grid when possible; a short container can overflow rather than cover the day.
    public static func origin(day: CGRect, grid: CGRect, callout: CGSize, container: CGSize,
                              preferred: Side, margin: CGFloat) -> CGPoint {
        // A panel wider than the page starts at its edge; it must still avoid the day.
        let insetX = min(margin, max(0, (container.width - callout.width) / 2))
        let pageMaxX = max(insetX, container.width - insetX - callout.width)
        // Keep a panel that fits within the grid's physical left and right edges.
        let gridMinX = max(insetX, grid.minX)
        let gridMaxX = min(pageMaxX, grid.maxX - callout.width)
        let fitsGrid = grid.width >= callout.width && gridMinX <= gridMaxX
        let minX = fitsGrid ? gridMinX : insetX
        let maxX = fitsGrid ? gridMaxX : pageMaxX
        let x = min(max(minX, day.midX - callout.width / 2), maxX)
        let maxY = container.height - margin - callout.height
        func beside() -> CGPoint? {
            let left = day.minX - margin - callout.width, right = day.maxX + margin
            let fitsLeft = left >= minX, fitsRight = right <= maxX
            let y = min(max(margin, day.minY - margin), max(margin, maxY))
            if fitsLeft && (day.midX > container.width / 2 || !fitsRight) { return CGPoint(x: left, y: y) }
            if fitsRight { return CGPoint(x: right, y: y) }
            return nil
        }
        if preferred == .beside, let origin = beside() { return origin }

        // Home prefers to clear the whole grid. A scrolled grid may extend past either
        // edge of the page, so fall back to the room around the selected day itself.
        let aboveGrid = grid.minY - margin - callout.height
        let belowGrid = grid.maxY + margin
        if preferred != .beside {
            let aboveFits = aboveGrid >= margin && aboveGrid + callout.height <= day.minY - margin
            let belowFits = belowGrid <= maxY && belowGrid >= day.maxY + margin
            if belowFits && (preferred == .below || !aboveFits) { return CGPoint(x: x, y: belowGrid) }
            if aboveFits { return CGPoint(x: x, y: aboveGrid) }
        }
        let aboveDay = day.minY - margin - callout.height
        let belowDay = day.maxY + margin
        let aboveFits = aboveDay >= margin, belowFits = belowDay <= maxY
        if belowFits && (preferred != .above || !aboveFits) {
            return CGPoint(x: x, y: preferred == .beside ? belowDay : max(belowDay, min(belowGrid, maxY)))
        }
        if aboveFits { return CGPoint(x: x, y: preferred == .beside ? aboveDay : min(aboveDay, max(margin, aboveGrid))) }
        if let origin = beside() { return origin }

        // No side can contain the whole panel. Overflow on the roomier vertical side,
        // keeping a gap from the day even in a very short page.
        let top = day.minY - margin, bottom = container.height - day.maxY - margin
        let below = bottom == top ? preferred != .above : bottom > top
        return CGPoint(x: x, y: below ? belowDay : aboveDay)
    }
}
