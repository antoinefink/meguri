import CoreBridge
import Foundation
import Observation

/// The core draft behind one open page. Production uses `CoreDeckOptionsPageSession`.
@MainActor
protocol DeckOptionsPageSession: AnyObject {
    var snapshot: DeckOptionsPageSnapshot { get }
    func select(_ preset: Int64) async throws
    /// A preset option (`preset` set), a deck value or a global option (`preset` nil).
    func set(_ field: OptionField, preset: Int64?, value: OptionValue) async throws
    /// A steps field from its text. Returns the steps and O5.2's text when the
    /// core reads the text as steps, nil when O4 refuses it (the draft holds the text).
    func setSteps(_ field: OptionField, preset: Int64, text: String) async throws -> (minutes: [Float], text: String)?
    /// Returns the canonical core draft after Add (including its name, order and selection).
    func addPreset(name: String) async throws -> DeckOptionsPageSnapshot
    func issues() async throws -> [DeckOptionsPageIssue]
    /// `sched/memory-state` M5 for one preset and date (O2 item 7).
    func ignoreCount(preset: Int64, date: String) async throws -> DeckOptionsIgnoreCount
    /// O17.3's save; returns the generation it committed in.
    func save() async throws -> UInt64
    /// Cancels a running save (background, close); the draft stays usable.
    func cancel() async
}

/// The Deck Options page (`sched/deck-options` O17, `native-interface-contract`
/// N20.9; owner's picks 1B, 2C, 3B and 4A of 2026-11-28): one draft of the
/// preset, its options, the deck's own values and the global options, shown on
/// the main page and its section pages, validated by the core and saved once.
/// Held by `ReviewCollection`, so a layout switch keeps the draft.
@Observable @MainActor
public final class DeckOptionsPageModel {
    public nonisolated enum Phase: Equatable, Sendable {
        case closed, loading, editing, saving
        case unavailable(ReadFailure)
    }
    public nonisolated enum ReadFailure: Equatable, Sendable { case notFound, filtered, failed }
    /// Why the page closed; the shell returns to the deck page for each.
    public nonisolated enum Outcome: Equatable, Sendable { case saved, left, ended }
    /// A refused save the page explains in an alert.
    public nonisolated enum SaveFailure: Equatable, Sendable {
        case busy, failed
        /// O7.1's validation refusal for options no row of the page shows.
        case invalid
    }

    public private(set) var phase: Phase = .closed
    public private(set) var outcome: Outcome?
    public private(set) var deckID: Int64?
    public private(set) var deckName = ""
    /// The draft's presets in O2's order, with their draft values.
    public private(set) var presets: [DeckOptionsPagePreset] = []
    public private(set) var selectedPreset: Int64 = 0
    public private(set) var issues: [DeckOptionsPageIssue] = []
    /// O2 item 2: the deck's preset is missing; saving assigns the selected one.
    public private(set) var presetMissing = false
    /// The draft's global options (O2 item 4).
    public private(set) var globals: [OptionField: OptionValue] = [:]
    /// The deck's This-deck values of the scoped rows, as the draft holds them.
    public private(set) var deckValues: [DeckOptionsPageRow: Double] = [:]
    /// The deck's active Today-only limits the draft keeps.
    public private(set) var todayValues: [DeckOptionsPageRow: Double] = [:]
    /// N11.9's row: the deck or a preset changed elsewhere while the draft differs.
    public private(set) var changedElsewhere = false
    /// The core refused an edit the page shows: only Reload can bring the two
    /// back in step, so the row offers no Keep Editing.
    public private(set) var draftOutOfStep = false
    /// "Discard changes?" is showing (N20.9).
    public private(set) var confirmingDiscard = false
    public var saveFailure: SaveFailure?
    /// The shell's route owns modal admission, including interactive dismissal.
    public var namingPreset: Bool {
        owner?.navigation.sheet == .newDeckOptionsPreset && owner?.navigation.sheetHost == .main
    }
    public var presetName = ""
    public private(set) var addingPreset = false
    public private(set) var selectingPreset = false
    public private(set) var presetCreationFailed = false
    /// A mutation succeeded; Save can safely retry the core's validation before writing.
    public private(set) var presetValidationFailed = false
    /// The text of each textual row's field; committed by `commit(_:)` (O15.3).
    public var fieldText: [DeckOptionsPageRow: String] = [:]
    @ObservationIgnored public var locale = Locale.autoupdatingCurrent

    private weak var owner: ReviewCollection?
    private var opening: DeckOptionsPageSnapshot?
    private var session: (any DeckOptionsPageSession)?
    private var generation: UInt64 = 0
    private var revision: UInt64 = 0
    private var editTask: Task<Void, Never>?
    // Queued numeric and steps edits remain pending through the core's issue read.
    private var pendingNumericValidations = 0
    private var selectionTask: Task<Void, Never>?
    private var task: Task<Void, Never>?
    /// The This-deck value a row had before Use Preset Value, offered again by This deck only.
    private var rememberedDeckValues: [DeckOptionsPageRow: Double] = [:]
    /// M5's counts already read, by preset and date.
    private var ignoreCounts: [IgnoreKey: DeckOptionsIgnoreCount] = [:]
    private var ignoreCountRequests: Set<IgnoreKey> = []
    private struct IgnoreKey: Hashable { let preset: Int64, date: String }
    /// A clean draft is being read again after a change elsewhere (`changesCommitted`).
    private var silentReload = false
    /// Picks that arrived during a silent reload (a menu open while it started),
    /// applied to the new draft; each answers whether it still applied.
    private var deferredEdits: [@MainActor () -> Bool] = []
    /// A clean draft changed elsewhere while it could not be read again: it is
    /// read again as soon as the collection admits it (`reloadIfPending`).
    private var reloadPending = false
    private var ignoreTask: Task<Void, Never>?
    // Tests replace the core session; production reads through CoreBridge.
    @ObservationIgnored var openSession: @MainActor (Int64) async throws -> any DeckOptionsPageSession

    init(owner: ReviewCollection) {
        self.owner = owner
        openSession = { @MainActor in try await CoreDeckOptionsPageSession.open(deck: $0) }
    }

    // MARK: Opening

    /// Whether the deck's Deck Options entries are enabled (N20.2, N20.4): a
    /// normal deck, outside review, with no other collection work holding it.
    public func canOpen(deckID: Int64) -> Bool {
        guard let owner, phase != .saving, !addingPreset, !namingPreset, !selectingPreset, owner.deckOptionsAllowed else { return false }
        // The page already open for this deck stays as it is; a changed draft
        // of another deck is never replaced without its own leave (N20.9).
        if phase != .closed, self.deckID == deckID || hasChanges { return false }
        return owner.deck(deckID).map { !$0.filtered } ?? (owner.fullDeckName(deckID) != nil)
    }

