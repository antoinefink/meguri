import DesignSystem
import Foundation
import SwiftUI
import Testing

@testable import Stats

/// The chart system (plan U295): stacking, the y domain, colour families, the
/// sparse rule, bin names and axis labels (S8.7), runs of ten (P18.2), Copy
/// Values, and a box that keeps its size in every phase (S8.5).
@Suite struct StatsChartTests {
    static let locale = Locale(identifier: "en_GB")
    static var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        calendar.firstWeekday = 2
        return calendar
    }

    static func date(_ y: Int, _ m: Int, _ d: Int) -> Date {
        calendar.date(from: DateComponents(year: y, month: m, day: d))!
    }

    static let now = date(2026, 11, 22)
    static var format: StatsChartFormat { StatsChartFormat(locale: locale, calendar: calendar, now: now) }

    static func stack(_ values: [[Double?]], bins: Int = 3) -> StatsChartData {
        StatsChartData(
            bins: (0..<bins).map { StatsPeriod.bucket("b\($0)") },
            series: values.enumerated().map { index, values in
                StatsSeries(id: "s\(index)", name: "S\(index)", color: [.mature, .young, .learning][index % 3], mark: .stackedBar, values: values)
            }
        )
    }

    // MARK: Stacking and domain

    @Test func stacksFromTheBaselineInSeriesOrderWithNilAsZero() {
        let data = Self.stack([[3, 1, nil], [2, nil, 4]])
        let segments = data.stackedSegments()
        #expect(segments.map { [$0.series, $0.bin] } == [[0, 0], [1, 0], [0, 1], [1, 1], [0, 2], [1, 2]])
        #expect(segments.map(\.lower) == [0, 3, 0, 1, 0, 0])
        #expect(segments.map(\.upper) == [3, 5, 1, 1, 0, 4])
        #expect(data.stackTotal(at: 0) == 5)
    }

    @Test func aZeroBasedAxisEndsOnANiceValueAboveTheTallestStack() {
        #expect(Self.stack([[30, 10, 0], [17, 0, 0]]).yDomain == 0...50)
        #expect(Self.stack([[0, 0, 0]]).yDomain == 0...1)
        #expect(StatsChartData.niceCeiling(101) == 200)
        #expect(StatsChartData.niceCeiling(2_400) == 2_500)
        #expect(StatsChartData.niceCeiling(0.83) == 1)
    }

    @Test func theRetentionAxisRunsFrom70PercentAndExtendsDown() {
        func data(_ values: [Double?]) -> StatsChartData {
            StatsChartData(
                bins: values.indices.map { StatsPeriod.bucket("\($0)") },
                series: [StatsSeries(id: "r", name: "R", color: .remembered, mark: .line(points: true), values: values)],
                rules: [StatsRule(id: "d", name: "Desired", value: 0.9)],
                unit: .fraction, yScale: .fraction(lower: 0.7)
            )
        }
        #expect(data([0.88, 0.93, nil]).yDomain == 0.7...1)
        #expect(data([0.62, 0.93]).yDomain == 0.6...1)
    }

    @Test func aFittedAxisRunsFromZeroToJustAboveTheHighestValue() {
        func domain(_ values: [Double?]) -> ClosedRange<Double> {
            StatsChartData(
                bins: values.indices.map { StatsPeriod.bucket("\($0)") },
                series: [StatsSeries(id: "k", name: "K", color: .remembered, mark: .line(), values: values)],
                yScale: .zeroFitted
            ).yDomain
        }
        #expect(domain([3_000, 3_500]) == 0...3_700)
        #expect(domain([10_100]) == 0...11_000)
        #expect(domain([nil, 0]) == 0...1)
    }

    /// An area breaks where its series has no value, rather than running down to zero there.
    @Test func aStackedAreaBreaksAtAGap() {
        let data = StatsChartData(
            bins: (0..<5).map { StatsPeriod.bucket("b\($0)") },
            series: [
                StatsSeries(id: "a", name: "A", color: .longTerm, mark: .stackedArea, values: [nil, 2, 3, nil, 4]),
                StatsSeries(id: "b", name: "B", color: .shortTerm, mark: .stackedArea, values: [nil, 1, 0, nil, 1]),
            ]
        )
        let segments = data.stackedSegments()
        #expect(segments.map { [$0.series, $0.bin, $0.piece] }
            == [[0, 1, 1], [1, 1, 1], [0, 2, 1], [1, 2, 1], [0, 4, 2], [1, 4, 2]])
        #expect(segments.map(\.lower) == [0, 2, 0, 3, 0, 4])
        #expect(segments.map(\.upper) == [2, 3, 3, 3, 4, 5])
    }

    // MARK: Lines, sparse, families

    @Test func aMissingValueBreaksALineAndAnOpenPointIsLeftOut() {
        let series = StatsSeries(id: "r", name: "R", color: .remembered, mark: .line(), values: [1, 2, nil, 4, 5, 6], openPoints: [4])
        #expect(StatsChartPlot.linePieces(series).map(\.bins) == [[0, 1], [3, 5]])
    }

    @Test func fewerThanThreeBinsWithDataIsSparse() {
        #expect(Self.stack([[0, 4, 2]]).isSparse)
        #expect(!Self.stack([[1, 4, 2]]).isSparse)
        #expect(Self.stack([[nil, nil, nil]]).isSparse)
    }

    /// S8.5 counts bins with positive data, not segments or non-nil values. The plot shares
    /// this decision across all its marks, and must renew it when a new data value arrives.
    @MainActor @Test func barWidthsFollowPositiveBinsAcrossSeriesAndDataChanges() {
        func plot(_ data: StatsChartData, phase: StatsPlotPhase = .ready) -> StatsChartPlot {
            StatsChartPlot(box: "reviewsOverTime", data: data, phase: phase, size: .lead, summary: "",
                           selection: .constant(.none), showInBrowse: nil, separatesSeries: nil)
        }
        let sparse = Self.stack([[nil, 4, 0], [0, 2, 3]])
        let dense = Self.stack([[1, 4, 0], [0, 2, 3]])
        #expect(plot(sparse).barWidthIsFixed, "Three segments in only two positive bins keep fixed-width bars")
        #expect(!plot(dense).barWidthIsFixed, "The third positive bin restores proportional bars")
        #expect(plot(Self.stack([[nil, 0, -1]])).barWidthIsFixed, "Zeros, nils and negatives do not fill a bin")
        var single = sparse
        single.series = [StatsSeries(id: "s", name: "S", color: .measure, mark: .bar, values: [1, 2, 3])]
        #expect(!plot(single).barWidthIsFixed, "Single bars use the same threshold")
        single.series[0].values[2] = nil
        #expect(plot(single).barWidthIsFixed, "New data can become sparse again")
        #expect(!plot(sparse, phase: .loading(nil)).barWidthIsFixed, "A placeholder has no bars to size")
    }

    /// R2078: only bars fade around the selection, so a hover over a chart of lines or areas
    /// leaves its marks as they are.
    @MainActor @Test func onlyAChartWithBarsRedrawsItsMarksForASelection() {
        func faded(_ mark: StatsMark) -> Int? {
            var data = Self.stack([[1, 4, 2]])
            data.series[0].mark = mark
            return StatsChartPlot(box: "retention", data: data, phase: .ready, size: .regular, summary: "",
                                  selection: .constant(StatsChartSelection(bin: 1)), showInBrowse: nil, separatesSeries: nil).fadedAround
        }
        #expect(faded(.bar) == 1)
        #expect(faded(.stackedBar) == 1)
        #expect(faded(.line(points: true)) == nil)
        #expect(faded(.stackedArea) == nil)
    }

    @Test func aChartKeepsToOneColourFamily() {
        #expect(StatsSeriesColor.keepsOneFamily([.mature, .young, .relearning, .learning, .filtered]))
        #expect(StatsSeriesColor.keepsOneFamily([.again, .hard, .good, .easy]))
        #expect(StatsSeriesColor.keepsOneFamily([.remembered, .reference, .rule]))
        #expect(StatsSeriesColor.keepsOneFamily([.longTerm, .shortTerm, .remembered, .forgotten, .reference]))
        #expect(!StatsSeriesColor.keepsOneFamily([.mature, .good]))
        let samples = StatsChartSamples(period: .year, calendar: Self.calendar, now: Self.now)
        for data in [samples.knowledge, samples.reviewsByType(browsable: true), samples.reviewsByAnswer, samples.retention,
                     samples.forgotten, samples.cardsOverTime, samples.addedAndStarted(), samples.reviewsDue, StatsChartSamples.stability] {
            #expect(data.keepsOneFamily)
        }
    }

    @Test func theFamiliesUseTheContractsSystemColours() {
        #expect(StatsSeriesColor.new.color == .blue)
        #expect(StatsSeriesColor.learning.color == .orange)
        #expect(StatsSeriesColor.relearning.color == .red)
        #expect(StatsSeriesColor.young.color == .mint)
        #expect(StatsSeriesColor.mature.color == .green)
        #expect(StatsSeriesColor.suspended.color == .yellow)
        #expect(StatsSeriesColor.buried.color == .gray)
        #expect(StatsSeriesColor.again.color == .red)
        #expect(StatsSeriesColor.hard.color == .orange)
        #expect(StatsSeriesColor.good.color == .green)
        #expect(StatsSeriesColor.easy.color == .blue)
        #expect(StatsSeriesColor.measure.color == .indigo)
        #expect(StatsSeriesColor.forgotten.color == .orange)
    }

    // MARK: Names and labels (S8.7)

    @Test func ephemeralAndBackgroundFormatsShareUntilSystemPreferencesChange() async {
        for notification in [NSLocale.currentLocaleDidChangeNotification, .NSSystemTimeZoneDidChange] {
            let before = Self.format
            let date = before.dateFormatter(template: "dMMM")
            let duration = before.durationFormatter(.second)
            #expect(Self.format.dateFormatter(template: "dMMM") === date)
            #expect(Self.format.durationFormatter(.second) === duration)
            let background = await Task.detached { [locale = Self.locale, calendar = Self.calendar, now = Self.now] in
                StatsChartFormat(locale: locale, calendar: calendar, now: now)
            }.value
            #expect(background.dateFormatter(template: "dMMM") === date)
            #expect(background.durationFormatter(.second) === duration)

            // Identical fixed inputs still need fresh immutable formatters after a system
            // format override; no preference mutation or elapsed-time assertion is needed.
            NotificationCenter.default.post(name: notification, object: nil)
            let after = Self.format
            #expect(after.dateFormatter(template: "dMMM") !== date)
            #expect(after.durationFormatter(.second) !== duration)
            // A superseded background render may create a formatter only after the change.
            let lateDate = background.dateFormatter(template: "yMMMM")
            let lateDuration = background.durationFormatter([.hour, .minute])
            #expect(after.dateFormatter(template: "yMMMM") !== lateDate)
            #expect(after.durationFormatter([.hour, .minute]) !== lateDuration)
            #expect(Self.format.dateFormatter(template: "yMMMM") === after.dateFormatter(template: "yMMMM"))
            #expect(Self.format.durationFormatter([.hour, .minute]) === after.durationFormatter([.hour, .minute]))
        }
    }

    @Test func periodsAreNamedWithTheSystemsShortStyles() {
        let format = Self.format
        #expect(format.name(.day(Self.date(2026, 11, 17))) == "17 Nov")
        #expect(format.name(.day(Self.date(2025, 11, 17))) == "17 Nov 2025")
        #expect(format.name(.week(start: Self.date(2026, 11, 16))) == "Week of 16 Nov")
        #expect(format.name(.month(Self.date(2026, 3, 1))) == "March 2026")
        #expect(format.name(.overdue) == "Overdue")
        #expect(format.name(.later) == "Later")
        #expect(format.name(.bucket("1–3 d")) == "1–3 d")
    }

    @Test func numbersUseTheSystemsFormatters() {
        let format = Self.format
        #expect(format.count(12_345) == "12,345")
        #expect(format.percent(0.9137) == "91.4%")
        #expect(format.duration(seconds: 19 * 60) == "19 min")
        #expect(format.duration(seconds: 72 * 60).contains("1"))
        #expect(format.value(0.5, unit: .fraction) == "50.0%")
    }

    @Test func dayAxesLabelEveryWeekCountedBackFromToday() {
        let bins = (0..<30).map { StatsPeriod.day(Self.calendar.date(byAdding: .day, value: $0 - 29, to: Self.now)!) }
        let labels = Self.format.labelledBins(bins, maximum: 5)
        #expect(labels.keys.contains(29))
        #expect(labels.count <= 5)
        #expect(labels[29] == "22 Nov")
    }

    @Test func longRunsOfMonthsLabelTheirJanuariesWithTheYear() {
        let first = Self.date(2023, 1, 1)
        let bins = (0..<47).map { StatsPeriod.month(Self.calendar.date(byAdding: .month, value: $0, to: first)!) }
        let labels = Self.format.labelledBins(bins, maximum: 7)
        #expect(Set(labels.values) == ["2023", "2024", "2025", "2026"])
    }

    @Test func aShortRunOfMonthsWithoutJanuariesStillHasLabels() {
        let first = Self.date(2026, 2, 1)
        let bins = (0..<10).map { StatsPeriod.month(Self.calendar.date(byAdding: .month, value: $0, to: first)!) }
        let labels = Self.format.labelledBins(bins, maximum: 4)
        #expect(!labels.isEmpty && labels.count <= 4)
        #expect(labels[9] == "Nov")
    }

    /// On the synthetic 10k fixture (its clock in January 2030), All's axis read "Oct 28, Jan 29":
    /// two-digit years after a month read as days. Every month label on an axis over more than
    /// one year now carries the whole year, and fewer labels are drawn, as each is wider.
    @Test func monthsOverMoreThanOneYearCarryTheirWholeYear() {
        let first = Self.date(2028, 8, 1)
        let bins = (0..<18).map { StatsPeriod.month(Self.calendar.date(byAdding: .month, value: $0, to: first)!) }
        for (maximum, fitting) in [(4, 3), (7, 4)] {
            let labels = Self.format.labelledBins(bins, maximum: maximum)
            #expect(!labels.isEmpty && labels.count <= fitting)
            #expect(labels.values.allSatisfy { $0.contains("2028") || $0.contains("2029") || $0.contains("2030") }, "\(labels)")
            #expect(labels[17] == "Jan 2030")
        }
        let us = StatsChartFormat(locale: Locale(identifier: "en_US"), calendar: Self.calendar, now: Self.now)
        #expect(us.labelledBins(bins, maximum: 7)[17] == "Jan 2030")
        // A few months over a year boundary: each label with its year too.
        let short = (0..<4).map { StatsPeriod.month(Self.calendar.date(byAdding: .month, value: $0, to: Self.date(2025, 11, 1))!) }
        #expect(Self.format.labelledBins(short, maximum: 7) == [0: "Nov 2025", 1: "Dec 2025", 2: "Jan 2026", 3: "Feb 2026"])
    }

    /// 1Y and 6M are weeks: a day and a month, never a year in two digits.
    @Test func weekAxesOverAYearBoundaryNameTheDayAndMonth() {
        let weeks = (0..<52).map { StatsPeriod.week(start: Self.calendar.date(byAdding: .day, value: 7 * ($0 - 51), to: Self.date(2026, 11, 16))!) }
        let labels = Self.format.labelledBins(weeks, maximum: 7)
        #expect(labels[51] == "16 Nov")
        #expect(labels.values.allSatisfy { $0.split(separator: " ").count == 2 && Int($0.split(separator: " ")[0]) != nil }, "\(labels)")
    }

    @Test func anOpenPointSaysItHasTooFewReviewsAndRulesComeLast() {
        let data = StatsChartData(
            bins: [.day(Self.date(2026, 11, 17)), .day(Self.date(2026, 11, 18))],
            series: [StatsSeries(id: "r", name: "Retention", color: .remembered, mark: .line(points: true), values: [0.8, 0.9],
                                 openPoints: [0])],
            rules: [StatsRule(id: "d", name: "Desired retention", value: 0.9)],
            unit: .fraction,
            calloutLines: [StatsCalloutLine(id: "p", name: "Remembered", values: [8, 90], unit: .count)]
        )
        #expect(Self.format.calloutText(data, bin: 0)
            == "17 Nov, Retention 80.0%, Too few reviews to trust, Remembered 8, Desired retention 90.0%")
        #expect(Self.format.calloutText(data, bin: 1) == "18 Nov, Retention 90.0%, Remembered 90, Desired retention 90.0%")
    }

    @Test func inclusiveReviewDatesAgreeInTheCalloutAccessibilityAndCopyValues() {
        var data = Self.stack([[2, 4], [3, 5]], bins: 2)
        data.bins = [.month(Self.date(2025, 12, 1)), .month(Self.date(2026, 11, 1))]
        data.dateRanges = [0: Self.date(2025, 12, 29)...Self.date(2025, 12, 31),
                           1: Self.now...Self.now]
        data.calloutLines = [StatsCalloutLine(id: "total", name: "Total", values: [5, 9])]
        #expect(Self.format.name(data, bin: 0) == "29 Dec 2025 to 31 Dec 2025")
        #expect(Self.format.name(data, bin: 1) == "22 Nov")
        #expect(Self.format.calloutText(data, bin: 0) == "29 Dec 2025 to 31 Dec 2025, S0 2, S1 3, Total 5")
        #expect(Self.format.tabSeparatedValues(data).contains("29 Dec 2025 to 31 Dec 2025\t2\t3\t5"))
        #expect(Self.format.axisLabel(data.bins[0], monthsShowYear: false) == "Dec")
        #expect(data.skeleton().dateRanges.isEmpty)
    }

    @Test func aCalloutLineCanCarryItsOwnText() {
        let data = StatsChartData(
            bins: [.day(Self.date(2026, 11, 17))],
            series: [StatsSeries(id: "k", name: "Known", color: .remembered, mark: .line(), values: [900])],
            calloutLines: [StatsCalloutLine(id: "g", name: "Likely forgotten", values: [100], texts: ["100 (10.0%)"])]
        )
        #expect(Self.format.calloutText(data, bin: 0) == "17 Nov, Known 900, Likely forgotten 100 (10.0%)")
        #expect(Self.format.tabSeparatedValues(data).hasSuffix("17 Nov\t900\t100 (10.0%)"))
    }

    @Test func aCalloutLineWritesItsOwnUnit() {
        let data = StatsChartData(
            bins: [.day(Self.date(2026, 11, 17))],
            series: [StatsSeries(id: "r", name: "Retention", color: .remembered, mark: .line(), values: [0.9])],
            unit: .fraction,
            calloutLines: [StatsCalloutLine(id: "f", name: "Forgotten", values: [12], unit: .count)]
        )
        #expect(Self.format.calloutText(data, bin: 0) == "17 Nov, Retention 90.0%, Forgotten 12")
    }

    @Test func aSmallCountAxisEndsOnAWholeNumber() {
        #expect(Self.stack([[2, 1, 0]]).yDomain.upperBound == 2)
    }

    @Test func overdueAndLaterAreAlwaysLabelled() {
        let bins: [StatsPeriod] = [.overdue] + (1...24).map { _ in .bucket("x") } + [.later]
        let labels = Self.format.labelledBins(bins, maximum: 4)
        #expect(labels[0] == "Overdue")
        #expect(labels[25] == "Later")
    }

    @Test func everyHourHasItsOwnNameOnAClockChangeDay() {
        var calendar = Self.calendar
        calendar.timeZone = TimeZone(identifier: "Europe/Paris")!
        let springForward = calendar.date(from: DateComponents(year: 2026, month: 3, day: 29))!
        let format = StatsChartFormat(locale: Self.locale, calendar: calendar, now: springForward)
        #expect(Set((0..<24).map { format.name(.hour($0)) }).count == 24)
    }

    @Test func subMinuteDurationTicksStayApart() {
        let format = Self.format
        #expect(format.axisValue(10, unit: .duration) != format.axisValue(20, unit: .duration))
    }

    @Test func compactHourAxesKeepEvenHours() {
        let bins = (0..<24).map(StatsPeriod.hour)
        let labels = Self.format.labelledBins(bins, maximum: 12)
        #expect(labels.keys.allSatisfy { $0.isMultiple(of: 2) })
        #expect(labels.count == 12)
    }

    // MARK: Accessibility and Copy Values

    @Test func binsAreGroupedInRunsOfTen() {
        let bins = (0..<25).map { StatsPeriod.day(Self.calendar.date(byAdding: .day, value: $0 - 24, to: Self.now)!) }
        let data = StatsChartData(bins: bins, series: [])
        let runs = Self.format.runs(data)
        #expect(runs.map(\.bins) == [0..<10, 10..<20, 20..<25])
        #expect(runs[0].label == "29 Oct to 7 Nov")
        let single = Self.format.runs(StatsChartData(bins: [.overdue], series: []))
        #expect(single.map(\.label) == ["Overdue"])
    }

    @Test func theCalloutTextNamesThePeriodAndEverySeries() {
        let data = StatsChartData(
            bins: [.day(Self.date(2026, 11, 17))],
            series: [
                StatsSeries(id: "m", name: "Mature", color: .mature, mark: .stackedBar, values: [70]),
                StatsSeries(id: "y", name: "Young", color: .young, mark: .stackedBar, values: [nil]),
            ],
            calloutLines: [StatsCalloutLine(id: "t", name: "Total by then", values: [1_204])]
        )
        #expect(Self.format.calloutText(data, bin: 0) == "17 Nov, Mature 70, Total by then 1,204")
    }

    @Test func aSelectionSurvivesALoadingPhaseWithUnchangedBins() {
        let bins: [StatsPeriod] = [.bucket("a"), .bucket("b"), .bucket("c")]
        let pinned = StatsChartSelection(bin: 2, pinned: true)
        // Loading: empty bins change nothing.
        #expect(pinned.carried(from: bins, to: []) == pinned)
        // The same bins come back.
        #expect(pinned.carried(from: bins, to: bins) == pinned)
    }

    @Test func aSelectionFollowsItsPeriodToChangedBins() {
        let old: [StatsPeriod] = [.bucket("a"), .bucket("b"), .bucket("c")]
        let new: [StatsPeriod] = [.bucket("b"), .bucket("c"), .bucket("d"), .bucket("e")]
        #expect(StatsChartSelection(bin: 2, pinned: true).carried(from: old, to: new) == StatsChartSelection(bin: 1, pinned: true))
        // Its period is gone: cleared.
        #expect(StatsChartSelection(bin: 0, pinned: true).carried(from: old, to: new) == .none)
    }

    @Test func aSelectionIsNeverLeftOutOfRange() {
        let bins: [StatsPeriod] = [.bucket("a"), .bucket("b")]
        #expect(StatsChartSelection(bin: 5, pinned: true).carried(from: [], to: bins) == .none)
        #expect(StatsChartSelection(bin: 5, pinned: true).carried(from: bins, to: bins) == .none)
        #expect(StatsChartSelection.none.carried(from: bins, to: [.bucket("z")]) == .none)
    }

    @Test func copyValuesIsATabSeparatedRowPerBin() {
        let data = StatsChartData(
            bins: [.bucket("a"), .bucket("b")],
            series: [StatsSeries(id: "m", name: "Mature", color: .mature, mark: .stackedBar, values: [1_000, nil])]
        )
        #expect(Self.format.tabSeparatedValues(data) == "Period\tMature\na\t1,000\nb\t")
    }

    @Test func aSkeletonKeepsTheLegendAndDropsTheValues() {
        let samples = StatsChartSamples(period: .month, calendar: Self.calendar, now: Self.now)
        let skeleton = samples.retention.skeleton()
        #expect(skeleton.bins.isEmpty)
        #expect(skeleton.legendNames == ["Retention", "Desired retention"])
        #expect(skeleton.series.allSatisfy { $0.values.isEmpty })
    }

    @Test func samplePeriodsHaveTheBinCountsOfS41() {
        func count(_ period: StatsSamplePeriod) -> Int { StatsChartSamples(period: period, calendar: Self.calendar, now: Self.now).bins.count }
        #expect(count(.month) == 30)
        #expect(count(.threeMonths) == 13)
        #expect(count(.sixMonths) == 26)
        #expect(count(.year) == 52)
        #expect(count(.all) == 23)
    }

    // MARK: The box keeps its size (S8.5, S10.3)

    #if os(macOS)
    @MainActor
    @Test(arguments: [StatsPlotSize.lead, .regular])
    func aBoxKeepsItsSizeInEveryPhase(size: StatsPlotSize) {
        let samples = StatsChartSamples(period: .year, calendar: Self.calendar, now: Self.now)
        func height(_ phase: StatsBoxPhase, footnoteLines: Int = 1) -> CGFloat {
            let box = StatsChartBox(
                box: "sample", title: "Reviews Over Time",
                figure: StatsBoxFigure(value: "41,233 reviews", sentence: "23 days in a row"),
                data: samples.reviewsByType(browsable: false), phase: phase, size: size,
                figures: [.init(label: "Days Studied", value: "318 of 330"), .init(label: "Average a Day", value: "125")],
                footnoteLines: footnoteLines
            )
            .frame(width: 520)
            .environment(\.locale, Self.locale)
            let host = NSHostingView(rootView: box)
            return host.fittingSize.height
        }
        let ready = height(.ready)
        #expect(ready > 0)
        for phase in [StatsBoxPhase.loading(fraction: nil), .loading(fraction: 0.4), .empty("No reviews in the last month"), .failed] {
            #expect(height(phase) == ready, "\(phase) against ready \(ready)")
        }
        // A box with no footnote keeps no line for one (Antoine, 2026-11-23: "a lot of white
        // space"), and still keeps one height in every phase.
        let bare = height(.ready, footnoteLines: 0)
        #expect(bare < ready)
        for phase in [StatsBoxPhase.loading(fraction: nil), .empty("No reviews in the last month"), .failed] {
            #expect(height(phase, footnoteLines: 0) == bare, "\(phase) against ready \(bare)")
        }
    }
    #endif
}
