import DesignSystem
import Foundation

// The chart system's input (plan U295). The page model (U294) and, through it,
// the core's parts (U103, U292) fill these values; the chart system only draws
// them. Bins arrive already made (S4 is the model's): the chart names them,
// labels the axis and stacks the series.

/// What one bin of a chart stands for: the x category, named in the callout,
/// on the axis and in the accessibility elements (S8.3, S8.7, P18.5).
nonisolated public enum StatsPeriod: Hashable, Sendable {
    /// One day, by the date of the day (`stats/history-reads` H1).
    case day(Date)
    /// Seven days from `start`, the system's first weekday (S4.1).
    case week(start: Date)
    /// A calendar month, by any date inside it.
    case month(Date)
    /// An hour of the day, 0 to 23 (Time of Day).
    case hour(Int)
    /// A value bin that its section names, such as "1–3 days" or "40%–50%".
    case bucket(String)
    /// Reviews Due's bar of overdue cards (S4.2).
    case overdue
    /// Reviews Due's last bar, past the 24th month (S4.2).
    case later
}

/// How a series is drawn.
nonisolated public enum StatsMark: Hashable, Sendable {
    /// A segment of a bar stacked from the baseline, in series order.
    case stackedBar
    /// A bar from zero, not stacked (a single measure).
    case bar
    /// A line; `dashed` for a reference such as Studied, `points` to mark every
    /// value. A line of fewer than three values always shows its points (S8.5).
    case line(dashed: Bool = false, points: Bool = false)
    /// A band of an area stacked from the baseline, with a thin separating line
    /// above the band below it (Cards Over Time, S7.6). Bins with no value break it.
    case stackedArea
}

/// The unit of a chart's values: how the axis, the callout and Copy Values write them.
nonisolated public enum StatsValueUnit: Hashable, Sendable {
    /// A count of cards or reviews.
    case count
    /// A duration in seconds.
    case duration
    /// A fraction from 0 to 1, written as a percentage.
    case fraction
}

/// Where the y axis starts.
nonisolated public enum StatsYScale: Hashable, Sendable {
    /// From zero (bars, areas, counts).
    case zero
    /// From zero to just above the highest value, so a chart of slowly growing levels keeps
    /// its height (Knowledge Over Time, S7.1).
    case zeroFitted
    /// A fraction axis from `lower` to 100%, extended down when a value is
    /// lower (Retention, S7.2: 70% to 100%).
    case fraction(lower: Double)
}

/// One series of a chart, aligned with its bins.
nonisolated public struct StatsSeries: Identifiable, Hashable, Sendable {
    public var id: String
    /// The localized name the legend, the callout and VoiceOver read.
    public var name: String
    public var color: StatsSeriesColor
    public var mark: StatsMark
    /// One value per bin, in bin order; nil where the bin has no value, which
    /// breaks a line (S7.2) or an area and counts as zero in a stack.
    public var values: [Double?]
    /// Bins whose point is drawn open and left out of the line: a rate from too
    /// few reviews to trust (S7.2's fewer than 20).
    public var openPoints: IndexSet
    /// The values already written, per bin, where the callout says more than the value in the
    /// chart's unit (Answers' share with its count, "61.2% (9,718)"); nil writes `values`.
    public var valueTexts: [String?]?
    /// Per bin, the number the callout, Copy Values and the Audio Graph give in place of the
    /// drawn value, where rounding each value alone would not add up (Knowledge's Short-term is
    /// the rounded Known less the rounded Long-term, S7.1).
    public var writtenValues: [Double?]?

    public init(
        id: String, name: String, color: StatsSeriesColor, mark: StatsMark,
        values: [Double?], openPoints: IndexSet = [], valueTexts: [String?]? = nil,
        writtenValues: [Double?]? = nil
    ) {
        self.valueTexts = valueTexts
        self.writtenValues = writtenValues
        self.id = id
        self.name = name
        self.color = color
        self.mark = mark
        self.values = values
        self.openPoints = openPoints
    }

    var isStacked: Bool {
        switch mark {
        case .stackedBar, .stackedArea: true
        case .bar, .line: false
        }
    }

    var isLine: Bool {
        if case .line = mark { return true }
        return false
    }
}

