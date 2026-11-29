#if os(iOS)
import AppModel
import Instrumentation
import OSLog
import SwiftUI

/// Local context for correlating a system watchdog/hang report with UI transitions.
/// Keep this above the shell layout switch. Only closed enum values reach the log;
/// no collection data, geometry, identifiers or custom MetricKit payloads belong here.
struct IOSUITransitionDiagnostics: ViewModifier {
    let section: AppSection
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @State private var lastContext: Context?

    private static let logger = Logger(subsystem: IntervalNames.subsystem, category: "UITransitions")

    /// Observe the existing layout boolean, so continuous geometry updates do not repeat logs.
    static func compactRootOrientationChanged(from wasUpright: Bool, to isUpright: Bool) {
        let previous: Orientation = wasUpright ? .tall : .wide
        let current: Orientation = isUpright ? .tall : .wide
        logger.notice("compactRootOrientation changed old=\(previous.rawValue, privacy: .public) new=\(current.rawValue, privacy: .public)")
    }

    func body(content: Content) -> some View {
        let context = Context(phase: Phase(scenePhase), horizontal: SizeClass(horizontalSizeClass),
                              vertical: SizeClass(verticalSizeClass), section: section)
        content.onChange(of: context, initial: true) { _, current in
            // State survives reappearance and layout changes; neither repeats the initial event.
            guard current != lastContext else { return }
            defer { lastContext = current }
            if let previous = lastContext {
                Self.logger.notice("""
                    uiContext changed scenePhaseOld=\(previous.phase.rawValue, privacy: .public) scenePhaseNew=\(current.phase.rawValue, privacy: .public) \
                    horizontalSizeClassOld=\(previous.horizontal.rawValue, privacy: .public) horizontalSizeClassNew=\(current.horizontal.rawValue, privacy: .public) \
                    verticalSizeClassOld=\(previous.vertical.rawValue, privacy: .public) verticalSizeClassNew=\(current.vertical.rawValue, privacy: .public) \
                    rootSectionOld=\(previous.section.rawValue, privacy: .public) rootSectionNew=\(current.section.rawValue, privacy: .public)
                    """)
            } else {
                Self.logger.notice("""
                    uiContext initial scenePhase=\(current.phase.rawValue, privacy: .public) \
                    horizontalSizeClass=\(current.horizontal.rawValue, privacy: .public) verticalSizeClass=\(current.vertical.rawValue, privacy: .public) \
                    rootSection=\(current.section.rawValue, privacy: .public)
                    """)
            }
        }
    }

    private nonisolated enum Orientation: String, Sendable {
        case tall, wide
    }

    private nonisolated struct Context: Equatable, Sendable {
        let phase: Phase
        let horizontal: SizeClass
        let vertical: SizeClass
        // Root selection only, not the navigation path, sheet or review's associated data.
        let section: AppSection
    }

    private nonisolated enum Phase: String, Sendable {
        case active, inactive, background, unknown

        init(_ value: ScenePhase) {
            switch value {
            case .active: self = .active
            case .inactive: self = .inactive
            case .background: self = .background
            @unknown default: self = .unknown
            }
        }
    }

    private nonisolated enum SizeClass: String, Sendable {
        case compact, regular, unspecified, unknown

        init(_ value: UserInterfaceSizeClass?) {
            switch value {
            case .compact?: self = .compact
            case .regular?: self = .regular
            case nil: self = .unspecified
            @unknown default: self = .unknown
            }
        }
    }
}
#endif
