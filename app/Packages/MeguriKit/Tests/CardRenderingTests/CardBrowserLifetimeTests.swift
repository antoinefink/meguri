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
