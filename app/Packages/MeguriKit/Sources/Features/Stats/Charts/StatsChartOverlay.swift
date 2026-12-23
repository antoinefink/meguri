import Charts
import DesignSystem
import SwiftUI

/// What a plot draws over its marks (`StatsChartMarks`): the selection's rule and callout (S8.3),
/// the markers, the pointer and touch, the accessibility elements (S15), or the phase's progress
/// or line. It observes the selection, so a hover redraws this and not the marks.
struct StatsChartOverlay: View {
    let box: String
    let data: StatsChartData
    let phase: StatsPlotPhase
    let isReady: Bool
    let options: StatsPlotOptions
    let format: StatsChartFormat
    let proxy: ChartProxy
    @Binding var selection: StatsChartSelection
    let showInBrowse: ((Int) -> Void)?
    /// Gives the plot the keyboard, after a click.
    let focus: () -> Void

    @Environment(\.statsScrolling) private var scrolling
    #if os(iOS)
    /// A hold under way, and when the last one ended: the tap that the same lift ends, whenever
    /// SwiftUI delivers it, must not clear what the hold chose.
    @State private var holding = false
    @State private var holdEnded: Date?
    #endif

    var body: some View {
        GeometryReader { geometry in
            if let anchor = proxy.plotFrame {
                let plot = geometry[anchor]
                ZStack(alignment: .topLeading) {
                    if isReady {
                        selectionRule(plot: plot)
                        markers(plot: plot)
                        if options.interactive {
                            interactionLayer(plot: plot)
                        }
                        if options.accessible {
                            StatsAccessibilityBins(data: data, format: format, browse: showInBrowse)
                                .equatable()
                                .frame(width: plot.width, height: plot.height)
                                .offset(x: plot.minX, y: plot.minY)
                        }
                        if options.callout {
                            callout(plot: plot, in: geometry.size)
                        }
                    } else {
                        phaseView
                            .frame(width: plot.width, height: plot.height)
                            .offset(x: plot.minX, y: plot.minY)
                    }
                }
            }
        }
    }

