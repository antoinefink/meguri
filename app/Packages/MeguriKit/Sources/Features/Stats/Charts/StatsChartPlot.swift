import AppModel
import DesignSystem
import SwiftUI
#if os(iOS)
import UIKit
#endif

/// A chart's selection (S8.3): the bin under the pointer or the finger, and
/// whether a click, a touch or the keyboard pinned it. A caller that shares one
/// selection between plots (Time of Day's two panels) or clears it (a switch, the
/// period, a click outside) holds it; otherwise the plot keeps its own.
nonisolated public struct StatsChartSelection: Hashable, Sendable {
    public var bin: Int?
    public var pinned: Bool

    public init(bin: Int? = nil, pinned: Bool = false) {
        self.bin = bin
        self.pinned = pinned
    }

    public static let none = StatsChartSelection()

    /// The selection carried from the last ready bins to new ones (S10.2):
    /// kept while the selected period is still there (at its new index),
    /// cleared when it is gone; never out of range. Empty new bins (a loading
    /// phase) change nothing.
    public func carried(from old: [StatsPeriod], to new: [StatsPeriod]) -> StatsChartSelection {
        guard !new.isEmpty, let bin else { return self }
        if old.isEmpty || old == new {
            return new.indices.contains(bin) ? self : .none
        }
        guard old.indices.contains(bin), let moved = new.firstIndex(of: old[bin]) else { return .none }
        return StatsChartSelection(bin: moved, pinned: pinned)
    }
}

/// Whether the page is scrolling (R2078): a plain reference, not observed, so setting it redraws
/// nothing. While the page moves under a resting pointer, a hover would select a new bar every few
/// frames and redraw that chart each time; hover waits until the page stops instead.
public nonisolated final class StatsScrolling: @unchecked Sendable {
    /// Written and read on the main actor only (the page's scroll phase, the plots' hover).
    public nonisolated(unsafe) var active = false
    public init() {}

    /// A plot outside the page never scrolls.
    static let never = StatsScrolling()
}

extension EnvironmentValues {
    /// The page's scrolling state.
    @Entry var statsScrolling = StatsScrolling.never
}

/// How tall a box's plot is (N25.4: a fixed height per box size). The plot
/// keeps it at every text size (S15).
public enum StatsPlotSize: Hashable, Sendable {
    /// A section's lead box, which spans its row.
    case lead
    /// The other boxes.
    case regular
    /// The macOS overview's compact Added and Started trend (S7.8).
    case overview
    /// A chart's own page (N25.5's taller plot).
    case page
    /// One of two aligned panels in a regular box (Time of Day, S7.11).
    case panel

    nonisolated var height: CGFloat {
        switch self {
        case .lead: 200
        case .regular: 150
        case .overview: 120
        case .page: 320
        case .panel: 84
        }
    }

    /// About how many axis labels fit under it.
    var axisLabels: Int {
        switch self {
        case .lead, .page: 7
        case .regular, .overview, .panel: 4
        }
    }
}

/// What a plot draws beyond its marks, for a box that puts two plots together (Time of Day's
/// panels, S7.11): the upper panel has no legend, x axis labels, callout or focus of its own, and
/// the lower one speaks for both.
struct StatsPlotOptions: Hashable {
    /// The system legend under the plot.
    var legend = true
    /// The x axis labels.
    var xAxis = true
    /// The selection's callout beside its rule.
    var callout = true
    /// A stop for Tab and the plot keys (S14).
    var focusable = true
    /// The chart element, its Audio Graph and its per-bar elements (S15).
    var accessible = true
    /// Its own hover and click: an upper panel leaves them to the panel under it, which holds
    /// the focus and the keys (S14), and draws the shared selection's rule all the same.
    var interactive = true
    /// A width every y axis label keeps, so two panels' plots share their x positions.
    var yLabelWidth: CGFloat?

    static let standard = StatsPlotOptions()
}

/// What a plot shows besides its marks.
enum StatsPlotPhase: Hashable {
    case ready
    /// S10.3: the system's small progress indicator, determinate with a fraction.
    case loading(Double?)
    /// S8.5: one line that says why, and an optional second one.
    case message(String, String?)
}

