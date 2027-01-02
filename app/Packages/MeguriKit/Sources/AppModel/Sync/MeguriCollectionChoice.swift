import CoreBridge
import Foundation
import Observation
#if canImport(UIKit)
import UIKit
#endif

/// MP6.3 row 4: the comparison under the question. `unavailable` shows the counts alone.
public enum MeguriSetupComparisonState: Equatable, Sendable {
    case reading, ready(MeguriSetupComparison), unavailable
}

/// N15.3's sheet from the first read to the end. The coordinator owns the work
/// and a replacement can swap it for another one, so what the sheet has already
/// shown is kept here.
@MainActor @Observable public final class MeguriCollectionChoice {
    /// The one place that presents this sheet: over the main screen, or inside
    /// Settings when setup began there.
    public enum Host: Equatable, Sendable { case main, settings }
    public enum Phase: Equatable, Sendable {
        case reading, choosing, transferring, done
        /// The work ended with neither a question nor a kept collection.
        case stopped
        /// Setup found the two sides already in step: there is nothing to ask.
        case settled
    }
    public let host: Host
    public private(set) var phase = Phase.reading
    public private(set) var facts: MeguriSetupFacts?
    public private(set) var account = ""
    /// The collection being kept, from the answer to the end.
    public private(set) var keeps: MeguriSetupChoice?
    /// The answered question had two collections, so the other one was replaced.
    public private(set) var replacedOther = false
    /// The sheet is about to close: what ends meanwhile is not shown.
    public var closing = false
    private var progress: MeguriFullSyncProgress?
    @ObservationIgnored private weak var owner: SyncCoordinator?

    public init(host: Host) { self.host = host }
    /// Rendering fixtures and tests: a sheet with no coordinator behind it.
    public init(host: Host, phase: Phase, facts: MeguriSetupFacts?, keeps: MeguriSetupChoice? = nil) {
        self.host = host; self.phase = phase; self.facts = facts; self.keeps = keeps
        replacedOther = keeps != nil && facts?.row == .ask
    }

    /// Everything `follow` reads: a view follows again when it changes.
    public struct Observed: Equatable {
        fileprivate let coordinator: ObjectIdentifier, attempt: ObjectIdentifier?, decision: ObjectIdentifier?
        fileprivate let ended: Bool, currentEnded: Bool, keeps: MeguriSetupChoice?, stage: MeguriSetupStage?, ready: Bool
    }
    public func observed(_ sync: SyncCoordinator) -> Observed {
        .init(coordinator: ObjectIdentifier(sync), attempt: sync.meguriFullSync.map(ObjectIdentifier.init),
              decision: sync.meguriSetupDecision.map(ObjectIdentifier.init), ended: progress?.ended ?? true,
              currentEnded: sync.meguriFullSync?.ended ?? true,
              keeps: sync.meguriSetupKeeps, stage: sync.meguriStage, ready: sync.meguriReady)
    }
    public func answered() { replacedOther = facts?.row == .ask }
    public func follow(_ sync: SyncCoordinator) {
        guard !closing else { return }
        if let attempt = sync.meguriFullSync, attempt !== progress, !attempt.ended || progress == nil {
            progress = attempt; keeps = nil; facts = nil; account = ""
        }
        if let value = sync.meguriSetupKeeps { keeps = value; owner = sync }
        // Only the coordinator that began a transfer withdraws it (changed facts
        // are read again); one that has just taken over knows nothing yet.
        else if owner === sync { keeps = nil }
        if let decision = sync.meguriSetupDecision { facts = decision.facts; account = decision.account }
        phase = Self.phase(asks: sync.meguriSetupDecision != nil, works: progress.map { !$0.ended } ?? false,
                           keeps: keeps, stage: sync.meguriStage, ready: sync.meguriReady)
        if phase == .reading { replacedOther = false }
    }
    static func phase(asks: Bool, works: Bool, keeps: MeguriSetupChoice?, stage: MeguriSetupStage?, ready: Bool) -> Phase {
        guard keeps != nil else {
            return asks ? .choosing : works ? .reading : ready && stage == nil ? .settled : .stopped
        }
        switch stage {
        // The collection is in place; its media follows behind the status button.
        case .media?, .mediaPaused?, .mediaStopped?, .mediaBlocked?: return .done
        case nil where ready && !works: return .done
        default: return works ? .transferring : asks ? .choosing : .stopped
        }
    }

    // MARK: Steps