    /// Reads the deck's snapshot and starts a draft. The shell shows the page at once.
    public func open(deckID: Int64) {
        guard canOpen(deckID: deckID), let owner else { return }
        revision &+= 1
        let current = revision
        session = nil; opening = nil; presets = []; issues = []; fieldText = [:]
        globals = [:]; deckValues = [:]; todayValues = [:]; rememberedDeckValues = [:]; presetMissing = false
        ignoreCounts = [:]; ignoreCountRequests = []; silentReload = false; deferredEdits = []; reloadPending = false; canonicalSteps = [:]
        changedElsewhere = false; draftOutOfStep = false; confirmingDiscard = false; saveFailure = nil; outcome = nil
        presetName = ""; addingPreset = false; selectingPreset = false; presetCreationFailed = false
        presetValidationFailed = false
        leftWhileSaving = false; saveCancelled = false; changedWhileLoading = false
        self.deckID = deckID; deckName = owner.fullDeckName(deckID) ?? ""
        generation = owner.generation; phase = .loading
        task = Task { await read(deckID: deckID, revision: current) }
    }

    /// Reads a new snapshot for the open deck: Try Again, and N11.9's Reload.
    public func reload() {
        guard let deckID, phase != .saving, phase != .closed, !addingPreset, !namingPreset, !selectingPreset, let owner,
              owner.generation == generation, owner.deckOptionsAllowed else { return }
        revision &+= 1
        let current = revision
        let previous = session
        session = nil; changedElsewhere = false; draftOutOfStep = false; reloadPending = false
        saveFailure = nil; phase = .loading; changedWhileLoading = false
        task = Task {
            await previous?.cancel()
            await read(deckID: deckID, revision: current)
        }
    }

    private func read(deckID: Int64, revision current: UInt64) async {
        do {
            let opened = try await openSession(deckID)
            guard current == revision, let owner, owner.generation == generation else { await opened.cancel(); return }
            let issues = try await opened.issues()
            guard current == revision else { await opened.cancel(); return }
            adopt(opened, issues: issues)
        } catch {
            guard current == revision else { return }
            // Picks deferred by a silent read wait for Try Again's draft (`adopt`).
            silentReload = false
            let failure: ReadFailure
            switch error as? BridgeError {
            case .notFound?: failure = .notFound
            case .deckRefused(.filteredDeck)?: failure = .filtered
            default: failure = .failed
            }
            phase = .unavailable(failure)
        }
    }

    private func adopt(_ opened: any DeckOptionsPageSession, issues: [DeckOptionsPageIssue]) {
        let snapshot = opened.snapshot
        session = opened; opening = snapshot
        deckName = snapshot.deckName; presets = snapshot.presets; selectedPreset = snapshot.openingPreset
        presetMissing = snapshot.presetMissing; globals = snapshot.globals
        deckValues = snapshot.deckValues; todayValues = snapshot.todayValues; rememberedDeckValues = [:]
        ignoreCounts = [:]; ignoreCountRequests = []
        if let count = snapshot.ignoreCount, let date = selected.flatMap(Self.ignoreText) {
            ignoreCounts[IgnoreKey(preset: snapshot.openingPreset, date: date)] = count
        }
        self.issues = issues
        presetValidationFailed = false
        pendingNumericValidations = 0
        resetFieldText()
        phase = .editing
        // A pick made while the clean draft was read again is applied to the
        // new draft; one that no longer applies shows N11.9's row, so no
        // pick is lost unseen.
        if changedWhileLoading {
            // The read predates a change (a new day, a sync): picks deferred
            // meanwhile wait for the draft read after it, so one is never
            // applied to a Today-only limit that has ended.
            changedWhileLoading = false
            if !deferredEdits.isEmpty || !hasChanges {
                if owner?.deckOptionsAllowed == true {
                    reload()
                    silentReload = phase == .loading
                    if silentReload { return }
                } else {
                    reloadPending = true
                    return
                }
            }
            applyDeferredEdits()
            readAgainAfterChange()
            return
        }
        applyDeferredEdits()
    }

    private func applyDeferredEdits() {
        let deferred = deferredEdits
        silentReload = false; deferredEdits = []
        for edit in deferred where !edit() { changedElsewhere = true }
    }

    private func resetFieldText() {
        for row in DeckOptionsPageRow.textual { fieldText[row] = formatted(row) }
    }

    /// An edit that arrives while a clean draft is read again waits for the
    /// new draft. It applies there only to the preset (and, for a scoped row,
    /// the scope) it was made on, and counts as applied only when the new
    /// draft then holds it; otherwise N11.9's row shows (`adopt`).
    private func deferIfReloading(_ row: DeckOptionsPageRow? = nil, apply: @escaping @MainActor () -> Void,
                                  holds: @escaping @MainActor () -> Bool) -> Bool {
        guard phase == .loading, silentReload else { return false }
        let preset = selectedPreset, madeOn = row.map(self.scope)
        deferredEdits.append { [weak self] in
            guard let self, selectedPreset == preset, row.map(self.scope) == madeOn else { return false }
            apply()
            return holds()
        }
        return true
    }

    // MARK: The draft

    public var selected: DeckOptionsPagePreset? { presets.first { $0.id == selectedPreset } }

    /// The value a row shows: for a scoped row the value in force (2C), an
    /// active Today-only limit, else the deck's own value, else the preset's.
    public func value(_ row: DeckOptionsPageRow) -> Double? {
        if row.isScoped, let own = todayValues[row] ?? deckValues[row] { return own }
        return selected?.number(row)
    }

    /// The selected preset's value of a row, whatever the scope.
    public func presetValue(_ row: DeckOptionsPageRow) -> Double? { selected?.number(row) }

    /// Where a scoped row's value in force comes from (2C).
    public func scope(_ row: DeckOptionsPageRow) -> DeckOptionsScope {
        if todayValues[row] != nil { return .todayOnly }
        if deckValues[row] != nil { return .thisDeck }
        return .preset
    }

    /// Whether the row's own control edits the draft (a Today-only limit is shown only).
    public func canEdit(_ row: DeckOptionsPageRow) -> Bool { !(row.isScoped && scope(row) == .todayOnly) }

    public func choices(_ row: DeckOptionsPageRow) -> [Int32] { opening?.choices[row] ?? [] }
    public func choice(_ row: DeckOptionsPageRow) -> Int32? { selected?.choice(row) }

    public func isOn(_ row: DeckOptionsPageRow) -> Bool {
        let value = row.global ? globals[row.field] : selected?.values[row.field]
        if case .boolean(let on)? = value { return on }
        return false
    }

    /// The picker's count of a preset (O6.1): the stored count, less this deck
    /// for its stored preset, plus this deck for the selected one.
    public func useCount(_ preset: DeckOptionsPagePreset) -> UInt64 {
        // O6.3: a staged preset is shown as unused until Save assigns it.
        guard preset.id >= 0 else { return 0 }
        var count = preset.storedUseCount
        if preset.id == opening?.assignedPreset, count > 0 { count -= 1 }
        if preset.id == selectedPreset { count += 1 }
        return count
    }

    /// N20.9's Preset footer: the selected preset's picker count.
    public var selectedUseCount: UInt64 { selected.map(useCount) ?? 0 }

    public func range(_ row: DeckOptionsPageRow) -> ClosedRange<Double>? { opening?.ranges[row] }