/// The plot of a box (N25.4 part 3): Swift Charts, the y axis on the trailing
/// side, one axis only (S8.2), the selection and its callout (S8.3), the plot
/// keys (S14), the accessibility elements (S15) and the system legend under it.
struct StatsChartPlot: View {
    /// The box's id, for the callout button's identifier.
    let box: String
    let data: StatsChartData
    let phase: StatsPlotPhase
    let size: StatsPlotSize
    /// The box's sentence: the chart element's label (S15).
    let summary: String
    @Binding var selection: StatsChartSelection
    /// Runs Show in Browse for a bin; nil when the caller offers none.
    let showInBrowse: ((Int) -> Void)?
    /// Draws a hairline between stacked series; nil follows Differentiate Without Colour,
    /// the only time a stack is drawn apart (a stack otherwise reads as one flat bar or band).
    let separatesSeries: Bool?
    let options: StatsPlotOptions
    /// Worked out once per data, not on every pointer move.
    private let isReady: Bool
    private let domain: ClosedRange<Double>
    private let segments: [StatsSegment]
    /// Per bin, the last stacked series with a value: the bar's top segment.
    private let topBarSeries: [Int: Int]
    /// The last stacked series: the top band of an area.
    private let topSeries: Int?
    /// Shared by every bar: scanning all bins inside each mark makes a draw quadratic.
    let barWidthIsFixed: Bool

    init(
        box: String, data: StatsChartData, phase: StatsPlotPhase, size: StatsPlotSize, summary: String,
        selection: Binding<StatsChartSelection>, showInBrowse: ((Int) -> Void)?, separatesSeries: Bool?,
        options: StatsPlotOptions = .standard
    ) {
        self.options = options
        self.box = box
        self.data = data
        self.phase = phase
        self.size = size
        self.summary = summary
        _selection = selection
        self.showInBrowse = showInBrowse
        self.separatesSeries = separatesSeries
        let ready = phase == .ready && !data.bins.isEmpty
        isReady = ready
        barWidthIsFixed = ready && data.series.contains { $0.mark == .bar || $0.mark == .stackedBar } && data.isSparse
        domain = ready ? data.yDomain : 0...1
        let segments = ready ? data.stackedSegments() : []
        self.segments = segments
        topBarSeries = Dictionary(grouping: segments.filter { $0.upper > $0.lower }, by: \.bin).mapValues { $0.map(\.series).max() ?? 0 }
        topSeries = data.series.indices.last { data.series[$0].isStacked }
    }