/// A dashed horizontal rule across the plot, named in the legend (the desired
/// retention, S7.2 and S7.12).
nonisolated public struct StatsRule: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var value: Double
    public var color: StatsSeriesColor

    public init(id: String, name: String, value: Double, color: StatsSeriesColor = .rule) {
        self.id = id
        self.name = name
        self.value = value
        self.color = color
    }
}

/// A dashed vertical rule at a place on the x axis that is not a bin, named in the legend:
/// Retrievability's desired retention among its 5% bins (S7.12). Minimal: one value on the bins'
/// own scale, drawn in the label colour like a horizontal rule.
nonisolated public struct StatsMarker: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    /// Where it stands, in bins from the first bin's leading edge (0) to the last bin's trailing
    /// edge (`bins.count`); nil draws nothing and keeps only its legend entry (a value not read yet).
    public var position: Double?
    /// The marked value as the callout writes it ("90.0%"), or nil to leave it out of the callout.
    public var valueText: String?
    public var color: StatsSeriesColor

    public init(id: String, name: String, position: Double?, valueText: String? = nil, color: StatsSeriesColor = .rule) {
        self.id = id
        self.name = name
        self.position = position
        self.valueText = valueText
        self.color = color
    }

    /// The position of `value` on an axis of `bins` equal bins from `lower` to `upper`, kept on
    /// the plot: 90% among twenty 5% bins from 0 to 100% stands at 18, the leading edge of
    /// the 90%–95% bin.
    public static func position(of value: Double, lower: Double, upper: Double, bins: Int) -> Double? {
        guard bins > 0, upper > lower, value.isFinite else { return nil }
        return min(max((value - lower) / (upper - lower) * Double(bins), 0), Double(bins))
    }

    /// The plot's x for a position, from the first bin's centre and the distance between two
    /// bins' centres: a band's leading edge is half a step before its centre.
    static func x(_ position: Double, firstCenter: Double, step: Double) -> Double {
        firstCenter + (position - 0.5) * step
    }
}

/// A band filled between two line series, named in the legend: Knowledge Over Time's likely
/// forgotten cards between Studied and Known (S7.1). Drawn under the lines in a soft tint of
/// its colour, only over bins where both lines have a value (a gap in either breaks it), with
/// straight joins between bins like the lines'.
nonisolated public struct StatsBand: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var color: StatsSeriesColor
    /// The series ids of its two edges.
    public var lower: String
    public var upper: String
    /// What the band stands for, for the Audio Graph's description (S15).
    public var spoken: String?

    public init(id: String, name: String, color: StatsSeriesColor, lower: String, upper: String, spoken: String? = nil) {
        self.id = id
        self.name = name
        self.color = color
        self.lower = lower
        self.upper = upper
        self.spoken = spoken
    }
}

/// A line of the callout that is not a drawn series, such as Reviews Due's
/// "Total by then" (S7.9) or a stack's total (S7.4): the running total lives
/// here, never on a second axis (S8.2).
nonisolated public struct StatsCalloutLine: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var values: [Double?]
    /// The line's own unit when it differs from the chart's (Retention's
    /// remembered and forgotten counts on a percentage chart); nil for the chart's.
    public var unit: StatsValueUnit?
    /// The line's values already written, per bin, where a value is more than one number
    /// (Knowledge's "Likely forgotten 547 (6.5%)", S7.1); nil writes `values` in the unit.
    public var texts: [String?]?
    /// The swatch of the line, where it is drawn (Knowledge's likely forgotten band); nil for none.
    public var color: StatsSeriesColor?

    public init(id: String, name: String, values: [Double?], unit: StatsValueUnit? = nil, texts: [String?]? = nil,
                color: StatsSeriesColor? = nil) {
        self.color = color
        self.id = id
        self.name = name
        self.values = values
        self.unit = unit
        self.texts = texts
    }

    /// The line's text at `bin`, or nil where it has no value.
    func text(at bin: Int, format: StatsChartFormat, unit chartUnit: StatsValueUnit) -> String? {
        guard values.indices.contains(bin), let value = values[bin] else { return nil }
        if let texts, texts.indices.contains(bin), let text = texts[bin] { return text }
        return format.value(value, unit: unit ?? chartUnit)
    }
}