    /// O6.6, for what the page can change.
    public var hasChanges: Bool {
        guard let opening else { return false }
        if selectedPreset != opening.openingPreset { return true }
        // Text typed but not committed yet counts (O15.3).
        if !pendingRows.isEmpty { return true }
        if !Self.same(deckValues, opening.deckValues) || !Self.same(todayValues, opening.todayValues) { return true }
        if globals.contains(where: { !$0.value.same(as: opening.globals[$0.key]) }) { return true }
        return presets.contains { preset in
            guard let base = opening.presets.first(where: { $0.id == preset.id }) else { return true }
            return preset.values.contains { !$0.value.same(as: base.values[$0.key]) }
        }
    }

    private static func same(_ a: [DeckOptionsPageRow: Double], _ b: [DeckOptionsPageRow: Double]) -> Bool {
        a.count == b.count && a.allSatisfy { key, value in b[key].map { Float($0) == Float(value) } ?? false }
    }

    public var hasErrors: Bool { issues.contains { $0.severity == .error } }
    /// Another preset can be chosen once typed edits are validated and the
    /// selected one has no error, so an error never hides behind another preset's rows.
    public var canSwitchPreset: Bool {
        phase == .editing && !addingPreset && !namingPreset && !presetValidationFailed && pendingNumericValidations == 0
            && !issues.contains { $0.severity == .error && ($0.preset == nil || $0.preset == selectedPreset) }
    }

    /// The issues shown under a row: the selected preset's, and the row's deck and shared ones.
    public func issues(for row: DeckOptionsPageRow) -> [DeckOptionsPageIssue] {
        issues.filter { $0.row == row && ($0.preset == nil || $0.preset == selectedPreset) }
    }

    /// A section page holds an error, which its row on the main page shows (3B).
    public func hasError(in section: DeckOptionsSection) -> Bool {
        section.rows.contains { row in issues(for: row).contains { $0.severity == .error } }
    }

    /// Rows whose field holds text not committed yet.
    private var pendingRows: Set<DeckOptionsPageRow> {
        Set(DeckOptionsPageRow.textual.filter { row in fieldText[row].map { $0 != formatted(row) } ?? false })
    }

    /// An error blocks Save unless its row holds a correction.
    private var blockingError: Bool {
        let pending = pendingRows
        return issues.contains { $0.severity == .error
            && !(pending.contains($0.row) && ($0.preset == nil || $0.preset == selectedPreset)) }
    }

    /// An error blocks Save unless its row holds a correction or validation
    /// was inconclusive; the transactional save validates the current draft.
    public var canSave: Bool {
        guard phase == .editing, !addingPreset, !selectingPreset, !namingPreset, !changedElsewhere, hasChanges,
              !blockingError || presetValidationFailed, let owner,
              owner.generation == generation else { return false }
        return owner.deckOptionsAllowed
    }

    /// 4A: why Save is unavailable while the draft has changes; nil when it is
    /// available, or when another row or a running step already explains it.
    /// The errors reason holds while an error is shown, also while its
    /// correction is being typed (Save is then available): the row leaves when
    /// the correction commits, not under the person's typing, which it would move.
    public var saveBlocker: DeckOptionsSaveBlocker? {
        guard phase == .editing, hasChanges, !changedElsewhere, !addingPreset, !selectingPreset, !namingPreset
        else { return nil }
        if !presetValidationFailed, issues.contains(where: { $0.severity == .error && ($0.preset == nil || $0.preset == selectedPreset) }) {
            return .errors
        }
        guard !canSave else { return nil }
        if blockingError && !presetValidationFailed { return .errors }
        guard let owner, owner.generation == generation else { return .collection }
        return owner.deckOptionsSaveBlocker ?? .otherChange
    }

    /// Selecting a preset makes it the target preset (O17.2); edits to the
    /// first one stay in the draft.
    public func selectPreset(_ id: Int64) {
        if deferIfReloading(apply: { [weak self] in self?.selectPreset(id) }, holds: { [weak self] in self?.selectedPreset == id }) { return }
        guard phase == .editing, !addingPreset, !namingPreset else { return }
        selectionRequest &+= 1
        let request = selectionRequest
        commitAll()
        if pendingNumericValidations > 0 {
            // A value typed for the current preset is checked first: its error
            // must show on its own rows, not hide behind another preset's.
            let current = revision, typed = fieldText, pending = editTask
            selectingPreset = true
            selectionTask = Task { [weak self] in
                await pending?.value
                // Text typed while the value was checked cancels the switch,
                // so the new text is never replaced by the other preset's.
                guard let self, self.revision == current, self.selectionRequest == request else { return }
                self.selectingPreset = false
                guard self.typedSince(typed) == false else { return }
                self.switchPreset(to: id)
            }
            return
        }
        selectingPreset = false
        switchPreset(to: id)
    }

    private var selectionRequest: UInt64 = 0
    /// Steps texts the core rewrote as O5.2's text after a commit (typed, written).
    private var canonicalSteps: [DeckOptionsPageRow: (typed: String, written: String)] = [:]

    /// Whether something was typed since `typed` was taken; the core writing a
    /// committed steps text in its own form is not typing.
    private func typedSince(_ typed: [DeckOptionsPageRow: String]) -> Bool {
        fieldText.contains { row, text in
            text != typed[row] && !(canonicalSteps[row].map { $0.typed == typed[row] && $0.written == text } ?? false)
        } || typed.contains { row, _ in fieldText[row] == nil }
    }

    private func switchPreset(to id: Int64) {
        guard id != selectedPreset, presets.contains(where: { $0.id == id }),
              canSwitchPreset else { return }
        selectedPreset = id
        resetFieldText()
        enqueue { try await $0.select(id) }
        requestIgnoreCount()
    }

    /// Sets a numeric row's value: the preset's, or for a scoped row in This
    /// deck only the deck's own. A value outside the range stays in the draft,
    /// where O4's error disables Save (O17.1).
    public func setValue(_ row: DeckOptionsPageRow, _ value: Double) {
        if deferIfReloading(row, apply: { [weak self] in self?.setValue(row, value) }, holds: { [weak self] in self?.value(row) == value }) { return }
        guard phase == .editing, !addingPreset, !namingPreset, value.isFinite, canEdit(row),
              row.kind == .integer || row.kind == .seconds || row.kind == .percent,
              let index = presets.firstIndex(where: { $0.id == selectedPreset }) else { return }
        if row.isScoped, scope(row) == .thisDeck, let field = row.deckField {
            if deckValues[row] != value {
                deckValues[row] = value
                enqueue(numeric: true) { try await $0.set(field, preset: nil, value: .number(value)) }
            }
        } else {
            let preset = selectedPreset
            if presets[index].number(row) != value {
                presets[index].values[row.field] = .number(value)
                enqueue(numeric: true) { try await $0.set(row.field, preset: preset, value: .number(value)) }
            }
        }
        fieldText[row] = formatted(row)
    }