    @Environment(\.accessibilityDifferentiateWithoutColor) private var differentiateWithoutColor
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.locale) private var locale
    @Environment(\.calendar) private var calendar
    @Environment(\.appClock) private var clock
    @FocusState private var focused: Bool
    /// The bins of the last ready data, kept across a loading phase.
    @State private var lastReadyBins: [StatsPeriod] = []

    private var format: StatsChartFormat { StatsChartFormat(locale: locale, calendar: calendar, now: clock.now()) }
    private var separated: Bool { separatesSeries ?? differentiateWithoutColor }

    /// The bin the bars fade around. A chart with no bars draws its marks the same whatever is
    /// selected, so a hover over it never rebuilds them (R2078).
    var fadedAround: Int? {
        data.series.contains { $0.mark == .bar || $0.mark == .stackedBar } ? selection.bin : nil
    }

    var body: some View {
        StatsChartMarks(
            box: box, data: data, phase: phase, isReady: isReady, size: size, options: options, domain: domain, segments: segments,
            topBarSeries: topBarSeries, topSeries: topSeries, barWidthIsFixed: barWidthIsFixed, separated: separated,
            increasedContrast: contrast == .increased, largeText: dynamicTypeSize.isAccessibilitySize, format: format,
            fadedAround: fadedAround, offersBrowse: showInBrowse != nil
        ) { proxy in
            StatsChartOverlay(
                box: box, data: data, phase: phase, isReady: isReady, options: options, format: format, proxy: proxy,
                selection: $selection, showInBrowse: showInBrowse, focus: { focused = true }
            )
        }
        .equatable()
        #if os(macOS)
        // Not `.focusable()`'s click-to-focus (edit) interaction: on the Mac it takes the
        // mouse-down, so the plot's own click never pinned a bar (seen in the VM: a click
        // focused the plot and cleared the hover, and no tap gesture fired). The plot is
        // reached by Tab with keyboard navigation on, as buttons are, and a click focuses
        // it from its tap handler.
        .focusable(isReady && options.focusable, interactions: .activate)
        #else
        .focusable(isReady && options.focusable)
        #endif
        .focused($focused)
        .onKeyPress(.leftArrow) { move(-1) }
        .onKeyPress(.rightArrow) { move(1) }
        .onKeyPress(.escape) { clear() }
        .onKeyPress(.return) { browseSelected() }
        .onChange(of: data.bins) { _, new in
            // Compared with the last ready bins, not a loading phase's
            // empty ones: the selected period is kept where it still
            // exists and cleared where it does not (S10.2).
            guard !new.isEmpty else { return }
            let carried = selection.carried(from: lastReadyBins, to: new)
            if carried != selection { selection = carried }
            lastReadyBins = new
        }
        .onAppear { if !data.bins.isEmpty { lastReadyBins = data.bins } }
        // Losing the focus never unpins (Tab moves on and the pin stays, 2026-11-24): a click
        // on another chart pins there and unpins this one, a click on the page outside every
        // chart unpins all, Esc clears: this plot's pin here, a pin focus has left from the
        // page (S8.3).
        .accessibilityElement(children: .contain)
        .accessibilityLabel(summary)
        // The pinned period (S8.3), as the callout names it.
        .modifier(StatsPinnedValue(selection: $selection, name: name(ofPinned:)))
        .accessibilityIdentifier("stats.box.\(box).plot")
        .accessibilityChartDescriptor(StatsAudioGraph(data: isReady ? data : data.skeleton(), format: format, summary: summary))
        .accessibilityHidden(!options.accessible)
    }

    /// The pinned bin's name, empty while the box is not ready.
    private func name(ofPinned bin: Int) -> String {
        guard isReady, data.bins.indices.contains(bin) else { return "" }
        if box == StatsBoxID.reviewsOverTime.rawValue { return format.calloutText(data, bin: bin) }
        return format.name(data.bins[bin])
    }

    // MARK: Bins

    static let placeholderID = " "
    static func id(_ bin: Int) -> String { "b\(bin)" }
    static func bin(_ id: String) -> Int? { id.hasPrefix("b") ? Int(id.dropFirst()) : nil }

    struct LinePiece: Hashable {
        var index: Int
        var bins: [Int]
    }

    /// The runs of a line between the bins with no value; open points are left
    /// out without breaking the line.
    static func linePieces(_ series: StatsSeries) -> [LinePiece] {
        var pieces: [LinePiece] = []
        var current: [Int] = []
        for (bin, value) in series.values.enumerated() {
            if value == nil {
                if !current.isEmpty { pieces.append(LinePiece(index: pieces.count, bins: current)) }
                current = []
            } else if !series.openPoints.contains(bin) {
                current.append(bin)
            }
        }
        if !current.isEmpty { pieces.append(LinePiece(index: pieces.count, bins: current)) }
        return pieces
    }

    // MARK: Keys

    private func move(_ step: Int) -> KeyPress.Result {
        guard isReady else { return .ignored }
        let last = data.bins.count - 1
        let next = selection.bin.map { $0 + step } ?? (step > 0 ? 0 : last)
        selection = StatsChartSelection(bin: min(max(next, 0), last), pinned: true)
        return .handled
    }

    private func clear() -> KeyPress.Result {
        guard selection != .none else { return .ignored }
        selection = .none
        return .handled
    }

    private func browseSelected() -> KeyPress.Result {
        guard let bin = selection.bin, data.browsable.contains(bin), showInBrowse != nil else { return .ignored }
        browse(bin)
        return .handled
    }

    private func browse(_ bin: Int) {
        guard data.browsable.contains(bin) else { return }
        showInBrowse?(bin)
    }
}

#if os(iOS)
/// A hold of 0.25 s, then every move until the finger lifts, in the plot's
/// coordinates: UIKit's long press, which the scroll view's pan fails against
/// a still finger and beats on a swipe.
struct StatsHoldGesture: UIGestureRecognizerRepresentable {
    let changed: (CGPoint) -> Void
    var ended: () -> Void = {}

    func makeUIGestureRecognizer(context: Context) -> UILongPressGestureRecognizer {
        let recognizer = UILongPressGestureRecognizer()
        recognizer.minimumPressDuration = 0.25
        return recognizer
    }

    func handleUIGestureRecognizerAction(_ recognizer: UILongPressGestureRecognizer, context: Context) {
        switch recognizer.state {
        case .began, .changed: changed(context.converter.localLocation)
        case .ended, .cancelled, .failed: ended()
        default: break
        }
    }
}
#endif

/// The plot's value for VoiceOver, observed here: the plot's own body, with its Audio Graph, is
/// not evaluated for a hover (R2079).
private struct StatsPinnedValue: ViewModifier {
    @Binding var selection: StatsChartSelection
    let name: (Int) -> String

    func body(content: Content) -> some View {
        content.accessibilityValue(Text(verbatim: selection.pinned ? selection.bin.map(name) ?? "" : ""))
    }
}

/// An open point (S7.2): a ring in the series' colour on the box's background.
struct StatsOpenPoint: View {
    let color: Color

    var body: some View {
        Circle()
            .strokeBorder(color, lineWidth: 1.5)
            .frame(width: 7, height: 7)
    }
}
