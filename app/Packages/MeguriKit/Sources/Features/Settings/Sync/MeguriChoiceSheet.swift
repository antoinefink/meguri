import AppModel
import CoreBridge
import DesignSystem
import SwiftUI

/// N15.3: the one sheet that asks which collection to keep, from the first read
/// to the end. It shows what each side alone holds; a Keep button is the
/// confirmation, bound by the core to the facts shown (MP6.3). Changed facts
/// are read again and need a new choice.
public struct MeguriChoiceSheet: View {
    let collection: ReviewCollection
    let choice: MeguriCollectionChoice
    /// Rendering fixtures only: a comparison with no core behind it.
    var fixture: MeguriSetupComparisonState?
    @Environment(\.appClock) private var clock
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @State private var cancelling = false
    @State private var showsCounts = false
    @State private var fold = FoldGeometry()
    @State private var width: CGFloat = 0
    @State private var contentHeight: CGFloat = 0
    @State private var effectHeights: [Bool: CGFloat] = [:]
    #if os(macOS)
    /// Keyboard focus starts on Cancel: neither replacement reads as the default (N15.3).
    @FocusState private var cancelFocused: Bool
    #endif

    public init(collection: ReviewCollection, choice: MeguriCollectionChoice) {
        self.collection = collection; self.choice = choice
    }
    init(collection: ReviewCollection, choice: MeguriCollectionChoice, fixture: MeguriSetupComparisonState) {
        self.collection = collection; self.choice = choice; self.fixture = fixture
    }

    private var sync: SyncCoordinator { collection.sync }
    private var state: MeguriSetupComparisonState { fixture ?? sync.meguriSetupComparison }
    private var comparison: MeguriSetupComparison? { if case .ready(let value) = state { value } else { nil } }
    private var row: MeguriSetupRow { choice.facts?.row ?? .ask }
    /// A changed endpoint or account whose server is empty, or media files on a
    /// device with no collection (MP6.3).
    private var oneDirection: Bool { row == .askUploadOnly || row == .askDownloadOnly }
    private var reading: Bool { choice.phase == .reading || (choice.phase == .choosing && !oneDirection && state == .reading) }

