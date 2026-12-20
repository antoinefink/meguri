#if os(iOS)
@testable import CardRendering
import Foundation
import SafariServices
import SwiftUI
import Testing
import UIKit
import WebKit

extension WebKitSuites {
    @Suite(.timeLimit(.minutes(2))) struct CardSafariLifecycleTests {
        @Test func fullScreenSafariSurvivesActualDetachAndSwiftUIDisappearanceUntilDismissed() async throws {
            let fixture = try await CardBehaviorFixture(platform: .iPhone)
            defer { fixture.close() }
            try await fixture.present(.init(cardID: 1, question: "review card", answer: "answer"))
            let pair = fixture.pair, page = pair.current
            let update = page.update
            let window = try #require(pair.container.window, "Run in the hosted iOS simulator suite")
            let originalRoot = window.rootViewController
            let lifecycle = SafariReviewLifecycle(pair: pair)
            let host = FullScreenSafariHost(rootView: SafariReviewContent(lifecycle: lifecycle))
            window.rootViewController = host
            defer {
                pair.close()
                host.dismiss(animated: false)
                window.rootViewController = originalRoot
            }
            try await CardBehaviorFixture.until("SwiftUI card did not attach") {
                page.webView.window != nil && lifecycle.appearances == 1
            }
            let native = NativeCardBehaviorPresenter(host: host)
            pair.behaviorPresenter = native
            #expect(native.isAvailable)
            var requests: [CardOpenRequest] = []
            pair.onOpenRequest = { requests.append($0) }
            // Loopback only: the assertion depends on native presentation, not a loaded website.
            page.behavior.route(try #require(URL(string: "http://127.0.0.1:1/card")))
            let safari = try #require(host.presentedViewController as? SFSafariViewController)
            try await CardBehaviorFixture.until("Safari did not cover and suspend the SwiftUI review") {
                lifecycle.suspended && safari.viewIfLoaded?.window != nil && !safari.isBeingPresented
            }
            #expect(lifecycle.disappearances == 1)
            #expect(page.webView.window == nil)
            #expect(safari.presentingViewController != nil && !safari.isBeingDismissed)
            #expect(!native.isAvailable && requests.map(\.browser) == [.safari])
            #expect(page.update == update && pair.current === page)
            pair.behaviorPresenter = native
            #expect(safari.presentingViewController != nil && !safari.isBeingDismissed)

            // Exercise a real UIKit dismissal, retaining safari to ensure
            // presenter availability follows its presentation, not deallocation.
            let presenting = try #require(safari.presentingViewController)
            try #require(presenting.presentedViewController === safari && !safari.isBeingDismissed)
            presenting.dismiss(animated: false)
            try await CardBehaviorFixture.until("Safari dismissal did not return to the same review") {
                safari.presentingViewController == nil && lifecycle.appearances == 2 && page.webView.window != nil
            }
            await pair.resume()
            withExtendedLifetime(safari) {
                #expect(native.isAvailable && page.update == update && pair.current === page)
            }
            #expect(try await page.string("return document.getElementById('qa').textContent;") == "review card")

            // Cancelling the retained token after Safari is gone must not
            // dismiss another controller now presented by the same host.
            let unrelated = UIViewController()
            host.present(unrelated, animated: false)
            try await CardBehaviorFixture.until("unrelated modal did not present") {
                unrelated.presentingViewController != nil && !unrelated.isBeingPresented
            }
            try #require(host.presentedViewController === unrelated)
            withExtendedLifetime(safari) { page.behavior.cancel() }
            #expect(host.presentedViewController === unrelated && !unrelated.isBeingDismissed)
            let unrelatedPresenter = try #require(unrelated.presentingViewController)
            unrelatedPresenter.dismiss(animated: false)
            try await CardBehaviorFixture.until("unrelated modal did not dismiss") {
                unrelated.presentingViewController == nil && host.presentedViewController == nil
            }

            var externalAttempts = 0
            native.externalURLs = CardIOSURLOpener(performOpen: { _, completion in
                externalAttempts += 1
                completion(true)
            })
            page.behavior.preferExternalBrowser = true
            page.behavior.route(try #require(URL(string: "https://127.0.0.1:1/external")))
            page.behavior.route(try #require(URL(string: "file:///blocked")))
            #expect(externalAttempts == 1 && host.presentedViewController == nil)
            #expect(requests.map(\.browser) == [.safari, .external])

            lifecycle.suspended = false
            page.behavior.preferExternalBrowser = false
            page.behavior.route(try #require(URL(string: "https://127.0.0.1:1/again")))
            let second = try #require(host.presentedViewController as? SFSafariViewController)
            try await CardBehaviorFixture.until("second Safari did not finish covering review") {
                lifecycle.suspended && second.viewIfLoaded?.window != nil && !second.isBeingPresented
            }
            let child = UIViewController()
            second.present(child, animated: false)
            try await CardBehaviorFixture.until("Safari child modal did not present") {
                child.presentingViewController === second && !child.isBeingPresented
            }
            try #require(second.presentingViewController != nil && second.presentedViewController === child)
            // Close uses the production cancellation token and really dismisses Safari.
            pair.close()
            try await CardBehaviorFixture.until("explicit close did not dismiss Safari") {
                second.presentingViewController == nil && host.presentedViewController == nil
                    && child.presentingViewController == nil
            }
        }
    }
}

private final class SafariReviewLifecycle {
    let pair: CardPagePair
    var appearances = 0
    var disappearances = 0
    var suspended = false
    init(pair: CardPagePair) { self.pair = pair }
    func disappear() {
        disappearances += 1
        // The production Review.onDisappear reports visibility loss; the
        // collection then pauses its coordinator and suspends this same pair.
        Task {
            await pair.suspend()
            suspended = true
        }
    }
}

private struct SafariReviewContent: View {
    let lifecycle: SafariReviewLifecycle
    var body: some View {
        SafariCardContainer(container: lifecycle.pair.container)
            .onAppear { lifecycle.appearances += 1 }
            .onDisappear { lifecycle.disappear() }
    }
}

private struct SafariCardContainer: UIViewRepresentable {
    let container: UIView
    func makeUIView(context: Context) -> UIView {
        container.removeFromSuperview()
        return container
    }
    func updateUIView(_ uiView: UIView, context: Context) {}
}

private final class FullScreenSafariHost: UIHostingController<SafariReviewContent> {
    override func present(_ controller: UIViewController, animated: Bool, completion: (() -> Void)? = nil) {
        // Force UIKit's covering lifecycle on both iPhone and iPad without
        // altering Safari's presentation defaults in production.
        if controller is SFSafariViewController { controller.modalPresentationStyle = .fullScreen }
        super.present(controller, animated: animated, completion: completion)
    }
}
#endif