    /// 2C's menu: Use Preset Value drops the deck's own value (and an active
    /// Today-only limit); This deck only gives the deck its own value, the one
    /// it had before or else the value shown. The preset is never changed.
    public func useScope(_ scope: DeckOptionsScope, for row: DeckOptionsPageRow) {
        if deferIfReloading(row, apply: { [weak self] in self?.useScope(scope, for: row) },
                            holds: { [weak self] in self?.scope(row) == scope }) { return }
        // While the row says the options changed elsewhere, a shown Today-only
        // limit may have ended: the scope waits for Reload or Keep Editing.
        guard phase == .editing, !addingPreset, !namingPreset, !changedElsewhere, row.isScoped, scope != .todayOnly,
              scope != self.scope(row), let deckField = row.deckField else { return }
        commit(row)
        let hadToday = todayValues[row] != nil
        switch scope {
        case .preset:
            if let own = deckValues[row] { rememberedDeckValues[row] = own }
            deckValues[row] = nil
            enqueue(numeric: true) { try await $0.set(deckField, preset: nil, value: .none) }
        case .thisDeck:
            guard let start = deckValues[row] ?? rememberedDeckValues[row] ?? value(row) else { return }
            deckValues[row] = start
            enqueue(numeric: true) { try await $0.set(deckField, preset: nil, value: .number(start)) }
        case .todayOnly:
            return
        }
        // Only a choice in this menu ends an active Today-only limit (O9's none).
        if hadToday, let todayField = row.todayField {
            todayValues[row] = nil
            enqueue(numeric: true) { try await $0.set(todayField, preset: nil, value: .none) }
        }
        fieldText[row] = formatted(row)
    }

    /// A choice row's value (1B: a menu, or a pushed list at compact width).
    public func setChoice(_ row: DeckOptionsPageRow, _ value: Int32) {
        if deferIfReloading(apply: { [weak self] in self?.setChoice(row, value) }, holds: { [weak self] in self?.choice(row) == value }) { return }
        guard phase == .editing, !addingPreset, !namingPreset, row.kind == .choice, choices(row).contains(value),
              let index = presets.firstIndex(where: { $0.id == selectedPreset }),
              presets[index].choice(row) != value else { return }
        let preset = selectedPreset
        presets[index].values[row.field] = .number(Double(value))
        enqueue { try await $0.set(row.field, preset: preset, value: .number(Double(value))) }
    }

    public func setOn(_ row: DeckOptionsPageRow, _ on: Bool) {
        if deferIfReloading(apply: { [weak self] in self?.setOn(row, on) }, holds: { [weak self] in self?.isOn(row) == on }) { return }
        guard phase == .editing, !addingPreset, !namingPreset, row.kind == .toggle, isOn(row) != on else { return }
        if row.global {
            globals[row.field] = .boolean(on)
            enqueue { try await $0.set(row.field, preset: nil, value: .boolean(on)) }
        } else if let index = presets.firstIndex(where: { $0.id == selectedPreset }) {
            let preset = selectedPreset
            presets[index].values[row.field] = .boolean(on)
            enqueue { try await $0.set(row.field, preset: preset, value: .boolean(on)) }
        }
    }

    // MARK: Ignore cards reviewed before

    /// The selected preset's stored or edited ignore date text.
    public var ignoreDateText: String { selected.flatMap(Self.ignoreText) ?? "" }

    private static func ignoreText(_ preset: DeckOptionsPagePreset) -> String? {
        if case .text(let text)? = preset.values[DeckOptionsPageRow.ignoreRevlogsBefore.field] { text } else { nil }
    }

    /// Empty and 1970-01-01 both mean no cutoff (`sched/fsrs-items` I1.3).
    public var ignoreEnabled: Bool { !ignoreDateText.isEmpty && ignoreDateText != Self.noCutoff }
    private static let noCutoff = "1970-01-01"

    /// The ignore date as a day the date picker shows: a `YYYY-MM-DD` text no
    /// later than today. Nil for a text the picker cannot show, which stays as stored.
    public var ignoreDate: DateComponents? { Self.day(ignoreDateText).flatMap { Self.isAfterToday($0, opening) ? nil : $0 } }

    /// Today's date (O1), the ignore date's latest choice.
    public var today: DateComponents? { opening.flatMap { Self.day($0.todayDate) } }

    /// Turning the toggle on starts at today's date; off writes the empty text,
    /// or 1970-01-01 again when that was stored, so on and off leave no change.
    public func setIgnoreEnabled(_ on: Bool) {
        guard on != ignoreEnabled, let opening else { return }
        if on {
            setIgnoreText(opening.todayDate)
        } else {
            let stored = opening.presets.first { $0.id == selectedPreset }.flatMap(Self.ignoreText)
            setIgnoreText(stored == Self.noCutoff ? Self.noCutoff : "")
        }
    }

    public func setIgnoreDate(_ day: DateComponents) {
        guard let year = day.year, let month = day.month, let date = day.day else { return }
        setIgnoreText(String(format: "%04d-%02d-%02d", year, month, date))
    }

    private func setIgnoreText(_ text: String) {
        if deferIfReloading(apply: { [weak self] in self?.setIgnoreText(text) }, holds: { [weak self] in self?.ignoreDateText == text }) { return }
        let field = DeckOptionsPageRow.ignoreRevlogsBefore.field
        guard phase == .editing, !addingPreset, !namingPreset, text != ignoreDateText,
              let index = presets.firstIndex(where: { $0.id == selectedPreset }) else { return }
        let preset = selectedPreset
        presets[index].values[field] = .text(text)
        enqueue(numeric: true) { try await $0.set(field, preset: preset, value: .text(text)) }
        requestIgnoreCount()
    }

    /// O2 item 7's count for the selected preset's date, once it is read.
    public var ignoreCount: DeckOptionsIgnoreCount? {
        guard ignoreEnabled, ignoreDate != nil else { return nil }
        return ignoreCounts[IgnoreKey(preset: selectedPreset, date: ignoreDateText)]
    }

    /// Asks M5 for the selected preset's date when its count is not known yet.
    public func requestIgnoreCount() {
        guard phase == .editing, ignoreEnabled, ignoreDate != nil, let session else { return }
        let key = IgnoreKey(preset: selectedPreset, date: ignoreDateText)
        guard ignoreCounts[key] == nil, !ignoreCountRequests.contains(key) else { return }
        ignoreCountRequests.insert(key)
        let current = revision, previous = editTask, earlier = ignoreTask
        ignoreTask = Task {
            await earlier?.value
            // The date reaches the core draft first.
            await previous?.value
            guard current == revision else { return }
            let count = try? await session.ignoreCount(preset: key.preset, date: key.date)
            guard current == revision else { return }
            ignoreCountRequests.remove(key)
            if let count { ignoreCounts[key] = count }
        }
    }

