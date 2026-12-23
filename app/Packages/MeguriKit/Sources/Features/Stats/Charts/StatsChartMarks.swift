import Charts
import DesignSystem
import SwiftUI

/// A plot's marks, scales, axes and legend (`StatsChartPlot`), with what is drawn over them.
///
/// Equatable on everything the marks are made of, and apart from the selection but for the bin
/// the bars fade around: a hover redraws the rule and the callout (`StatsChartOverlay`, which
/// observes the selection itself) and rebuilds the marks only of a chart whose bars fade
/// (R2078, R2079). `overlay` is a closure, so it is compared by what it is made of: the
/// selection's binding must read its source each time (the model or a state, or a constant that
/// never changes), and Show in Browse is one action for the chart's life, compared by presence as
/// `StatsAccessibilityBins` does.
struct StatsChartMarks<Overlay: View>: View, Equatable {
    let box: String
    let data: StatsChartData
    let phase: StatsPlotPhase
    let isReady: Bool
    let size: StatsPlotSize
    let options: StatsPlotOptions
    let domain: ClosedRange<Double>
    let segments: [StatsSegment]
    let topBarSeries: [Int: Int]
    let topSeries: Int?
    let barWidthIsFixed: Bool
    /// Draws a hairline between stacked series.
    let separated: Bool
    let increasedContrast: Bool
    /// An accessibility text size: fewer axis labels.
    let largeText: Bool
    let format: StatsChartFormat
    /// The selected bin, which keeps its opacity while the other bars fade; nil fades none.
    let fadedAround: Int?
    /// Whether the overlay offers Show in Browse.
    let offersBrowse: Bool
    @ViewBuilder let overlay: (ChartProxy) -> Overlay

