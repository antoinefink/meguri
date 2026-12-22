#if os(iOS)
import Testing
import UIKit
@testable import Activity

@MainActor @Suite struct ActivitySlideGestureTests {
    @Test func aSlideOwnsOtherPansAndWaitsOnlyForTheScreenEdge() {
        let coordinator = ActivitySlideGesture.Coordinator()
        let slide = UIPanGestureRecognizer()
        let scroll = UIScrollView()
        let contentPan = UIPanGestureRecognizer()
        let edge = UIScreenEdgePanGestureRecognizer()
        for other in [scroll.panGestureRecognizer, contentPan] {
            #expect(coordinator.gestureRecognizer(slide, shouldBeRequiredToFailBy: other))
            #expect(!coordinator.gestureRecognizer(slide, shouldRequireFailureOf: other))
            #expect(!coordinator.gestureRecognizer(slide, shouldRecognizeSimultaneouslyWith: other))
        }
        #expect(coordinator.gestureRecognizer(slide, shouldRequireFailureOf: edge))
        #expect(!coordinator.gestureRecognizer(slide, shouldBeRequiredToFailBy: edge))
        #expect(!coordinator.gestureRecognizer(slide, shouldRecognizeSimultaneouslyWith: edge))
    }

    @Test(arguments: [(100.0, 5.0, true), (-100.0, 5.0, true), (5.0, 100.0, false),
                      (5.0, -100.0, false), (100.0, 100.0, false), (0.0, 0.0, false)])
    func onlyMostlyHorizontalMotionBegins(x: Double, y: Double, expected: Bool) {
        let pan = VelocityPan()
        pan.movement = CGPoint(x: x, y: y)
        #expect(ActivitySlideGesture.Coordinator().gestureRecognizerShouldBegin(pan) == expected)
    }

    private final class VelocityPan: UIPanGestureRecognizer {
        var movement = CGPoint.zero

        override func velocity(in view: UIView?) -> CGPoint { movement }
    }
}
#endif