    private static func day(_ text: String) -> DateComponents? {
        let parts = text.split(separator: "-", omittingEmptySubsequences: false)
        guard parts.count == 3, parts[0].count == 4, parts[1].count == 2, parts[2].count == 2,
              let year = Int(parts[0]), let month = Int(parts[1]), let day = Int(parts[2]),
              (1...12).contains(month), (1...31).contains(day) else { return nil }
        // A day the month does not have (2029-02-30) is no date the picker can show.
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        let components = DateComponents(year: year, month: month, day: day)
        guard let date = calendar.date(from: components),
              calendar.dateComponents([.year, .month, .day], from: date) == components else { return nil }
        return components
    }

    private static func isAfterToday(_ day: DateComponents, _ opening: DeckOptionsPageSnapshot?) -> Bool {
        guard let today = opening.flatMap({ Self.day($0.todayDate) }) else { return false }
        return (day.year!, day.month!, day.day!) > (today.year!, today.month!, today.day!)
    }

    // MARK: Presets

    public func beginNewPreset() {
        guard phase == .editing, !addingPreset, !namingPreset, !selectingPreset else { return }
        commitAll()
        selectionRequest &+= 1
        if pendingNumericValidations > 0 {
            let current = revision, request = selectionRequest, typed = fieldText, pending = editTask
            selectingPreset = true
            selectionTask = Task { [weak self] in
                await pending?.value
                guard let self, self.revision == current, self.selectionRequest == request else { return }
                self.selectingPreset = false
                guard self.typedSince(typed) == false else { return }
                self.presentNewPreset()
            }
            return
        }
        presentNewPreset()
    }

    private func presentNewPreset() {
        guard canSwitchPreset, !selectingPreset, !changedElsewhere, let owner, owner.generation == generation,
              owner.deckOptionsAllowed else { return }
        presetName = ""; presetCreationFailed = false
        owner.navigation.present(.newDeckOptionsPreset)
    }

    public var canCreatePreset: Bool {
        phase == .editing && namingPreset && !addingPreset && !changedElsewhere
            && !presetName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && owner?.generation == generation
            && owner?.deckNamesAllowed(host: .main, route: .newDeckOptionsPreset) == true
    }

    public func cancelNewPreset() {
        guard !addingPreset else { return }
        finishNamingPreset()
    }

    private func finishNamingPreset() {
        presetName = ""; presetCreationFailed = false
        if namingPreset { owner?.navigation.dismissSheet() }
    }