    /// The domain, the segments and the bars' width follow from the data and the phase.
    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.box == rhs.box && lhs.fadedAround == rhs.fadedAround && lhs.phase == rhs.phase && lhs.size == rhs.size && lhs.options == rhs.options
            && lhs.separated == rhs.separated && lhs.increasedContrast == rhs.increasedContrast && lhs.largeText == rhs.largeText
            && lhs.offersBrowse == rhs.offersBrowse && lhs.format.writesAs(rhs.format) && lhs.data == rhs.data
    }

    var body: some View {
        chart
            .chartPlotStyle { $0.frame(height: size.height) }
            .chartYScale(domain: domain)
            .chartXScale(domain: binIDs)
            .chartForegroundStyleScale(domain: data.legendNames, range: legendColors)
            .chartLegend(position: .bottom, alignment: .leading)
            .chartLegend(options.legend ? .automatic : .hidden)
            .chartXAxis { xAxis }
            .chartXAxis(options.xAxis ? .automatic : .hidden)
            .chartYAxis { yAxis }
            .chartOverlay { proxy in overlay(proxy) }
    }

    /// The separator between two stacked segments with Differentiate Without Colour, in data
    /// units: about 1.5 points of the plot's fixed height (N25.12's separating lines).
    private var segmentGap: Double { (domain.upperBound - domain.lowerBound) * 1.5 / size.height }

    /// Bin ids: categories, so bars sit in bands and lines join their centres.
    private var binIDs: [String] {
        isReady ? data.bins.indices.map(StatsChartPlot.id) : [StatsChartPlot.placeholderID]
    }

    private var legendColors: [Color] {
        data.legend.map { $0.color.color(increasedContrast: increasedContrast) }
    }

    private var fadedOpacity: Double { increasedContrast ? 0.5 : 0.3 }

    private func opacity(at bin: Int) -> Double {
        guard let selected = fadedAround else { return 1 }
        return selected == bin ? 1 : fadedOpacity
    }

    // MARK: Marks

    private var chart: some View {
        Chart {
            if isReady {
                stacked
                bands
                singles
                rules
            } else {
                // No values yet: one invisible mark per legend entry keeps the
                // system legend and the axes in place (S10.3).
                ForEach(data.legendNames, id: \.self) { name in
                    PointMark(x: .value("Period", StatsChartPlot.placeholderID), y: .value("Value", 0))
                        .foregroundStyle(by: .value("Series", name))
                        .opacity(0)
                        .accessibilityHidden(true)
                }
            }
        }
    }

    @ChartContentBuilder private var stacked: some ChartContent {
        ForEach(segments, id: \.self) { segment in
            let series = data.series[segment.series]
            switch series.mark {
            case .stackedArea:
                // Every bin with a value, zeros included, so a band never joins
                // across a zero or a gap. The bands touch; with Differentiate Without Colour each
                // band but the top keeps a separator above it.
                let gap = separated && segment.series != topSeries ? min(segmentGap, (segment.upper - segment.lower) / 2) : 0
                AreaMark(
                    x: .value("Period", StatsChartPlot.id(segment.bin)),
                    yStart: .value("From", segment.lower),
                    yEnd: .value("To", max(segment.lower, segment.upper - gap)),
                    series: .value("Piece", "\(series.id)#\(segment.piece)")
                )
                .foregroundStyle(by: .value("Series", series.name))
                .accessibilityHidden(true)
            default:
                if segment.upper > segment.lower {
                    // The segments of a stack touch with square corners, so the
                    // stack reads as one bar; only Differentiate Without Colour
                    // separates them (never more than half a thin segment, so it
                    // never vanishes).
                    let gap = separated && topBarSeries[segment.bin] != segment.series ? min(segmentGap, (segment.upper - segment.lower) / 2) : 0
                    BarMark(
                        x: .value("Period", StatsChartPlot.id(segment.bin)),
                        yStart: .value("From", segment.lower),
                        yEnd: .value("To", max(segment.lower, segment.upper - gap)),
                        width: barWidth
                    )
                    .cornerRadius(0)
                    .foregroundStyle(by: .value("Series", series.name))
                    .opacity(opacity(at: segment.bin))
                    .accessibilityHidden(true)
                }
            }
        }
        // Reviews Due's Overdue bar is labelled on the plot with its count (S7.9).
        ForEach(data.bins.indices.filter { data.bins[$0] == .overdue && data.stackTotal(at: $0) > 0 }, id: \.self) { bin in
            RuleMark(x: .value("Period", StatsChartPlot.id(bin)), yStart: .value("From", 0), yEnd: .value("To", data.stackTotal(at: bin)))
                // Clear, not transparent: an invisible mark would hide its annotation too.
                .foregroundStyle(Color.clear)
                .annotation(position: .top, spacing: Spacing.xxSmall) {
                    Text(verbatim: format.count(data.stackTotal(at: bin)))
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                .accessibilityHidden(true)
        }
    }

    /// The bands between two lines, under them: a soft tint of the band's colour, at the faded
    /// opacity a chart's other bars take (more with Increase Contrast). With Differentiate
    /// Without Colour it keeps its fill: its edges are the two lines, which differ in more
    /// than colour (solid and dashed), and the legend and the callout name it.
    @ChartContentBuilder private var bands: some ChartContent {
        ForEach(data.bands) { band in
            ForEach(Array(data.bandPieces(band).enumerated()), id: \.offset) { index, piece in
                ForEach(piece, id: \.bin) { point in
                    AreaMark(
                        x: .value("Period", StatsChartPlot.id(point.bin)),
                        yStart: .value("From", point.lower),
                        yEnd: .value("To", point.upper),
                        series: .value("Piece", "\(band.id)#\(index)")
                    )
                    .foregroundStyle(band.color.color.opacity(fadedOpacity))
                    .accessibilityHidden(true)
                }
            }
        }
    }

    @ChartContentBuilder private var singles: some ChartContent {
        ForEach(data.series.filter { $0.mark == .bar }) { series in
            ForEach(Array(series.values.enumerated()).filter { $0.element != nil }, id: \.offset) { bin, value in
                // Flat, as the stacked bars are (one bar style on the page).
                BarMark(x: .value("Period", StatsChartPlot.id(bin)), y: .value("Value", value ?? 0), width: barWidth)
                    .cornerRadius(0)
                    .foregroundStyle(by: .value("Series", series.name))
                    .opacity(opacity(at: bin))
                    .accessibilityHidden(true)
            }
        }
        ForEach(data.series.filter(\.isLine)) { series in
            if case let .line(dashed, points) = series.mark {
                // A line of fewer than three values shows its points (S8.5).
                lineContent(series, dashed: dashed, points: points || series.values.count(where: { $0 != nil }) < 3)
            }
        }
    }

    /// A line: a nil value breaks it; an open point is drawn as a ring and left out (S7.2).
    @ChartContentBuilder private func lineContent(_ series: StatsSeries, dashed: Bool, points: Bool) -> some ChartContent {
        let pieces = StatsChartPlot.linePieces(series)
        // A series the legend leaves out (Knowledge's Known, the top edge of its bands) is not in
        // the legend's colour scale: it takes its own colour.
        let listed = data.legendNames.contains(series.name)
        let color = series.color.color(increasedContrast: increasedContrast)
        ForEach(pieces, id: \.self) { piece in
            ForEach(piece.bins, id: \.self) { bin in
                let line = LineMark(
                    x: .value("Period", StatsChartPlot.id(bin)),
                    y: .value("Value", series.values[bin] ?? 0),
                    series: .value("Piece", "\(series.id)#\(piece.index)")
                )
                .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round, dash: dashed ? [4, 3] : []))
                .accessibilityHidden(true)
                if listed {
                    line.foregroundStyle(by: .value("Series", series.name))
                } else {
                    line.foregroundStyle(color)
                }
                if points || piece.bins.count == 1 {
                    let point = PointMark(x: .value("Period", StatsChartPlot.id(bin)), y: .value("Value", series.values[bin] ?? 0))
                        .symbolSize(30)
                        .accessibilityHidden(true)
                    if listed {
                        point.foregroundStyle(by: .value("Series", series.name))
                    } else {
                        point.foregroundStyle(color)
                    }
                }
            }
        }
        ForEach(Array(series.openPoints).filter { series.values.indices.contains($0) && series.values[$0] != nil }, id: \.self) { bin in
            PointMark(x: .value("Period", StatsChartPlot.id(bin)), y: .value("Value", series.values[bin] ?? 0))
                .symbol { StatsOpenPoint(color: series.color.color) }
                .accessibilityHidden(true)
        }
    }

    @ChartContentBuilder private var rules: some ChartContent {
        ForEach(data.rules) { rule in
            RuleMark(y: .value("Value", rule.value))
                .foregroundStyle(by: .value("Series", rule.name))
                .lineStyle(StrokeStyle(lineWidth: 1, dash: [4, 3]))
                .accessibilityHidden(true)
        }
    }

    /// Bars fill their band; with fewer than three bins holding data they keep a
    /// fixed width instead (S8.5).
    private var barWidth: MarkDimension {
        barWidthIsFixed ? .fixed(18) : .ratio(0.8)
    }

    // MARK: Axes

    @AxisContentBuilder private var xAxis: some AxisContent {
        if isReady {
            // Fewer labels at the accessibility sizes, so they never collide.
            let labels = format.labelledBins(data.bins, maximum: largeText ? max(2, size.axisLabels / 2 - 1) : size.axisLabels)
            AxisMarks(values: labels.keys.sorted().map(StatsChartPlot.id)) { value in
                AxisValueLabel {
                    if let id = value.as(String.self), let bin = StatsChartPlot.bin(id), let label = labels[bin] {
                        Text(verbatim: label)
                    }
                }
            }
        } else {
            // A blank label keeps the axis row's height (S8.5: the box keeps its size).
            AxisMarks(values: [StatsChartPlot.placeholderID]) { _ in
                AxisValueLabel { Text(verbatim: " ") }
            }
        }
    }

    @AxisContentBuilder private var yAxis: some AxisContent {
        if isReady {
            AxisMarks(position: .trailing, values: yAxisValues) { value in
                AxisGridLine()
                AxisValueLabel {
                    if let number = value.as(Double.self) {
                        Text(verbatim: format.axisValue(number, unit: data.unit))
                            .frame(minWidth: options.yLabelWidth, alignment: .leading)
                    }
                }
            }
        } else {
            AxisMarks(position: .trailing, values: [0.0]) { _ in
                AxisValueLabel { Text(verbatim: " ").frame(minWidth: options.yLabelWidth, alignment: .leading) }
            }
        }
    }

    /// About four values (three in a small box); whole numbers on a small
    /// count axis, never "0.5 reviews".
    private var yAxisValues: AxisMarkValues {
        if data.unit == .count, domain.upperBound <= 10 {
            let step = domain.upperBound <= 5 ? 1.0 : 2.0
            return .stride(by: step)
        }
        return .automatic(desiredCount: size == .regular ? 3 : 4)
    }
}
