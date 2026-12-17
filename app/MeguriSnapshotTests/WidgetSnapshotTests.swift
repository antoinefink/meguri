#if MEGURI_TEST_HOOKS
import ActivityWidget
import DesignSystem
import SwiftUI
import Testing

/// The medium Home Screen widget's states (`stats/widget-families` F0, F6) for the snapshot
/// matrix: the inventory's `typical`, `empty` and `error`.
enum ActivityWidgetPreview: PreviewStates {
    static let previewID = "widget.heatmap"
    static var previewFixtures: [PreviewFixture] {
        [
            PreviewFixture(.typical) { MediumWidgetFrame { ActivityWidgetView(content: .activity(ActivityWidgetSamples.typical), monochrome: false) } },
            PreviewFixture(.empty) { MediumWidgetFrame { ActivityWidgetView(content: .noHistory, monochrome: false) } },
            PreviewFixture(.error) { MediumWidgetFrame { ActivityWidgetView(content: .missing, monochrome: false) } },
        ]
    }
}

/// A medium widget fixture: 360 × 170 pt on Mac, the existing 338 × 158 pt on iOS,
/// with 16 pt content margins, the system background and the widget's rounded corners.
struct MediumWidgetFrame<Content: View>: View {
    @ViewBuilder let content: Content

    private var size: CGSize {
        #if os(macOS)
        CGSize(width: 360, height: 170)
        #else
        CGSize(width: 338, height: 158)
        #endif
    }

    var body: some View {
        content
            .padding(16)
            .frame(width: size.width, height: size.height)
            .background(.background, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
    }
}

/// The states outside the matrix's five: a broken streak, and the monochrome look of the
/// accented and vibrant rendering modes, in light and dark.
@MainActor
@Suite(.serialized) struct WidgetSnapshotTests {
    nonisolated static var cells: [MatrixCell] {
        SnapshotPlatform.allCases.flatMap { platform in
            Appearance.allCases.map { MatrixCell(appearance: $0, device: SnapshotMatrix.referenceDevice(platform)) }
        }
    }

    @Test(arguments: cells)
    func brokenStreak(_ cell: MatrixCell) async {
        await assertSnapshot(subject: ActivityWidgetPreview.previewID, state: "streakBroken", cell: cell, layout: .component) {
            MediumWidgetFrame { ActivityWidgetView(content: .activity(ActivityWidgetSamples.broken), monochrome: false) }
        }
    }

    @Test(arguments: cells)
    func monochrome(_ cell: MatrixCell) async {
        await assertSnapshot(subject: ActivityWidgetPreview.previewID, state: "monochrome", cell: cell, layout: .component) {
            MediumWidgetFrame { ActivityWidgetView(content: .activity(ActivityWidgetSamples.typical), monochrome: true) }
        }
    }
}
#endif