    public func createPreset() {
        guard canCreatePreset, let session else { return }
        let name = presetName.trimmingCharacters(in: .whitespacesAndNewlines)
        let current = revision, previous = editTask
        addingPreset = true; presetCreationFailed = false
        selectionRequest &+= 1
        // Reserve editing synchronously before awaiting the pending edit chain.
        // Add returns all canonical values; nothing can overwrite newer input.
        editTask = Task {
            await previous?.value
            guard current == revision else { return }
            if issues.contains(where: { $0.severity == .error && ($0.preset == nil || $0.preset == selectedPreset) }) {
                addingPreset = false; finishNamingPreset()
                return
            }
            let updated: DeckOptionsPageSnapshot
            do { updated = try await session.addPreset(name: name) }
            catch DeckOptionsPageAddError.committedUnread {
                // The core staged the preset but its options could not be read:
                // only a fresh read shows the draft as the core holds it.
                guard current == revision else { return }
                addingPreset = false; finishNamingPreset()
                changedElsewhere = true; draftOutOfStep = true
                return
            } catch {
                guard current == revision else { return }
                addingPreset = false; presetCreationFailed = true
                // A rejected Add leaves the core draft, including earlier edits, intact.
                handlePresetFailure(error)
                return
            }
            guard current == revision else { return }
            // Add committed its staged draft. Reflect it even if the separate
            // validation read fails, and never offer to retry this Add.
            // Existing presets keep the page's draft values, which the core
            // draft holds too; the staged one comes with its defaults.
            let edited = Dictionary(presets.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            presets = updated.presets.map { edited[$0.id] ?? $0 }
            selectedPreset = updated.openingPreset
            resetFieldText()
            await refreshValidation(session, revision: current)
            guard current == revision else { return }
            addingPreset = false; finishNamingPreset()
        }
    }

    private func refreshValidation(_ session: any DeckOptionsPageSession, revision current: UInt64) async {
        guard current == revision else { return }
        guard owner?.generation == generation else { end(.ended); return }
        do {
            let checked = try await session.issues()
            guard current == revision else { return }
            guard owner?.generation == generation else { end(.ended); return }
            issues = checked; presetValidationFailed = false
        } catch {
            guard current == revision else { return }
            guard owner?.generation == generation else { end(.ended); return }
            presetValidationFailed = true
            handlePresetFailure(error)
        }
    }

    private func handlePresetFailure(_ error: any Error) {
        switch error as? BridgeError {
        case .staleGeneration?: end(.ended)
        case .stale?, .notFound?: changedElsewhere = true; draftOutOfStep = true
        case .deckOptionsInvalid(let raw)?: showRefusal(raw)
        default: break
        }
    }

    /// O7.1's refusal: its issues go under their rows. When no row the page
    /// shows explains an error, the alert says that nothing was saved.
    private func showRefusal(_ raw: [OptionIssue]) {
        // The refusal's errors replace the page's; its warnings stay.
        let refused = raw.compactMap(DeckOptionsPageIssue.init)
        issues = refused + issues.filter { $0.severity != .error && !refused.contains($0) }
        presetValidationFailed = false
        let shown = issues.contains { $0.severity == .error && ($0.preset == nil || $0.preset == selectedPreset) }
        if !shown, raw.contains(where: { $0.severity == .error }) { saveFailure = .invalid }
    }

    // MARK: Text fields

    /// The stepper of a percentage row: one whole percent, within the range.
    public func step(_ row: DeckOptionsPageRow, by percent: Int) {
        guard row.kind == .percent else { return }
        // A typed value is where the step starts.
        commit(row)
        guard canEdit(row), let current = value(row) else { return }
        var next = ((current * 100).rounded() + Double(percent)) / 100
        if let range = range(row) { next = min(max(next, range.lowerBound), range.upperBound) }
        setValue(row, next)
    }

    /// The Desired Retention stepper.
    public func stepRetention(by percent: Int) { step(.desiredRetention, by: percent) }

    /// Commits a row's typed text. Text that is not a number changes nothing
    /// and the field shows its value again (O17.1); an Auto Advance time
    /// emptied is 0, Off. A steps text goes to the core, which reads it (O5.1).
    @discardableResult public func commit(_ row: DeckOptionsPageRow) -> Bool {
        guard phase == .editing, !addingPreset, row.isTextual else { return false }
        // Text the field shows unchanged is not parsed back: a stored value
        // with more decimals than the field shows stays as it is.
        let shown = formatted(row)
        guard let text = fieldText[row], text != shown, canEdit(row) else { fieldText[row] = shown; return false }
        if row.kind == .steps { return commitSteps(row, text: text) }
        if let parsed = parse(text, row: row), parsed != value(row) {
            setValue(row, parsed)
            return true
        }
        fieldText[row] = shown
        return false
    }

    private func commitSteps(_ row: DeckOptionsPageRow, text: String) -> Bool {
        guard let index = presets.firstIndex(where: { $0.id == selectedPreset }) else { return false }
        let preset = selectedPreset, field = row.field
        presets[index].values[field] = .text(text)
        presets[index].stepsText[field] = text
        let current = revision
        enqueue(numeric: true) { [weak self] session in
            let parsed = try await session.setSteps(field, preset: preset, text: text)
            guard let self, current == revision, let parsed,
                  let index = presets.firstIndex(where: { $0.id == preset }),
                  presets[index].values[field] == .text(text) else { return }
            // O5.2's text once the core reads the steps; the field shows it
            // unless something else was typed meanwhile.
            presets[index].values[field] = .steps(parsed.minutes)
            presets[index].stepsText[field] = parsed.text
            if preset == selectedPreset, fieldText[row] == text {
                fieldText[row] = parsed.text
                canonicalSteps[row] = (text, parsed.text)
            }
        }
        return true
    }

    /// Commits every row.
    private func commitAll() {
        for row in DeckOptionsPageRow.textual { commit(row) }
    }

    /// The text a row's field shows for the current value.
    public func formatted(_ row: DeckOptionsPageRow) -> String {
        if row.kind == .steps {
            guard let preset = selected else { return "" }
            if case .text(let text)? = preset.values[row.field] { return text }
            return preset.stepsText[row.field] ?? ""
        }
        guard let value = value(row) else { return "" }
        return Self.format(value, kind: row.kind, locale: locale)
    }

    /// A value as its field shows it; also the scope menu's "preset is" value.
    public nonisolated static func format(_ value: Double, kind: DeckOptionsPageRow.Kind, locale: Locale) -> String {
        switch kind {
        // Values come from `f32`: two decimals show 0.9 as "90%", 0.875 as "87.5%".
        case .percent: return value.formatted(.percent.precision(.fractionLength(0...2)).locale(locale))
        // O3: the Auto Advance times show one decimal; 0 is Off, the field's placeholder.
        case .seconds: return value == 0 ? "" : value.formatted(.number.precision(.fractionLength(1)).locale(locale))
        default: return value.formatted(.number.precision(.fractionLength(0...2)).locale(locale))
        }
    }

    private func parse(_ text: String, row: DeckOptionsPageRow) -> Double? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return row.kind == .seconds ? 0 : nil }
        switch row.kind {
        case .percent:
            if let percent = try? Double(trimmed, format: .percent.locale(locale)), percent.isFinite { return percent }
            let digits = trimmed.trimmingCharacters(in: CharacterSet(charactersIn: "%\u{066A}\u{FE6A}\u{FF05}").union(.whitespaces))
            return (try? Double(digits, format: .number.locale(locale))).flatMap { $0.isFinite ? $0 / 100 : nil }
        default:
            return (try? Double(trimmed, format: .number.locale(locale))).flatMap { $0.isFinite ? $0 : nil }
        }
    }

    private func enqueue(numeric: Bool = false, _ edit: @escaping @MainActor (any DeckOptionsPageSession) async throws -> Void) {
        guard let session else { return }
        let current = revision, previous = editTask
        if numeric { pendingNumericValidations += 1 }
        editTask = Task {
            defer { if numeric, current == revision { pendingNumericValidations -= 1 } }
            await previous?.value
            guard current == revision else { return }
            do {
                try await edit(session)
            } catch {
                // The core draft no longer matches this page; read it again.
                if current == revision { changedElsewhere = true; draftOutOfStep = true }
                return
            }
            await refreshValidation(session, revision: current)
        }
    }

    // MARK: Saving

    /// O17.3's save, after committing the field being edited (O15.3). On
    /// success the page closes with `.saved`.
    public func save() {
        guard !changedElsewhere else { return }
        // Errors are checked after the commits below are validated (in the
        // task): a correction just committed must not meet its old error.
        commitAll()
        guard phase == .editing, !addingPreset, !selectingPreset, !namingPreset, hasChanges,
              let session, let owner, owner.generation == generation, owner.deckOptionsAllowed else { return }
        phase = .saving; saveFailure = nil; saveCancelled = false; leftWhileSaving = false
        let current = revision, expected = generation
        task = Task {
            // The edits committed above reach the core draft first (O15.3).
            await editTask?.value
            guard current == revision else { return }
            guard owner.generation == expected else { end(.ended); return }
            // The admitted save goes on after its page left the stack; when it
            // does not save, the draft no page shows ends.
            let refuse = { [self] in phase = .editing; if leftWhileSaving { end(.left) } }
            // Moving to the background before the save started: it never starts.
            if saveCancelled { saveCancelled = false; refuse(); return }
            // A failed issue read leaves cached errors; save validates afresh.
            if hasErrors && !presetValidationFailed {
                refuse()
                if !issues.contains(where: { $0.severity == .error && ($0.preset == nil || $0.preset == selectedPreset) }) {
                    saveFailure = .invalid
                }
                return
            }
            // A change elsewhere arrived meanwhile: its row asks Reload or Keep Editing.
            if changedElsewhere { refuse(); return }
            do {
                let committed = try await session.save()
                guard current == revision else { return }
                guard committed == expected else { end(.ended); return }
                end(.saved)
            } catch {
                guard current == revision else { return }
                phase = .editing
                if leftWhileSaving { end(.left); return }
                switch error as? BridgeError {
                case .deckOptionsInvalid(let raw)?: showRefusal(raw)
                case .stale?: changedElsewhere = true
                case .notFound(table: .deckConfig, key: _)?: changedElsewhere = true; draftOutOfStep = true
                case .notFound?: reload(); saveFailure = .failed
                case .staleGeneration?: end(.ended)
                case .cancelled?: break
                case .busy?, .sessionActive?: saveFailure = .busy
                default: saveFailure = .failed
                }
            }
        }
    }

    // MARK: Leaving

    /// Back, Cancel, Esc or another sidebar row (N20.9). Returns true when the
    /// page may close now; otherwise it asks "Discard changes?" first.
    @discardableResult public func requestLeave() -> Bool {
        if phase == .saving || addingPreset || selectingPreset || namingPreset { return false }
        commitAll()
        if phase == .editing, hasChanges {
            confirmingDiscard = true
            return false
        }
        end(.left)
        return true
    }

    public func discardChanges() {
        guard phase != .saving, !addingPreset else { return }
        confirmingDiscard = false
        end(.left)
    }

    public func keepEditing() { confirmingDiscard = false }

    /// N11.9's row: Keep Editing keeps this draft over the change made
    /// elsewhere; Save then writes it.
    /// The core save refuses a draft read before the change (O7's tables
    /// untouched since its read), so the page's own edits move to a fresh
    /// core draft: the options it did not change take their new values, and
    /// the save checks again from there. A draft whose presets no longer
    /// exist, or whose edits the fresh draft refuses, can only be read again.
    public func keepDraftOverChange() {
        guard changedElsewhere, !draftOutOfStep, phase == .editing, !addingPreset, !namingPreset, !selectingPreset,
              let deckID, let opening, let owner, owner.generation == generation, owner.deckOptionsAllowed else { return }
        commitAll()
        revision &+= 1
        let current = revision, previous = session, pending = editTask
        let draft = (presets: presets, selected: selectedPreset, globals: globals, deckValues: deckValues,
                     todayValues: todayValues, stepsText: Dictionary(uniqueKeysWithValues: presets.map { ($0.id, $0.stepsText) }))
        session = nil; phase = .loading; silentReload = true; pendingNumericValidations = 0
        task = Task {
            await pending?.value
            await previous?.cancel()
            do {
                let fresh = try await openSession(deckID)
                guard current == revision, owner.generation == generation else { await fresh.cancel(); return }
                let base = fresh.snapshot
                var live = base
                for staged in draft.presets.filter({ $0.id < 0 }).sorted(by: { $0.id > $1.id }) {
                    live = try await fresh.addPreset(name: staged.name)
                    guard live.openingPreset == staged.id else { throw DeckOptionsPageAddError.committedUnread }
                }
                var rebased: [DeckOptionsPagePreset] = []
                for var preset in live.presets {
                    let mine = draft.presets.first { $0.id == preset.id }
                    // Staged presets start from the defaults; existing ones from the old read.
                    let before = mine.flatMap { mine in opening.presets.first { $0.id == mine.id } } ?? preset
                    for (field, value) in mine?.values ?? [:] where !value.same(as: before.values[field]) {
                        try await fresh.set(field, preset: preset.id, value: value)
                        preset.values[field] = value
                        if let text = draft.stepsText[preset.id]?[field] { preset.stepsText[field] = text }
                    }
                    rebased.append(preset)
                }
                guard draft.presets.allSatisfy({ mine in rebased.contains { $0.id == mine.id } }) else {
                    throw DeckOptionsPageAddError.committedUnread
                }
                var deckValues = base.deckValues, todayValues = base.todayValues
                for row in DeckOptionsPageRow.scoped {
                    if draft.deckValues[row] != opening.deckValues[row], let field = row.deckField {
                        let value = draft.deckValues[row]
                        try await fresh.set(field, preset: nil, value: value.map(OptionValue.number) ?? .none)
                        deckValues[row] = value
                    }
                    // Ending an active Today-only limit is the one Today-only edit the page makes.
                    if draft.todayValues[row] == nil, opening.todayValues[row] != nil, let field = row.todayField {
                        try await fresh.set(field, preset: nil, value: .none)
                        todayValues[row] = nil
                    }
                }
                var globals = base.globals
                for (field, value) in draft.globals where !value.same(as: opening.globals[field]) {
                    try await fresh.set(field, preset: nil, value: value)
                    globals[field] = value
                }
                if draft.selected != live.openingPreset { try await fresh.select(draft.selected) }
                let checked = try await fresh.issues()
                guard current == revision else { await fresh.cancel(); return }
                session = fresh; self.opening = base
                presets = rebased; selectedPreset = draft.selected
                self.globals = globals; self.deckValues = deckValues; self.todayValues = todayValues
                presetMissing = base.presetMissing; issues = checked
                changedElsewhere = false; draftOutOfStep = false; presetValidationFailed = false
                ignoreCounts = [:]; ignoreCountRequests = []
                resetFieldText()
                phase = .editing
                applyDeferredEdits()
                if changedWhileLoading { changedWhileLoading = false; readAgainAfterChange() }
            } catch {
                guard current == revision else { return }
                // The edits could not move: the row stays, with Reload only.
                silentReload = false; deferredEdits = []
                phase = .editing; changedElsewhere = true; draftOutOfStep = true
            }
        }
    }

    /// The shell acknowledges an outcome once it has returned to the deck page.
    public func acknowledgeOutcome() { outcome = nil }

    private func end(_ outcome: Outcome) {
        revision &+= 1
        let previous = session, closing = deckID
        session = nil; opening = nil; presets = []; issues = []; fieldText = [:]
        globals = [:]; deckValues = [:]; todayValues = [:]; rememberedDeckValues = [:]
        ignoreCounts = [:]; ignoreCountRequests = []; silentReload = false; deferredEdits = []; reloadPending = false; canonicalSteps = [:]
        changedElsewhere = false; draftOutOfStep = false; confirmingDiscard = false
        presetValidationFailed = false
        finishNamingPreset(); addingPreset = false; selectingPreset = false
        deckID = nil; phase = .closed; self.outcome = outcome
        if let previous { Task { await previous.cancel() } }
        // The model, not the view, returns to the deck page (a page that is
        // not on screen, after a layout switch, still closes), for every
        // outcome, so a generation that ends never leaves a closed page behind.
        if let closing { owner?.navigation.popDeckOptions(DeckID(closing)) }
    }

    /// The page left its stack (`AppNavigation.onDeckOptionsLeft`): the draft
    /// ends in whatever phase, without asking; a running save completes.
    func pageLeft() {
        guard phase != .closed else { return }
        // An admitted save finishes; if it fails, the draft that no page
        // shows ends then (save()).
        if phase == .saving { leftWhileSaving = true; return }
        end(.left)
    }
    private var leftWhileSaving = false
    /// Background asked to cancel the save in progress (cancelAndDrain).
    private var saveCancelled = false
    /// A relevant change arrived while the snapshot was being read.
    private var changedWhileLoading = false

    // MARK: Collection events

    /// A committed change set (`ReviewCollection.receive`). A change to the
    /// decks, presets or config reloads silently while the draft is unchanged,
    /// and otherwise shows N11.9's row.
    func changesCommitted(_ changes: ChangeSet, generation eventGeneration: UInt64) {
        guard eventGeneration == generation, let deckID,
              changes.wholeCollection || changes.decks.contains(where: { $0.id == deckID }) || !changes.deckConfigs.isEmpty
                || changes.configKeys.contains(where: { Self.globalKeys.contains($0.name) })
        else { return }
        // The read in flight may predate this change: read again once it lands.
        if phase == .loading { changedWhileLoading = true; return }
        guard phase == .editing else { return }
        readAgainAfterChange()
    }

    /// A change elsewhere: a changed draft shows N11.9's row; a clean one is
    /// read again silently, now or once the collection admits the read.
    private func readAgainAfterChange() {
        if hasChanges || namingPreset || addingPreset || selectingPreset {
            changedElsewhere = true
        } else if owner?.deckOptionsAllowed ?? false {
            reload()
            silentReload = phase == .loading
        } else {
            reloadPending = true
        }
    }

    /// The page asks while a pending read waits (`reloadPending`): it runs
    /// once the collection admits it.
    public var pendingReloadAdmitted: Bool { reloadPending && phase == .editing && owner?.deckOptionsAllowed == true }

    public func reloadIfPending() {
        guard pendingReloadAdmitted else { return }
        reloadPending = false
        readAgainAfterChange()
    }

    /// Reload is offered only while the collection admits the read.
    public var canReload: Bool {
        phase != .saving && phase != .closed && !addingPreset && !namingPreset && !selectingPreset
            && owner?.generation == generation && owner?.deckOptionsAllowed == true
    }

    /// The three global options' collection keys (O2 item 4).
    private static let globalKeys: Set<String> = ["newCardsIgnoreReviewLimit", "applyAllParentLimits", "loadBalancerEnabled"]

    /// The study day changed: a Today-only limit the page shows may have
    /// ended, so the draft is read again (a changed one shows N11.9's row).
    /// A clean draft is read again on every day change, so today's date (the
    /// ignore date's bound) follows too; a changed one only when it shows a
    /// Today-only limit, which then waits for Reload or Keep Editing.
    func dayChanged() {
        if phase == .loading { changedWhileLoading = true; return }
        guard phase == .editing, !todayValues.isEmpty || !hasChanges else { return }
        readAgainAfterChange()
    }

    /// The collection's generation ended or it is no longer ready.
    func invalidate() {
        guard phase != .closed else { return }
        end(.ended)
    }

    func cancelAndDrain() async {
        if phase == .saving { saveCancelled = true }
        let current = session
        await current?.cancel()
        await selectionTask?.value
        await editTask?.value
        await task?.value
        await ignoreTask?.value
    }

    public func waitForCompletion() async {
        await selectionTask?.value
        await editTask?.value
        await task?.value
        await ignoreTask?.value
    }
}