    public var steps: [String] {
        keeps == .keepDevice
            ? ["sync.choice.step.saveServer", "sync.choice.step.send", "sync.choice.step.check"]
            : ["sync.choice.step.backUp", "sync.choice.step.download", "sync.choice.step.replace"]
    }
    /// The step that runs now.
    public var step: Int { Self.step(keeps: keeps, phase: progress?.phase, seen: progress?.seen ?? []) }
    static func step(keeps: MeguriSetupChoice?, phase: FieldDiagnosticObservation.FullSyncPhase?,
                     seen: Set<FieldDiagnosticObservation.FullSyncPhase>) -> Int {
        // `finalizingCollection` also ends an attempt that was refused, so by
        // itself it is no progress.
        if !seen.isDisjoint(with: [.replacing, .committing]) { return 2 }
        if keeps == .keepDevice {
            guard seen.contains(.uploading) else { return 0 }
            return phase == .checking || phase == .finalizingCollection ? 2 : 1
        }
        return seen.contains(.downloading) ? 1 : 0
    }
    public var fraction: Double? { progress?.value.fraction }
    /// Before anything is sent or replaced, Cancel leaves both collections as they were.
    public var canCancel: Bool { keeps == .keepDevice ? step == 0 : step < 2 }
}

/// N15.3's words for a comparison. One place, so that a list and the sentence
/// about what a choice loses can never disagree.
public enum MeguriChoiceText {
    public enum Side: Equatable, Sendable { case device, server }
    public struct Row: Equatable, Sendable, Identifiable {
        public let symbol: String, title: String, detail: String?
        public var id: String { title }
    }
    /// The system's own name for this kind of device.
    public static var device: String { SyncText.value(deviceKey) }
    private static var deviceKey: String {
        #if os(macOS)
        "sync.choice.device.mac"
        #else
        UIDevice.current.userInterfaceIdiom == .pad ? "sync.choice.device.ipad" : "sync.choice.device.iphone"
        #endif
    }
    public static var deviceSymbol: String {
        #if os(macOS)
        "laptopcomputer"
        #else
        UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone"
        #endif
    }
    /// A step's words; the steps on this device name it.
    public static func step(_ key: String) -> String { named(key) }
    /// A sentence that names this device.
    public static func named(_ key: String) -> String { SyncText.format(key, device) }