    public var body: some View {
        page
            .interactiveDismissDisabled()
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("sync.keepCollection.sheet")
            .onChange(of: choice.observed(sync), initial: true) { _, _ in
                if fixture == nil { choice.follow(sync) }
            }
            .onChange(of: choice.phase) { _, phase in
                if phase == .stopped, cancelling { cancelled() }
                if phase == .settled { collection.closeMeguriChoice() }
                if phase == .choosing {
                    cancelling = false
                    #if os(macOS)
                    cancelFocused = true
                    #endif
                }
                if phase == .done { AccessibilityNotification.Announcement(title).post() }
            }
    }
    @ViewBuilder private var page: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: Spacing.medium) {
            heading
            // A long list scrolls; the buttons stay in reach on a small display.
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.medium) { content }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: min(contentHeight, Self.tallestContent))
            HStack(spacing: Spacing.small) {
                Spacer(minLength: 0)
                leadingAction
                trailingAction
            }
        }
        .padding(Spacing.large)
        .frame(width: ContentWidth.readable)
        .fixedSize(horizontal: false, vertical: true)
        .defaultFocus($cancelFocused, true)
        .task { cancelFocused = true }
        #else
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.medium) {
                    heading
                    content
                }
                .padding()
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { leadingAction }
                ToolbarItem(placement: .confirmationAction) { trailingAction }
            }
        }
        #endif
    }

    #if os(macOS)
    /// With the title and the buttons, what the smallest Mac display shows.
    private static let tallestContent: CGFloat = 520
    #endif

    // MARK: Heading

    private var title: String {
        switch choice.phase {
        case .reading: SyncText.value("sync.keep.title")
        case .choosing:
            switch row {
            case .askUploadOnly: SyncText.value("sync.keep.uploadOnly.title")
            case .askDownloadOnly: SyncText.value("sync.keep.downloadOnly.title.meguri")
            default: SyncText.value("sync.keep.title")
            }
        case .transferring:
            choice.keeps == .keepDevice ? MeguriChoiceText.named("sync.choice.keeping.device") : SyncText.value("sync.choice.keeping.server")
        case .done: MeguriChoiceText.named(choice.keeps == .keepDevice ? "sync.choice.done.device" : "sync.choice.done.server")
        case .stopped, .settled: SyncText.value("sync.choice.stopped.title")
        }
    }
    private var message: String? {
        switch choice.phase {
        case .reading: MeguriChoiceText.named("sync.choice.reading")
        case .choosing:
            switch row {
            case .askUploadOnly: SyncText.value("sync.keep.uploadOnly.message.meguri")
            case .askDownloadOnly: SyncText.value("sync.keep.downloadOnly.message.meguri")
            default:
                switch state {
                case .reading: MeguriChoiceText.named("sync.choice.reading")
                case .ready(let value): MeguriChoiceText.summary(value)
                case .unavailable: SyncText.value("sync.choice.summary.unavailable")
                }
            }
        case .transferring, .done, .settled: nil
        case .stopped: stoppedText
        }
    }
    /// A failure's own sentence says whether anything was replaced; without one, the status row's.
    private var stoppedText: String {
        if let key = sync.meguriFailureKey, key.hasPrefix("sync.") { return SyncText.value(key) }
        return SyncStatusCopy.detail(sync, now: clock.now()) ?? SyncText.value("sync.needsYou.meguri.setupFailed")
    }
    private var notice: String? {
        guard choice.phase == .choosing else { return nil }
        return switch sync.meguriSetupNoticeKey {
        case "sync.meguri.setup.error.remoteChanged"?: SyncText.value("sync.choice.changed.server")
        case "sync.meguri.setup.error.localChanged"?: MeguriChoiceText.named("sync.choice.changed.device")
        default: nil
        }
    }
    private var heading: some View {
        VStack(alignment: .leading, spacing: Spacing.xSmall) {
            Text(title).font(.title3.bold())
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("sync.keepCollection.title")
            if let notice {
                Label(notice, systemImage: "arrow.trianglehead.2.clockwise.rotate.90")
                    .accessibilityIdentifier("sync.keepCollection.changed")
            }
            if let message {
                Text(message).foregroundStyle(.secondary)
                    .accessibilityIdentifier("sync.keepCollection.message")
            }
            if reading {
                ProgressView().progressViewStyle(.linear)
                    .accessibilityLabel(title)
                    .accessibilityIdentifier("sync.keepCollection.progress")
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    // MARK: Pages

    @ViewBuilder private var content: some View {
        switch choice.phase {
        case .reading, .choosing:
            if oneDirection, choice.phase == .choosing { oneDirectionForm } else { question }
        case .transferring: transfer
        case .done: done
        case .stopped, .settled: EmptyView()
        }
    }
    @ViewBuilder private var question: some View {
        if let comparison, !comparison.versions.isEmpty {
            VStack(alignment: .leading, spacing: Spacing.small) {
                Text(SyncText.value("sync.choice.versions.title"))
                    .font(.headline).accessibilityAddTraits(.isHeader)
                differenceRows(MeguriChoiceText.versionRows(comparison.versions))
            }
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("sync.keepCollection.versions")
        }
        columns {
            side(.device)
            side(.server)
        }
        Label(SyncText.value("sync.choice.safety"), systemImage: "externaldrive")
            .font(.footnote).foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("sync.keepCollection.safety")
        if let facts = choice.facts {
            if state == .unavailable {
                if facts.unsent { Text(SyncText.value("sync.meguri.preview.unsent")).font(.footnote).foregroundStyle(.secondary) }
                counts(facts.device, facts.server)
            } else {
                VStack(alignment: .leading, spacing: Spacing.xSmall) {
                    // Otherwise SwiftUI assigns the disclosure identifier to the expanded grid
                    // and includes the grid in the button's touch target.
                    DisclosureGroup(SyncText.value("sync.choice.counts"), isExpanded: $showsCounts) { EmptyView() }
                        .accessibilityIdentifier("sync.keepCollection.counts")
                    if showsCounts { counts(facts.device, facts.server) }
                }
            }
        }
    }
    private var beside: Bool { !dynamicTypeSize.isAccessibilitySize && (fold.acrossWidth != nil || width >= Self.besideWidth) }
    /// Side by side where both fit, each on its own side of a fold; otherwise one above the other.
    @ViewBuilder private func columns(@ViewBuilder _ content: () -> some View) -> some View {
        let layout = beside ? AnyLayout(FoldAvoidingRow(fold: fold.acrossWidth, spacing: Spacing.medium))
            : AnyLayout(VStackLayout(spacing: Spacing.medium))
        layout { content() }
            .frame(maxWidth: .infinity)
            .onGeometryChange(for: Placement.self) { proxy in
                Placement(width: proxy.size.width, fold: FoldGeometry(proxy))
            } action: { value in width = value.width; fold = value.fold }
    }
    private nonisolated struct Placement: Equatable, Sendable { var width: CGFloat, fold: FoldGeometry }
    /// Two of the longest Keep button, in English, at the largest standard text size.
    private static let besideWidth: CGFloat = 520

    @ViewBuilder private func side(_ side: MeguriChoiceText.Side) -> some View {
        let device = side == .device
        let facts = device ? choice.facts?.device : choice.facts?.server
        GroupBox {
            VStack(alignment: .leading, spacing: Spacing.small) {
                VStack(alignment: .leading, spacing: Spacing.xxSmall) {
                    Label(device ? MeguriChoiceText.named("sync.choice.thisDevice") : SyncText.value("sync.service.meguri"),
                          systemImage: device ? MeguriChoiceText.deviceSymbol : "cloud")
                        .font(.headline)
                        .accessibilityAddTraits(.isHeader)
                    if !reading {
                        Text(MeguriChoiceText.activity(side, comparison: comparison, fallback: facts, now: clock.now()))
                            .font(.footnote).foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier(device ? "sync.keepCollection.device.activity" : "sync.keepCollection.server.activity")
                    }
                }
                if reading || comparison.map({ MeguriChoiceText.showsOnly(side, $0) }) == true {
                    differences(side)
                }
                Spacer(minLength: 0)
                VStack(alignment: .leading, spacing: Spacing.xSmall) {
                    Button(role: .destructive) { answer(device ? .keepDevice : .keepServer) } label: {
                        Text(device ? MeguriChoiceText.named("sync.choice.keep.device") : SyncText.value("sync.choice.keep.server"))
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.large)
                    .disabled(reading || working || choice.phase != .choosing)
                    .accessibilityIdentifier(device ? "sync.keepCollection.keepDevice" : "sync.keepCollection.keepService")
                    if !reading {
                        Text(consequence(side)).font(.footnote).foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { effectHeights[device] = $0 }
                            // Side by side, the two Keep buttons stand on one line.
                            .frame(minHeight: beside ? effectHeights.values.max() : nil, alignment: .top)
                            .accessibilityIdentifier(device ? "sync.keepCollection.keepDevice.effect" : "sync.keepCollection.keepService.effect")
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(Spacing.xSmall)
        }
        .accessibilityElement(children: .contain)
    }
    @ViewBuilder private func differences(_ side: MeguriChoiceText.Side) -> some View {
        let device = side == .device
        VStack(alignment: .leading, spacing: Spacing.xSmall) {
            Text(device ? MeguriChoiceText.named("sync.choice.only.device") : SyncText.value("sync.choice.only.server"))
                .font(.subheadline).foregroundStyle(.secondary)
            if let comparison {
                let rows = MeguriChoiceText.rows(device ? comparison.device : comparison.server, now: clock.now())
                differenceRows(rows)
                if rows.isEmpty {
                    Label(device ? SyncText.value("sync.choice.only.none.device") : MeguriChoiceText.named("sync.choice.only.none.server"),
                          systemImage: "checkmark")
                        .foregroundStyle(.secondary)
                }
            } else {
                Text(SyncText.value("sync.choice.readingSide")).foregroundStyle(.secondary)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }
    private func differenceRows(_ rows: [MeguriChoiceText.Row]) -> some View {
        ForEach(rows) { row in
            Label {
                VStack(alignment: .leading) {
                    Text(row.title)
                    if let detail = row.detail { Text(detail).font(.footnote).foregroundStyle(.secondary) }
                }
            } icon: { Image(systemName: row.symbol).foregroundStyle(.secondary) }
            .accessibilityElement(children: .combine)
        }
    }
    /// What the choice loses is on the other side.
    private func consequence(_ kept: MeguriChoiceText.Side) -> String {
        let loss = if let comparison {
            MeguriChoiceText.loss(kept == .device ? .server : .device, comparison, now: clock.now())
        } else {
            kept == .device ? SyncText.value("sync.choice.replaces.server") : MeguriChoiceText.named("sync.choice.replaces.device")
        }
        return kept == .device ? loss + " " + SyncText.value("sync.choice.otherDevices.wait") : loss
    }
    private func counts(_ device: MeguriSetupSide?, _ server: MeguriSetupSide?) -> some View {
        Grid(alignment: .leading, horizontalSpacing: Spacing.medium, verticalSpacing: Spacing.xSmall) {
            GridRow {
                Text(verbatim: "").accessibilityHidden(true)
                Text(MeguriChoiceText.named("sync.choice.thisDevice")).gridColumnAlignment(.trailing)
                    .accessibilityHidden(true)
                Text(SyncText.value("sync.service.meguri")).gridColumnAlignment(.trailing)
                    .accessibilityHidden(true)
            }
            .font(.subheadline).foregroundStyle(.secondary)
            count("sync.counts.notes", device?.notes.formatted(), server?.notes.formatted())
            count("sync.counts.cards", device?.cards.formatted(), server?.cards.formatted())
            count("sync.counts.reviews", device?.reviews.formatted(), server?.reviews.formatted())
            count("sync.counts.lastReview", instant(device?.lastReviewMs), instant(server?.lastReviewMs))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("sync.keepCollection.totals")
    }
    private func count(_ key: String, _ device: String?, _ server: String?) -> some View {
        let none = SyncText.value("sync.choice.counts.none")
        return GridRow {
            Text(SyncText.value(key)).frame(maxWidth: .infinity, alignment: .leading)
                // Each number with the side it belongs to.
                .accessibilityValue([(MeguriChoiceText.named("sync.choice.thisDevice"), device), (SyncText.value("sync.service.meguri"), server)]
                    .map { $0.0 + ": " + ($0.1 ?? none) }.formatted(.list(type: .and)))
            Text(device ?? "–").monospacedDigit()
                .accessibilityHidden(true)
            Text(server ?? "–").monospacedDigit()
                .accessibilityHidden(true)
        }
        .foregroundStyle(device == server ? .secondary : .primary)
    }
    private func instant(_ value: Int64?) -> String? { value.map { SyncText.instant($0, now: clock.now()) } }

    /// T19.3's short confirmation: only one collection can be kept.
    @ViewBuilder private var oneDirectionForm: some View {
        let upload = row == .askUploadOnly
        GroupBox {
            VStack(alignment: .leading, spacing: Spacing.small) {
                LabeledContent(SyncText.value("sync.meguri.preview.server"), value: sync.meguriEndpoint)
                if !choice.account.isEmpty {
                    LabeledContent(SyncText.value("sync.settings.account"), value: choice.account)
                        .accessibilityIdentifier("sync.keepCollection.account")
                }
                if upload, let device = choice.facts?.device {
                    LabeledContent(SyncText.value("sync.counts.notes"), value: device.notes.formatted())
                    LabeledContent(SyncText.value("sync.counts.cards"), value: device.cards.formatted())
                    LabeledContent(SyncText.value("sync.counts.reviews"), value: device.reviews.formatted())
                }
                if let server = choice.facts?.server, !upload {
                    LabeledContent(SyncText.value("sync.counts.notes"), value: server.notes.formatted())
                    LabeledContent(SyncText.value("sync.counts.cards"), value: server.cards.formatted())
                    LabeledContent(SyncText.value("sync.counts.reviews"), value: server.reviews.formatted())
                }
                // With no collection here, its media files are what is counted.
                if !upload, let media = choice.facts?.device?.mediaFiles {
                    LabeledContent(SyncText.value("sync.counts.mediaFiles"), value: media.formatted())
                }
            }
            .padding(Spacing.xSmall)
        }
        Button(role: .destructive) { answer(upload ? .keepDevice : .keepServer) } label: {
            Text(SyncText.value(upload ? "sync.keep.uploadOnly.confirm" : "sync.keep.downloadOnly.confirm"))
                .frame(maxWidth: .infinity)
        }
        .buttonStyle(.bordered)
        .controlSize(.large)
        .disabled(working)
        .accessibilityIdentifier(upload ? "sync.keepCollection.keepDevice" : "sync.keepCollection.keepService")
        VStack(alignment: .leading, spacing: Spacing.xSmall) {
            if upload { Text(SyncText.value("sync.meguri.preview.otherClients")) }
            Text(SyncText.value("sync.meguri.preview.media"))
        }
        .font(.footnote).foregroundStyle(.secondary)
        .fixedSize(horizontal: false, vertical: true)
    }
    private var transfer: some View {
        VStack(alignment: .leading, spacing: Spacing.medium) {
            ForEach(Array(choice.steps.enumerated()), id: \.offset) { index, key in
                Label {
                    Text(MeguriChoiceText.step(key))
                        .foregroundStyle(index > choice.step ? .secondary : .primary)
                } icon: {
                    Image(systemName: index < choice.step ? "checkmark.circle.fill" : index == choice.step ? "circle.dotted" : "circle")
                        .foregroundStyle(index == choice.step ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                }
                .accessibilityElement(children: .combine)
                .accessibilityValue(SyncText.value(index < choice.step ? "sync.choice.step.state.done"
                    : index == choice.step ? "sync.choice.step.state.now" : "sync.choice.step.state.later"))
            }
            // One bar keeps its place when a step has no measure.
            ProgressView(value: choice.fraction, total: 1)
                .progressViewStyle(.linear)
                .accessibilityLabel(MeguriChoiceText.step(choice.steps[choice.step]))
                .accessibilityIdentifier("sync.keepCollection.progress")
        }
    }
    @ViewBuilder private var done: some View {
        VStack(alignment: .leading, spacing: Spacing.small) {
            if choice.replacedOther {
                Text(choice.keeps == .keepDevice ? SyncText.value("sync.choice.done.backup.server")
                    : MeguriChoiceText.named("sync.choice.done.backup.device"))
            }
            if sync.meguriStage == .media { Text(SyncText.value("sync.choice.done.media")) }
            if choice.replacedOther, choice.keeps == .keepDevice {
                Text(SyncText.value("sync.choice.done.otherDevices"))
            }
        }
        .foregroundStyle(.secondary)
        .fixedSize(horizontal: false, vertical: true)
        #if !os(macOS)
        if showsBackups { backupsButton.buttonStyle(.bordered).controlSize(.large) }
        #endif
    }

    // MARK: Actions

    private var working: Bool { cancelling || (fixture == nil && sync.meguriBusy) }
    /// Settings cannot open under a review, or under the Settings sheet itself.
    private var showsBackups: Bool {
        choice.replacedOther && collection.navigation.review == nil && collection.navigation.sheet != .accountSync
    }
    private var backupsButton: some View {
        Button(SyncText.value("sync.choice.done.showBackups")) {
            collection.closeMeguriChoice()
            collection.showBackups()
        }
        .accessibilityIdentifier("sync.keepCollection.showBackups")
    }
    @ViewBuilder private var leadingAction: some View {
        switch choice.phase {
        case .reading, .choosing: cancelButton
        case .transferring: if choice.canCancel { cancelButton } else { closeButton }
        case .done:
            #if os(macOS)
            if showsBackups { backupsButton }
            #else
            EmptyView()
            #endif
        case .stopped, .settled: closeButton
        }
    }
    @ViewBuilder private var trailingAction: some View {
        switch choice.phase {
        case .done:
            Button(SyncText.value("sync.choice.done.close")) { collection.closeMeguriChoice() }
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("sync.keepCollection.done")
        case .stopped where sync.meguriCanChoose:
            Button(SyncText.value("sync.recovery.tryAgain")) { sync.startMeguriSetup(keepingService: sync.meguriSetupKeepsService) }
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("sync.keepCollection.tryAgain")
        default: EmptyView()
        }
    }
    private var cancelButton: some View {
        // Cancel is always available: only its own run disables it.
        Button(SyncText.value("sync.service.cancel"), role: .cancel, action: cancel)
            .keyboardShortcut(.cancelAction)
            .disabled(cancelling)
            #if os(macOS)
            .focused($cancelFocused)
            #endif
            .accessibilityIdentifier("sync.keepCollection.cancel")
    }
    /// The work continues behind the status button.
    private var closeButton: some View {
        Button(SyncText.value("sync.choice.close"), role: .cancel) { collection.closeMeguriChoice() }
            .keyboardShortcut(.cancelAction)
            .accessibilityIdentifier("sync.keepCollection.close")
    }
    private func answer(_ value: MeguriSetupChoice) {
        choice.answered()
        sync.answerMeguriSetup(value)
    }
    /// MP6.3, V27.4: during setup Cancel leaves the service Off, which removes
    /// the sign-in; from a status action it changes nothing but the sheet.
    private func cancel() {
        cancelling = true
        // The core says whether a running transfer could still be stopped: the
        // sheet closes when it was, and shows the end when it was not.
        if choice.phase == .transferring { sync.cancelMeguriPreparation(); return }
        choice.closing = true
        Task {
            if sync.meguriBusy {
                sync.cancelMeguriPreparation()
                // A question asked at the last moment is withdrawn too.
                await sync.waitForMeguriAction()
            }
            await leave()
        }
    }
    /// The transfer ended after Cancel. Only setup that can run again was
    /// stopped before anything was sent; any other end stays on the sheet.
    private func cancelled() {
        guard sync.meguriCanChoose else { cancelling = false; return }
        choice.closing = true
        Task { await leave() }
    }
    private func leave() async {
        if await sync.cancelMeguriSetup() {
            let removed = await sync.removeMeguriConnection()
            collection.syncPresentation.serviceChangeFailed = !removed
        }
        collection.closeMeguriChoice()
    }
}
