#if os(iOS) && MEGURI_TEST_HOOKS
import SwiftUI
import Testing
import UIKit
@testable import Meguri

/// Synthetic host geometry isolates the nearly square opened/tall Duo case.
/// No window is displayed and no device orientation or host input is changed.
@MainActor @Suite struct CompactWindowPostureTests {
    @Test func keyboardReducedContentKeepsWindowPostureAndResizeStillChangesIt() async throws {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 700, height: 740)
        let measurement = CompactWindowPosture.MeasurementView()
        var changes: [Bool] = []
        measurement.changed = { changes.append($0) }
        window.addSubview(measurement)
        defer { measurement.removeFromSuperview() }
        measurement.frame = window.bounds
        measurement.layoutIfNeeded()
        // Measurements are delivered outside the layout/update transaction.
        try await Task.sleep(for: .milliseconds(20))
        #expect(changes == [true])

        // The keyboard takes enough height to reverse the content's aspect ratio.
        measurement.frame.size.height = 420
        measurement.setNeedsLayout()
        measurement.layoutIfNeeded()
        try await Task.sleep(for: .milliseconds(20))
        #expect(measurement.bounds.width > measurement.bounds.height)
        #expect(changes == [true], "Keyboard avoidance cannot turn the tall Decks stack into a split")

        window.frame.size = CGSize(width: 740, height: 700)
        measurement.frame = window.bounds
        measurement.setNeedsLayout()
        measurement.layoutIfNeeded()
        try await Task.sleep(for: .milliseconds(20))
        #expect(changes == [true, false], "A real window resize still changes posture")

        measurement.frame.size.height = 380
        measurement.setNeedsLayout()
        measurement.layoutIfNeeded()
        try await Task.sleep(for: .milliseconds(20))
        #expect(changes == [true, false], "The wide posture also survives keyboard avoidance")

        window.frame.size = CGSize(width: 700, height: 740)
        measurement.frame = window.bounds
        measurement.setNeedsLayout()
        measurement.layoutIfNeeded()
        try await Task.sleep(for: .milliseconds(20))
        #expect(changes == [true, false, true])
    }
}
#endif