    /// "Only on" lists a row that one side holds. It may be new there or deleted
    /// on the other, so it is never called added.
    public static func rows(_ value: MeguriSetupDifference, now: Date) -> [Row] {
        var rows: [Row] = []
        func add(_ count: UInt64, _ symbol: String, _ key: String, _ detail: String? = nil) {
            guard count > 0 else { return }
            rows.append(.init(symbol: symbol, title: SyncText.format(key, Int64(clamping: count)), detail: detail))
        }
        add(value.notesEdited.notes, "pencil", "sync.choice.row.edits", decks(value.notesEdited))
        add(value.reviews, "checkmark.circle", "sync.choice.row.reviews",
            value.firstReviewMs.map { SyncText.format("sync.choice.since", day($0, now: now)) })
        add(value.notesAdded.notes, "doc.text", "sync.choice.row.notes", decks(value.notesAdded))
        // The core leaves a new note's cards to it, and a reviewed card's schedule to the review.
        add(value.cardsAdded, "rectangle", "sync.choice.row.cards")
        add(value.cardsChanged, "rectangle.badge.checkmark", "sync.choice.row.cardChanges")
        add(value.noteTypes.count, "rectangle.stack", "sync.choice.row.noteTypes", value.noteTypes.first)
        add(value.decks.count, "square.stack.3d.up", "sync.choice.row.decks", value.decks.first)
        add(value.presets.count, "slider.horizontal.3", "sync.choice.row.presets", value.presets.first)
        return rows
    }
    /// Neutral rows for differing versions of the same records, shown once.
    public static func versionRows(_ value: MeguriSetupVersions) -> [Row] {
        let values: [(UInt64, String, String, String?)] = [
            (value.notes.notes, "doc.text", "sync.choice.row.notes", decks(value.notes)),
            (value.cards, "rectangle", "sync.choice.row.cards", nil),
            (value.noteTypes.count, "rectangle.stack", "sync.choice.versions.noteTypes", value.noteTypes.first),
            (value.decks.count, "square.stack.3d.up", "sync.choice.versions.decks", value.decks.first),
            (value.presets.count, "slider.horizontal.3", "sync.choice.versions.presets", value.presets.first)
        ]
        return values.filter { $0.0 > 0 }.map { count, symbol, key, detail in
            .init(symbol: symbol, title: SyncText.format(key, Int64(clamping: count)), detail: detail)
        }
    }
    /// An empty list cannot claim containment when versions or settings differ.
    public static func showsOnly(_ side: Side, _ value: MeguriSetupComparison) -> Bool {
        !(side == .device ? value.device : value.server).isEmpty || (value.versions.isEmpty && !value.settingsDiffer)
    }
    /// What disappears from `side` when the other one is kept.
    public static func loss(_ side: Side, _ value: MeguriSetupComparison, now: Date) -> String {
        let titles = rows(side == .device ? value.device : value.server, now: now).map(\.title)
        var sentences: [String] = []
        if !value.versions.isEmpty {
            sentences.append(side == .device ? named("sync.choice.versions.replaces.device") : SyncText.value("sync.choice.versions.replaces.server"))
        }
        if !titles.isEmpty {
            let list = titles.formatted(.list(type: .and))
            sentences.append(side == .device ? SyncText.format("sync.choice.loses.device", list, device)
                : SyncText.format("sync.choice.loses.server", list))
        }
        if value.settingsDiffer {
            if value.versions.isEmpty && value.device.isEmpty && value.server.isEmpty {
                sentences.append(SyncText.value("sync.choice.loses.settings"))
            } else {
                sentences.append(side == .device ? named("sync.choice.loses.settingsAlso.device")
                    : SyncText.value("sync.choice.loses.settingsAlso.server"))
            }
        }
        return sentences.isEmpty ? SyncText.value("sync.choice.loses.nothing") : sentences.joined(separator: " ")
    }
    public static func summary(_ value: MeguriSetupComparison) -> String {
        if value.same { return SyncText.value("sync.choice.summary.same") }
        if !value.versions.isEmpty {
            let versions = switch value.laterVersion {
            case .device?: named("sync.choice.versions.summary.device")
            case .server?: SyncText.value("sync.choice.versions.summary.server")
            case nil: SyncText.value("sync.choice.versions.summary.undirected")
            }
            return value.device.isEmpty && value.server.isEmpty && !value.settingsDiffer ? versions
                : versions + " " + SyncText.value("sync.choice.versions.summary.otherChanges")
        }
        switch (value.device.isEmpty, value.server.isEmpty, value.settingsDiffer) {
        case (true, true, false): return SyncText.value("sync.choice.summary.same")
        case (true, true, true): return SyncText.value("sync.choice.summary.settings")
        case (false, true, false): return named("sync.choice.summary.deviceAhead")
        case (true, false, false): return named("sync.choice.summary.serverAhead")
        case (_, _, true): return SyncText.value("sync.choice.summary.contentAndSettings")
        default: return SyncText.value("sync.choice.summary.both")
        }
    }
    /// On success use only recorded row/review activity. Fallback facts can
    /// supply last change/review when comparison is unavailable, including an explicit unknown.
    public static func activity(_ side: Side, comparison: MeguriSetupComparison?, fallback: MeguriSetupSide?, now: Date) -> String {
        if let comparison {
            let value = side == .device ? comparison.deviceLatestActivityMs : comparison.serverLatestActivityMs
            return validActivity(value).map { SyncText.format("sync.choice.latestActivity", SyncText.instant($0, now: now)) }
                ?? SyncText.value("sync.choice.latestActivity.unavailable")
        }
        let review = validActivity(fallback?.lastReviewMs)
        if let change = validActivity(fallback?.lastChangeMs) {
            return SyncText.format("sync.choice.lastChanged", SyncText.instant(max(change, review ?? change), now: now))
        }
        return review.map { SyncText.format("sync.choice.lastReview", SyncText.instant($0, now: now)) }
            ?? SyncText.value("sync.choice.latestActivity.unavailable")
    }
    private static func validActivity(_ value: Int64?) -> Int64? {
        guard let value, (1...253_402_300_799_999).contains(value) else { return nil }
        return value
    }
    private static func decks(_ value: MeguriSetupDifference.Notes) -> String? {
        guard let first = value.decks.first else { return nil }
        if value.decks.count == 1, value.otherDecks == 0 { return first.name }
        var names = value.decks.map { SyncText.format("sync.choice.deck", $0.name, Int64(clamping: $0.notes)) }
        if value.otherDecks > 0 { names.append(SyncText.format("sync.choice.moreDecks", Int64(clamping: value.otherDecks))) }
        return names.joined(separator: " · ")
    }
    private static func day(_ milliseconds: Int64, now: Date) -> String {
        let date = Date(timeIntervalSince1970: Double(milliseconds) / 1_000)
        let sameYear = Calendar.autoupdatingCurrent.isDate(date, equalTo: now, toGranularity: .year)
        return date.formatted(sameYear ? .dateTime.day().month(.wide) : .dateTime.day().month(.wide).year())
    }
}