/// The core staged a preset whose page could not then be read.
enum DeckOptionsPageAddError: Error { case committedUnread }

/// The production session: the core draft, whose five deck values stay as
/// stored until the page changes one (O17.3).
@MainActor
final class CoreDeckOptionsPageSession: DeckOptionsPageSession {
    private let editor: CoreDeckOptionsEditor
    private(set) var snapshot: DeckOptionsPageSnapshot
    private var saveJob: CoreDeckOptionsSaveJob?

    private init(editor: CoreDeckOptionsEditor, snapshot: DeckOptionsPageSnapshot) {
        self.editor = editor; self.snapshot = snapshot
    }

    static func open(deck: Int64) async throws -> CoreDeckOptionsPageSession {
        let editor = try await CoreDeckOptionsService().startRead(deck: deck).value()
        let raw = try await editor.edit(.keep(fields: DeckOptionsEdit.deckValues))
        return CoreDeckOptionsPageSession(editor: editor, snapshot: try await Self.page(raw))
    }

    func select(_ preset: Int64) async throws { _ = try await editor.edit(.select(preset: preset)) }

    func set(_ field: OptionField, preset: Int64?, value: OptionValue) async throws {
        _ = try await editor.edit(.set(preset: preset, field: field, value: value))
    }

    func setSteps(_ field: OptionField, preset: Int64, text: String) async throws -> (minutes: [Float], text: String)? {
        // The core reads the text (O5.1): steps when valid, else the text, which O4 refuses.
        _ = try await editor.edit(.set(preset: preset, field: field, value: .text(text)))
        let service = CoreDeckOptionsService()
        let parsed = try await service.parseSteps(text)
        guard !parsed.issues.contains(where: { $0.severity == .error }) else { return nil }
        return (parsed.minutes, try await service.formatSteps(parsed.minutes))
    }

