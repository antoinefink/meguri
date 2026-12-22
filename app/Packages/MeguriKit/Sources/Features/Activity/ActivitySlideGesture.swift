#if os(iOS)
import SwiftUI
import UIKit

/// A horizontal slide leaves the list's vertical pan and screen-edge navigation alone.
public struct ActivitySlideGesture: UIGestureRecognizerRepresentable {
    private let changed: (CGPoint) -> Void
    private let ended: (CGPoint) -> Void
    private let cancelled: () -> Void

    public init(changed: @escaping (CGPoint) -> Void, ended: @escaping (CGPoint) -> Void,
                cancelled: @escaping () -> Void) {
        self.changed = changed
        self.ended = ended
        self.cancelled = cancelled
    }

    public func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let recognizer = UIPanGestureRecognizer()
        recognizer.minimumNumberOfTouches = 1
        recognizer.maximumNumberOfTouches = 1
        recognizer.cancelsTouchesInView = false
        recognizer.delegate = context.coordinator
        return recognizer
    }

    public func handleUIGestureRecognizerAction(_ recognizer: UIPanGestureRecognizer, context: Context) {
        let point = context.converter.localLocation
        switch recognizer.state {
        case .began:
            // Recognition waits for horizontal movement; include the day where the finger landed.
            let translation = recognizer.translation(in: recognizer.view)
            changed(CGPoint(x: point.x - translation.x, y: point.y - translation.y))
            changed(point)
        case .changed: changed(point)
        case .ended: ended(point)
        case .cancelled, .failed: cancelled()
        default: break
        }
    }

    public func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    public final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        public func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
            guard let pan = gestureRecognizer as? UIPanGestureRecognizer else { return false }
            let velocity = pan.velocity(in: pan.view)
            return abs(velocity.x) > abs(velocity.y)
        }

        public func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                                      shouldRequireFailureOf other: UIGestureRecognizer) -> Bool {
            other is UIScreenEdgePanGestureRecognizer
        }

        public func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                                      shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            guard other is UIPanGestureRecognizer, !(other is UIScreenEdgePanGestureRecognizer) else { return false }
            if let scroll = other.view as? UIScrollView, other === scroll.panGestureRecognizer { return false }
            return true
        }

        public func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                                      shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            guard let scroll = other.view as? UIScrollView else { return false }
            return other === scroll.panGestureRecognizer
        }
    }
}
#endif