/// Everything one plot draws. A chart with no bins draws nothing but its legend.
nonisolated public struct StatsChartData: Hashable, Sendable {
    public var bins: [StatsPeriod]
    /// Inclusive dates represented by a Reviews Over Time column, including partial periods.
    /// Other charts keep their existing period names.
    public var dateRanges: [Int: ClosedRange<Date>] = [:]
    /// In stack order from the baseline; the legend follows this order, then the rules.
    public var series: [StatsSeries]
    public var rules: [StatsRule]
    public var unit: StatsValueUnit
    public var yScale: StatsYScale
    public var calloutLines: [StatsCalloutLine]
    /// Bins that offer Show in Browse (S8.4); the box's caller runs it.
    public var browsable: IndexSet
    /// The Audio Graph's name for the y axis (P18.3: cards, reviews, minutes,
    /// percent); nil names it by the unit.
    public var unitName: String?
    /// Vertical rules at places on the x axis (Retrievability's desired retention), after the
    /// rules in the legend.
    public var markers: [StatsMarker]
    /// Bands between two of the line series, under the lines; in the legend after the series.
    public var bands: [StatsBand]
    /// The ids the legend shows, in order, where that is not every entry in the usual order
    /// (Knowledge Over Time: its bands from the axis up, then Studied; Known is their top edge).
    public var legendOrder: [String]?
    /// The ids of the callout's rows, in order; nil for the usual one.
    public var calloutOrder: [String]?

    public init(
        bins: [StatsPeriod], series: [StatsSeries], rules: [StatsRule] = [],
        unit: StatsValueUnit = .count, yScale: StatsYScale = .zero,
        calloutLines: [StatsCalloutLine] = [], browsable: IndexSet = [], unitName: String? = nil,
        markers: [StatsMarker] = [], bands: [StatsBand] = [], legendOrder: [String]? = nil, calloutOrder: [String]? = nil
    ) {
        self.legendOrder = legendOrder
        self.calloutOrder = calloutOrder
        self.markers = markers
        self.bands = bands
        self.bins = bins
        self.series = series
        self.rules = rules
        self.unit = unit
        self.yScale = yScale
        self.calloutLines = calloutLines
        self.browsable = browsable
        self.unitName = unitName
    }

    /// The series' definitions with no values: what a box draws while its data
    /// is loading, empty or failed, so its legend and size are already final (S10.3).
    public func skeleton() -> StatsChartData {
        var copy = self
        copy.bins = []
        copy.dateRanges = [:]
        copy.series = series.map { var s = $0; s.values = []; s.openPoints = []; s.valueTexts = nil; s.writtenValues = nil; return s }
        copy.calloutLines = []
        copy.browsable = []
        return copy
    }

    /// The value of `series` at `bin`, or nil.
    func value(_ series: StatsSeries, at bin: Int) -> Double? {
        series.values.indices.contains(bin) ? series.values[bin] : nil
    }

    /// How many bins hold a value above zero in any series.
    public var binsWithData: Int {
        bins.indices.count(where: { bin in series.contains { (value($0, at: bin) ?? 0) > 0 } })
    }

    /// Fewer than three bins with data: bars keep a fixed width and lines show
    /// their points (S8.5, S12.4).
    public var isSparse: Bool { binsWithData < 3 }

    /// Whether every series keeps to one colour family (S8.1).
    public var keepsOneFamily: Bool {
        StatsSeriesColor.keepsOneFamily(series.map(\.color) + bands.map(\.color) + rules.map(\.color) + markers.map(\.color))
    }

    /// The legend's entries: `legendOrder`'s, else the series in stack order, the bands, then
    /// the rules and the markers.
    public var legend: [(name: String, color: StatsSeriesColor)] {
        let all = series.map { ($0.id, $0.name, $0.color) } + bands.map { ($0.id, $0.name, $0.color) }
            + rules.map { ($0.id, $0.name, $0.color) } + markers.map { ($0.id, $0.name, $0.color) }
        let shown = legendOrder.map { order in order.compactMap { id in all.first { $0.0 == id } } } ?? all
        return shown.map { (name: $0.1, color: $0.2) }
    }

    public var legendNames: [String] { legend.map(\.name) }

    /// A band's runs of bins where both its edges have a value, each with the pair of values:
    /// a gap in either edge breaks the band, as it breaks the line.
    func bandPieces(_ band: StatsBand) -> [[(bin: Int, lower: Double, upper: Double)]] {
        guard let lower = series.first(where: { $0.id == band.lower }),
              let upper = series.first(where: { $0.id == band.upper }) else { return [] }
        var pieces: [[(bin: Int, lower: Double, upper: Double)]] = []
        var current: [(bin: Int, lower: Double, upper: Double)] = []
        for bin in bins.indices {
            if let low = value(lower, at: bin), let high = value(upper, at: bin) {
                current.append((bin, min(low, high), max(low, high)))
            } else if !current.isEmpty {
                pieces.append(current)
                current = []
            }
        }
        if !current.isEmpty { pieces.append(current) }
        return pieces
    }
}