    func addPreset(name: String) async throws -> DeckOptionsPageSnapshot {
        let raw = try await editor.edit(.add(name: name))
        // From here the Add is in the core draft: a failure only reading it is not a refused Add.
        do { snapshot = try await Self.page(raw) } catch { throw DeckOptionsPageAddError.committedUnread }
        return snapshot
    }

    func issues() async throws -> [DeckOptionsPageIssue] {
        try await editor.validate().compactMap(DeckOptionsPageIssue.init)
    }

    func ignoreCount(preset: Int64, date: String) async throws -> DeckOptionsIgnoreCount {
        let count = try await editor.startIgnoreCount(preset: preset, date: date).value()
        return DeckOptionsIgnoreCount(included: count.included, total: count.total, warning: count.warning)
    }

    func save() async throws -> UInt64 {
        saving = true; cancelRequested = false
        defer { saving = false; saveJob = nil }
        let job = try await editor.startSave()
        saveJob = job
        // A cancel that arrived while the handle was on its way.
        if cancelRequested { try? await job.job.cancel() }
        return try await job.value().summary.generation
    }

    /// Cancels a running save, also one whose job handle has not arrived
    /// yet; the draft stays usable and a save that committed reports so.
    func cancel() async {
        if saving { cancelRequested = true }
        try? await saveJob?.job.cancel()
    }
    private var saving = false, cancelRequested = false

    /// O2's snapshot as the page's values. The core's counts already apply
    /// O6.1 for its selection; the page keeps the stored count and applies it
    /// itself, so a selection shows at once. Step lists come with O5.2's text.
    static func page(_ raw: DeckOptionsSnapshot) async throws -> DeckOptionsPageSnapshot {
        func number(_ value: OptionValue?) -> Double? { if case .number(let v)? = value { v } else { nil } }
        let service = CoreDeckOptionsService()
        var presets: [DeckOptionsPagePreset] = []
        for preset in raw.presets {
            var stored = preset.useCount
            if preset.key >= 0, preset.key == raw.selectedPreset, stored > 0 { stored -= 1 }
            if preset.key == raw.assignedPreset { stored += 1 }
            var texts: [OptionField: String] = [:]
            for field in [OptionField.learnSteps, .relearnSteps] {
                switch preset.values[field] {
                case .steps(let minutes)?: texts[field] = try await service.formatSteps(minutes)
                case .text(let text)?: texts[field] = text
                default: break
                }
            }
            presets.append(DeckOptionsPagePreset(id: preset.key, name: preset.name, storedUseCount: stored,
                                                 values: preset.values, stepsText: texts))
        }
        var ranges: [DeckOptionsPageRow: ClosedRange<Double>] = [:]
        var choices: [DeckOptionsPageRow: [Int32]] = [:]
        for row in DeckOptionsPageRow.allCases {
            guard let meta = raw.metadata.first(where: { $0.field == row.field }) else { continue }
            if let minimum = meta.minimum, let maximum = meta.maximum, minimum <= maximum { ranges[row] = minimum...maximum }
            if row.kind == .choice { choices[row] = meta.choices }
        }
        var deckValues: [DeckOptionsPageRow: Double] = [:], todayValues: [DeckOptionsPageRow: Double] = [:]
        for row in DeckOptionsPageRow.scoped {
            if let field = row.deckField, let value = number(raw.deckValues[field]) { deckValues[row] = value }
            // The core holds a Today-only limit as a deck value only while it is active (O2 item 3).
            if let field = row.todayField, let value = number(raw.deckValues[field]) { todayValues[row] = value }
        }
        return DeckOptionsPageSnapshot(deckID: raw.deck, deckName: raw.name, assignedPreset: raw.assignedPreset,
            openingPreset: raw.selectedPreset, presetMissing: raw.presetMissing, presets: presets, globals: raw.globals,
            deckValues: deckValues, todayValues: todayValues, ranges: ranges, choices: choices, todayDate: raw.todayDate,
            ignoreCount: raw.ignoreCount.map { DeckOptionsIgnoreCount(included: $0.included, total: $0.total, warning: $0.warning) })
    }
}
