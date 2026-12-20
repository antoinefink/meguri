@testable import CardRendering
import Foundation
import Testing
import WebKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

extension WebKitSuites {
    @Suite(.timeLimit(.minutes(2))) struct CardBrowserLifetimeTests {
        @Test(arguments: ["suspended", "detached", "active"])
        func processTerminationPreservesBrowserOnlyAfterHostLoss(_ state: String) async throws {
            let fixture = try await CardBehaviorFixture(platform: .iPhone)
            defer { fixture.close() }
            try await fixture.present(.init(cardID: 1, question: "q", answer: "a"))
            let pair = fixture.pair, page = pair.current
            try #require(page.webView.window != nil && page.behaviorAvailable)
            var ordinaryDismissals = 0, browserDismissals = 0
            fixture.presenter.makeOpenPresentation = {
                CardBehaviorPresentation { ordinaryDismissals += 1 }
            }
            page.behavior.route(try #require(URL(string: "https://example.invalid/ordinary")))
            fixture.presenter.makeOpenPresentation = {
                CardBehaviorPresentation(survivesHostLoss: true) { browserDismissals += 1 }
            }
            page.behavior.route(try #require(URL(string: "https://example.invalid/browser")))
            try #require(fixture.presenter.opens.count == 2)
            var results: [CardDialogResult?] = []
            page.behavior.dialog(.prompt("pending", defaultText: nil)) { results.append($0) }
            try #require(fixture.presenter.replies.count == 1)

            switch state {
            case "suspended":
                await pair.suspend()
                try #require(page.webView.window != nil)
            case "detached":
                pair.container.removeFromSuperview()
                try #require(page.webView.window == nil)
            default: break
            }
            #expect(browserDismissals == 0)
            #expect(ordinaryDismissals == (state == "active" ? 0 : 1))
            page.webViewWebContentProcessDidTerminate(page.webView)
            #expect(page.contentProcessTerminated && page.needsReconstruction)
            #expect(browserDismissals == (state == "active" ? 1 : 0))
            #expect(ordinaryDismissals == 1 && fixture.presenter.dismissals == 1)
            #expect(results.count == 1 && results[0] == nil)
            fixture.presenter.replies[0](.prompt("late"))
            #expect(results.count == 1)

            page.invalidate()
            #expect(browserDismissals == 1 && ordinaryDismissals == 1)
            pair.close()
            #expect(browserDismissals == 1 && fixture.presenter.dismissals == 1)
        }

        @Test func explicitNilPresenterCancelsBrowserAfterWeakPresenterReleased() async throws {
            let fixture = try await CardBehaviorFixture(platform: .iPhone)
            defer { fixture.close() }
            try await fixture.present(.init(cardID: 1, question: "q", answer: "a"))
            var presenter: BehaviorPresenter? = BehaviorPresenter()
            weak let releasedPresenter = presenter
            var browserDismissals = 0
            presenter?.makeOpenPresentation = {
                CardBehaviorPresentation(survivesHostLoss: true) { browserDismissals += 1 }
            }
            fixture.pair.behaviorPresenter = presenter
            fixture.pair.current.behavior.route(try #require(URL(string: "https://example.invalid/")))
            try #require(presenter?.opens.count == 1)
            presenter = nil
            try #require(releasedPresenter == nil)
            #expect(fixture.pair.behaviorPresenter == nil && browserDismissals == 0)
            fixture.pair.behaviorPresenter = nil
            #expect(browserDismissals == 1)
            fixture.pair.close()
            #expect(browserDismissals == 1)
        }

        @Test(arguments: ["cancel", "unpresent", "replacePresenter", "replaceCard", "close"])
        func hostLossKeepsBrowserButDrainsDialogsUntilExplicitInvalidation(_ teardown: String) async throws {
            let fixture = try await CardBehaviorFixture(platform: .iPhone)
            defer { fixture.close() }
            try await fixture.present(.init(cardID: 1, question: "q", answer: "a"))
            let pair = fixture.pair, page = pair.current
            let update = page.update
            var browserDismissals = 0
            fixture.presenter.makeOpenPresentation = {
                CardBehaviorPresentation(survivesHostLoss: true) { browserDismissals += 1 }
            }
            page.behavior.route(try #require(URL(string: "https://example.invalid/")))
            var results: [CardDialogResult?] = []
            page.behavior.dialog(.prompt("pending", defaultText: nil)) { results.append($0) }
            // Rebinding the same session presenter must not cancel its UI.
            pair.behaviorPresenter = fixture.presenter
            #expect(browserDismissals == 0 && results.isEmpty)

            let parent = try #require(pair.container.superview)
            pair.container.removeFromSuperview()
            #expect(page.webView.window == nil)
            #expect(browserDismissals == 0)
            #expect(results.count == 1 && results[0] == nil)
            fixture.presenter.replies[0](.prompt("late"))
            #expect(results.count == 1 && fixture.presenter.dismissals == 1)
            parent.addSubview(pair.container)

            // Review.onDisappear reaches the pair through review.pause().
            await pair.suspend()
            #expect(browserDismissals == 0 && page.update == update)
            // A second stop must preserve the browser through physical cleanup too.
            await pair.suspend()
            #expect(browserDismissals == 0 && page.update == update)
            page.behavior.route(try #require(URL(string: "https://example.invalid/blocked")))
            #expect(fixture.presenter.opens.count == 1)
            switch teardown {
            case "cancel": page.behavior.cancel()
            case "unpresent": try await page.unpresent()
            case "replacePresenter": pair.behaviorPresenter = nil
            case "replaceCard":
                await pair.resume()
                try await fixture.present(.init(cardID: 2, question: "next", answer: "a"))
            default: pair.close()
            }
            #expect(browserDismissals == 1)
            pair.close()
            #expect(browserDismissals == 1)
        }
    }
}
