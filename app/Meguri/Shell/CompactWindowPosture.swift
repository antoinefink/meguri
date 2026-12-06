#if os(iOS)
import SwiftUI
import UIKit

/// Measures the owning window rather than keyboard-avoiding SwiftUI content. Rotation
/// and window resizing still change posture; showing a keyboard cannot swap the stacks.
struct CompactWindowPosture: UIViewRepresentable {
    let changed: (Bool) -> Void

    func makeUIView(context: Context) -> MeasurementView {
        let view = MeasurementView()
        view.isUserInteractionEnabled = false
        view.changed = changed
        return view
    }

    func updateUIView(_ view: MeasurementView, context: Context) {
        view.changed = changed
        view.measure()
    }

    final class MeasurementView: UIView {
        var changed: ((Bool) -> Void)?
        private var lastHeldTall: Bool?
        private var measurementPending = false

        override func didMoveToWindow() {
            super.didMoveToWindow()
            measure()
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            measure()
        }

        func measure() {
            guard !measurementPending else { return }
            measurementPending = true
            // Report after layout, outside a SwiftUI update. Read the current window
            // then so a pending measurement cannot publish a previous window's size.
            Task { @MainActor [weak self] in
                guard let self else { return }
                measurementPending = false
                guard let size = window?.bounds.size, size.width > 0, size.height > 0 else { return }
                let heldTall = size.height > size.width
                guard heldTall != lastHeldTall else { return }
                lastHeldTall = heldTall
                changed?(heldTall)
            }
        }
    }
}
#endif