    /// The selected bin's rule (S8.3), over the marks and under the callout.
    @ViewBuilder private func selectionRule(plot: CGRect) -> some View {
        if let bin = selection.bin, data.bins.indices.contains(bin), let position = proxy.position(forX: StatsChartPlot.id(bin)) {
            let x = plot.minX + position
            Path { path in
                path.move(to: CGPoint(x: x, y: plot.minY))
                path.addLine(to: CGPoint(x: x, y: plot.maxY))
            }
            .stroke(Color.secondary, lineWidth: 1)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    /// The markers (Retrievability's desired retention): a dashed vertical rule in the label
    /// colour across the plot, between bins where the value falls inside one.
    @ViewBuilder private func markers(plot: CGRect) -> some View {
        if !data.markers.isEmpty, let first = proxy.position(forX: StatsChartPlot.id(0)) {
            let step = data.bins.count > 1 ? (proxy.position(forX: StatsChartPlot.id(1)) ?? first) - first : plot.width
            ForEach(data.markers) { marker in
                if let position = marker.position {
                    let x = plot.minX + CGFloat(StatsMarker.x(position, firstCenter: Double(first), step: Double(step)))
                    Path { path in
                        path.move(to: CGPoint(x: x, y: plot.minY))
                        path.addLine(to: CGPoint(x: x, y: plot.maxY))
                    }
                    .stroke(marker.color.color, style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
                }
            }
        }
    }

    @ViewBuilder private var phaseView: some View {
        switch phase {
        case let .loading(fraction):
            Group {
                if let fraction {
                    ProgressView(value: min(max(fraction, 0), 1))
                        .frame(maxWidth: 160)
                } else {
                    DelayedProgressView(Text("Loading Statistics", bundle: .module))
                }
            }
            .controlSize(.small)
        case let .message(text, detail):
            VStack(spacing: Spacing.xxSmall) {
                Text(text)
                    .font(.subheadline)
                if let detail {
                    Text(detail)
                        .font(.footnote)
                }
            }
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .padding(.horizontal, Spacing.medium)
        case .ready:
            // Ready with no bins: nothing to draw yet.
            EmptyView()
        }
    }

    private func bin(at x: CGFloat, plot: CGRect) -> Int? {
        guard let id: String = proxy.value(atX: min(max(x, plot.minX), plot.maxX - 1) - plot.minX, as: String.self) else { return nil }
        return StatsChartPlot.bin(id)
    }

    private func interactionLayer(plot: CGRect) -> some View {
        Rectangle()
            .fill(.clear)
            .contentShape(Rectangle())
            .frame(width: plot.width, height: plot.height)
            .offset(x: plot.minX, y: plot.minY)
            #if os(macOS)
            // Mac: the pointer shows the callout; a click pins it; a double-click
            // runs Show in Browse (S8.3, S8.4).
            .onContinuousHover(coordinateSpace: .local) { phase in
                guard !selection.pinned, !scrolling.active else { return }
                switch phase {
                case let .active(location):
                    let hovered = bin(at: location.x + plot.minX, plot: plot)
                    if hovered != selection.bin { selection.bin = hovered }
                case .ended:
                    if selection.bin != nil { selection.bin = nil }
                }
            }
            .gesture(SpatialTapGesture(count: 2, coordinateSpace: .local).onEnded { value in
                guard let bin = bin(at: value.location.x + plot.minX, plot: plot) else { return }
                selection = StatsChartSelection(bin: bin, pinned: true)
                browse(bin)
            })
            .simultaneousGesture(SpatialTapGesture(coordinateSpace: .local).onEnded { value in
                selection = StatsChartSelection(bin: bin(at: value.location.x + plot.minX, plot: plot), pinned: true)
                focus()
            })
            #else
            // Touch: hold, then drag along the plot. A UIKit long press, so the
            // scroll view's pan wins a swipe that moves first and the press
            // wins a finger held still (S8.3: a plain swipe still scrolls).
            // The selection stays after the finger lifts, so the callout's
            // button can be tapped. Reviews Over Time also selects on a short tap.
            .gesture(StatsHoldGesture { location in
                holding = true
                selection = StatsChartSelection(bin: bin(at: location.x + plot.minX, plot: plot), pinned: true)
            } ended: {
                if holding { holdEnded = Date() }
                holding = false
            })
            .simultaneousGesture(SpatialTapGesture(coordinateSpace: .local).onEnded { value in
                let afterHold = holding || holdEnded.map { Date().timeIntervalSince($0) < 0.5 } == true
                guard !afterHold else { return }
                if box == StatsBoxID.reviewsOverTime.rawValue {
                    selection = StatsChartSelection(bin: bin(at: value.location.x + plot.minX, plot: plot), pinned: true)
                } else {
                    selection = .none
                }
            })
            #endif
            .accessibilityHidden(true)
    }

    @ViewBuilder private func callout(plot: CGRect, in size: CGSize) -> some View {
        if let bin = selection.bin, data.bins.indices.contains(bin), let x = proxy.position(forX: StatsChartPlot.id(bin)) {
            let ruleX = plot.minX + x
            let leading = ruleX > plot.midX
            StatsChartCallout(
                box: box,
                title: format.name(data, bin: bin),
                rows: format.calloutRows(data, bin: bin),
                showInBrowse: data.browsable.contains(bin) && showInBrowse != nil && selection.pinned ? { browse(bin) } : nil
            )
            // Its own size, but never wider than the chart: on a narrow box or at a large text
            // size its lines wrap rather than run off the screen (N25.6).
            .fixedSize(horizontal: false, vertical: true)
            .alignmentGuide(.leading) { dimensions in
                // Beside the rule, never over it: to its right in the left half,
                // to its left in the right half, kept inside the chart.
                let width = dimensions.width
                let gap = Spacing.xSmall
                let origin = leading ? ruleX - gap - width : ruleX + gap
                return -min(max(origin, 0), max(0, size.width - width))
            }
            .alignmentGuide(.top) { _ in -plot.minY }
            // A hovering pointer passes through, so the callout never takes the
            // hover from the plot under it; a pinned one takes its button's click.
            .allowsHitTesting(selection.pinned)
            .accessibilityHidden(true)
        }
    }

    private func browse(_ bin: Int) {
        guard data.browsable.contains(bin) else { return }
        showInBrowse?(bin)
    }
}
