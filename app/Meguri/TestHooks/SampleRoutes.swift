#if MEGURI_TEST_HOOKS
import AppModel
import CoreBridge
import CryptoKit
import DesignSystem
import SwiftUI
#if os(iOS) && targetEnvironment(simulator)
import ImageOcclusion
#endif
#if !os(macOS)
import UIKit
#endif

extension TestHooks {
    /// Three sample routes, one per presentation kind (U7): a screen, a sheet
    /// and an error state. The sheet shows what the launch overrides did, read
    /// back from the app rather than from the options, so tests can check them.
    /// A fourth, `sample/defects`, holds deliberate defects for the agent
    /// loop's hierarchy check (U8). `sample/deck-overview/<state>` and
    /// `sample/touch-targets` serve the verification tooling (U10).
    enum SampleRoutes {
        static func register(in registry: inout RouteRegistry) {
            registry.register("sample/screen") { _ in
                .screen {
                    Text("Sample screen")
                        .accessibilityIdentifier("sample.screen.title")
                }
            }
            registry.register("sample/sheet") { context in
                .sheet {
                    SampleSheet(configuration: context.configuration)
                }
            }
            #if os(iOS) && targetEnvironment(simulator)
            registry.register("sample/mask-editor") { _ in
                .sheet { SampleMaskEditor() }
            }
            #endif
            registry.register("sample/defects") { _ in
                .screen {
                    SampleDefects()
                }
            }
            registry.register("sample/deck-overview/empty") { _ in .screen { SampleDeckOverview.preview(.empty) } }
            registry.register("sample/deck-overview/typical") { _ in .screen { SampleDeckOverview.preview(.typical) } }
            registry.register("sample/deck-overview/overflow") { _ in .screen { SampleDeckOverview.preview(.overflow) } }
            registry.register("sample/deck-overview/error") { _ in .screen { SampleDeckOverview.preview(.error) } }
            registry.register("sample/deck-overview/loading") { _ in .screen { SampleDeckOverview.preview(.loading) } }
            registry.register("sample/touch-targets") { _ in .screen { SampleTouchTargets() } }
            registry.register("sample/alert") { _ in
                .alert(title: "Sample error", message: "The sample error state.") {
                    Button("Try Again") {}
                    Button("Cancel", role: .cancel) {}
                }
            }
        }
    }

    #if os(iOS) && targetEnvironment(simulator)
    struct SampleMaskEditor: View {
        @State private var field = "{{c1::image-occlusion:rect:left=.18:top=.4:width=.24:height=.2:oi=1}}"

        var body: some View {
            // Match the note editor: $field alone does not reproduce the
            // iOS 27.2 binding invalidation loop with focus and sheet modifiers.
            MaskEditorView(image: Image(systemName: "photo"), imageSize: CGSize(width: 1200, height: 800),
                           occlusions: Binding(get: { field }, set: { field = $0 }), isEditing: true)
        }
    }
    #endif

    /// Deliberate defects that `hierarchy-check` must find (U8, R1964,
    /// R1965): a button without an identifier and two overlapping labels. A
    /// spinner over a label is transient and must not be reported.
    struct SampleDefects: View {
        var body: some View {
            VStack(alignment: .leading, spacing: Spacing.xLarge) {
                Button("Unidentified action") {}
                ZStack(alignment: .topLeading) {
                    Text("Overlapping first")
                        .accessibilityIdentifier("sample.defects.first")
                    Text("Overlapping second")
                        .padding(.leading, Spacing.xLarge)
                        .padding(.top, Spacing.xSmall)
                        .accessibilityIdentifier("sample.defects.second")
                }
                ZStack {
                    Text("Behind the spinner")
                        .accessibilityIdentifier("sample.defects.spinnerLabel")
                    ProgressView()
                        .accessibilityIdentifier("sample.defects.spinner")
                }
            }
            .padding()
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
    }

    struct SampleSheet: View {
        let configuration: LaunchConfiguration
        @Environment(\.appClock) private var clock
        @Environment(\.timeZone) private var timeZone
        @Environment(\.locale) private var locale
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
        @Environment(\.dismiss) private var dismiss
        @State private var coreFeatures = "loading"

        var body: some View {
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.xSmall) {
                    Text("Sample sheet")
                        .font(.headline)
                        .accessibilityIdentifier("sample.sheet.title")
                    row("Clock", "sample.sheet.clock", clock.now().formatted(Date.ISO8601FormatStyle(timeZoneSeparator: .colon, timeZone: timeZone)))
                    row("Date", "sample.sheet.date", clock.now().formatted(Date.FormatStyle(date: .complete, time: .omitted, locale: locale, timeZone: timeZone)))
                    row("Time zone", "sample.sheet.timeZone", timeZone.identifier)
                    row("Process time zone", "sample.sheet.processTimeZone", TimeZone.current.identifier)
                    row("Locale", "sample.sheet.locale", locale.identifier)
                    row("Fixture", "sample.sheet.fixture", Self.describe(configuration.collectionLocation))
                    row("Reduce Motion", "sample.sheet.reduceMotion", reduceMotion ? "on" : "off")
                    row("Reduce Transparency", "sample.sheet.reduceTransparency", reduceTransparency ? "on" : "off")
                    #if !os(macOS)
                    row("Animations", "sample.sheet.animations", UIView.areAnimationsEnabled ? "on" : "off")
                    #endif
                    row("Ports", "sample.sheet.ports", ports)
                    row("Core features", "sample.sheet.coreFeatures", coreFeatures)
                    Button("Done") { dismiss() }
                        .accessibilityIdentifier("sample.sheet.done")
                }
                .padding()
            }
            #if os(macOS)
            .frame(minWidth: 520, minHeight: 560)
            #endif
            .task {
                do {
                    coreFeatures = try await Core.buildInfo().features.joined(separator: ",")
                } catch {
                    coreFeatures = "error: \(error)"
                }
            }
        }

        private var ports: String {
            let ankiConnect = configuration.ankiConnectPort.map(String.init) ?? "default"
            let migaku = configuration.migakuPort.map(String.init) ?? "default"
            return "ankiconnect \(ankiConnect), migaku \(migaku)"
        }

        private func row(_ title: String, _ identifier: String, _ value: String) -> some View {
            HStack(alignment: .firstTextBaseline) {
                Text(title)
                Spacer()
                Text(value)
                    .accessibilityIdentifier(identifier)
            }
        }

        /// Each file in the collection directory: relative path, size and the
        /// first 12 hex digits of its SHA-256, sorted; `none` when empty.
        static func describe(_ collection: AppModel.CollectionLocation) -> String {
            let root = collection.directory.standardizedFileURL
            guard let enumerator = FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isRegularFileKey]) else {
                return "none"
            }
            var entries: [String] = []
            for case let url as URL in enumerator {
                guard (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true,
                      let data = try? Data(contentsOf: url)
                else { continue }
                let relative = url.standardizedFileURL.pathComponents.dropFirst(root.pathComponents.count).joined(separator: "/")
                let digest = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined().prefix(12)
                entries.append("\(relative) \(data.count) \(digest)")
            }
            return entries.isEmpty ? "none" : entries.sorted().joined(separator: "; ")
        }
    }
}
#endif