// MARK: - Stacking and the y domain

/// One drawn piece of a stacked series: from `lower` to `upper` in data units.
nonisolated struct StatsSegment: Hashable, Sendable {
    var series: Int
    var bin: Int
    var lower: Double
    var upper: Double
    /// Which run of bins with a value an area's segment belongs to.
    var piece = 0
}

nonisolated extension StatsChartData {
    /// The number written for a series at a bin: its `writtenValues`, else the drawn value; nil
    /// where nothing is drawn.
    func written(_ series: StatsSeries, at bin: Int) -> Double? {
        guard let drawn = value(series, at: bin) else { return nil }
        return series.writtenValues.flatMap { $0.indices.contains(bin) ? $0[bin] : nil } ?? drawn
    }

    /// The stacked series' segments from the baseline, in series order. A nil
    /// value stacks as zero and draws nothing; in an area it breaks the band.
    func stackedSegments() -> [StatsSegment] {
        var segments: [StatsSegment] = []
        var pieces = Array(repeating: 0, count: series.count)
        for bin in bins.indices {
            var base = 0.0
            for (index, series) in series.enumerated() where series.isStacked {
                let known = value(series, at: bin)
                if known == nil, series.mark == .stackedArea {
                    pieces[index] += 1
                    continue
                }
                let value = max(0, known ?? 0)
                segments.append(StatsSegment(series: index, bin: bin, lower: base, upper: base + value, piece: pieces[index]))
                base += value
            }
        }
        return segments
    }

    /// The total of the stacked series at `bin`.
    func stackTotal(at bin: Int) -> Double {
        series.filter(\.isStacked).reduce(0) { $0 + max(0, value($1, at: bin) ?? 0) }
    }

    /// The y domain the plot draws, and the one its gaps are measured in.
    var yDomain: ClosedRange<Double> {
        let stacks = series.contains(where: \.isStacked) ? bins.indices.map { stackTotal(at: $0) } : []
        let singles = series.filter { !$0.isStacked }.flatMap { $0.values.compactMap { $0 } }
        let ruleValues = rules.map(\.value)
        let all = stacks + singles + ruleValues
        switch yScale {
        case .zero:
            return 0...StatsChartData.niceCeiling(all.max() ?? 0)
        case .zeroFitted:
            return 0...max(1, StatsChartData.fineCeiling((all.max() ?? 0) * 1.03))
        case let .fraction(lower):
            let lowest = all.min() ?? lower
            let floor = min(lower, (lowest * 20).rounded(.down) / 20)
            return max(0, floor)...1
        }
    }

    /// The smallest "nice" number (1, 2, 2.5 or 5 times a power of ten) at or
    /// above `value`, so the axis ends on a labelled value.
    static func niceCeiling(_ value: Double) -> Double {
        guard value > 0, value.isFinite else { return 1 }
        let magnitude = pow(10, (log10(value)).rounded(.down))
        for step in [1.0, 2, 2.5, 5, 10] where step * magnitude >= value {
            return step * magnitude
        }
        return 10 * magnitude
    }

    /// The smallest multiple of a tenth of `value`'s magnitude at or above it,
    /// so an axis ends just above its data.
    static func fineCeiling(_ value: Double) -> Double {
        guard value > 0, value.isFinite else { return 1 }
        let step = pow(10, (log10(value)).rounded(.down)) / 10
        return (value / step).rounded(.up) * step
    }
}
