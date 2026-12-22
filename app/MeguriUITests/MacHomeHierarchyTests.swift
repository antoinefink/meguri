import Foundation
import XCTest
#if os(macOS)

/// Production Mac outlines over the public generated recipe, with no screen route.
@MainActor
final class MacHomeHierarchyTests: XCTestCase {
    @MainActor
    private final class JourneyCleanupState {
        var pending = false
    }

    func testNormalMeguriSetupControlsAndCancelledServiceSwitch() throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let journey: OwnedProviderJourneyInput?
        do { journey = try OwnedProviderJourneyInput.admit(repositoryRoot: build.repositoryRoot) }
        catch {
            XCTFail("Owned provider journey input refused")
            return
        }
        let bundle = try build.bundleIdentifier
        XCTAssertTrue(build.hasHooks && bundle.hasSuffix(".dev"), "This case requires the actual hook-enabled .dev app")
        guard build.hasHooks, bundle.hasSuffix(".dev") else { return }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(
            fixture: build.repositoryRoot.appending(path: journey == nil
                ? "build/fixtures/recipes/local-review-1" : "build/fixtures/recipes/owned-sync-review-1", directoryHint: .isDirectory),
            ownedProviderFixture: true, now: journey == nil ? "2030-01-15T10:00:00+01:00" : nil, timeZone: "Europe/Paris",
            locale: "en_US", animations: false).arguments
        if let journey {
            app.launchEnvironment["MEGURI_OWNED_PROVIDER_TRANSPORT_RUN_ID"] = journey.runID
            app.launchEnvironment["MEGURI_OWNED_PROVIDER_TRANSPORT_MANIFEST_SHA256"] = journey.transportManifestSHA256
        }
        app.launch()
        // Forced termination is failure cleanup only; success requires native Quit below.
        addTeardownBlock { @MainActor in if app.state != .notRunning { app.terminate() } }
        let journeyCleanup = JourneyCleanupState()
        if journey != nil {
            addTeardownBlock { @MainActor in
                if journeyCleanup.pending { XCTFail("Owned provider journey cleanup-pending") }
            }
            let ready = app.descendants(matching: .any).matching(identifier: "testhooks.ownedProvider.transport.ready")
            guard ready.element(boundBy: 0).waitForExistence(timeout: 30) else {
                XCTFail("Owned provider transport prerequisite failed")
                return
            }
            XCTAssertEqual(ready.count, 1, "Require actual transport installation before service actions")
        }
        let homeMatches = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@", "shell.root.sidebar.home"))
        let home = homeMatches.element(boundBy: 0)
        XCTAssertTrue(home.waitForExistence(timeout: 20))
        XCTAssertEqual(homeMatches.count, 1)
        try click(home, app: app, bundle: bundle)
        let homeScreens = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@", "home.collection.screen"))
        XCTAssertTrue(homeScreens.element(boundBy: 0).waitForExistence(timeout: 20),
            journey == nil ? "Stage the generated local-review-1 fixture through tools/mg"
                : "Stage the generated owned-sync-review-1 fixture through tools/mg")
        XCTAssertEqual(homeScreens.count, 1)
        // N14.1: the sidebar is the Mac's only deck outline.
        _ = namedRow(app, prefix: "home.sidebar.deck.", path: "Local Review › Cards")
        XCTAssertEqual(app.sheets.count, 0, "Nothing asks before Home (N18.1)")

        func waitFor(_ predicate: @escaping () -> Bool, _ message: String) {
            let expectation = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in predicate() }, object: nil)
            XCTAssertEqual(XCTWaiter.wait(for: [expectation], timeout: 10), .completed, message)
        }
        func unique(_ scope: XCUIElement, _ id: String) -> XCUIElement {
            let matches = scope.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@", id))
            let target = matches.element(boundBy: 0)
            XCTAssertTrue(target.waitForExistence(timeout: 10), id)
            XCTAssertEqual(matches.count, 1, id)
            return target
        }
        func actionable(_ target: XCUIElement) {
            waitFor({ target.exists && target.isEnabled && target.isHittable }, "Native action must be enabled and hittable: \(target.identifier)")
        }
        func finiteWindow(_ window: XCUIElement) {
            let frame = window.frame
            XCTAssertTrue(!frame.isEmpty && [frame.minX, frame.minY, frame.width, frame.height].allSatisfy(\.isFinite))
        }
        let mainWindows = app.windows.containing(NSPredicate(format: "identifier == %@", "home.collection.screen"))
        XCTAssertEqual(mainWindows.count, 1)
        let main = mainWindows.element(boundBy: 0)
        finiteWindow(main)
        try app.bringToFront(bundleIdentifier: bundle)
        main.typeKey(",", modifierFlags: .command)

        let settingsWindows = app.windows.containing(NSPredicate(format: "identifier == %@", "settings.root.content"))
        let settings = settingsWindows.element(boundBy: 0)
        XCTAssertTrue(settings.waitForExistence(timeout: 10))
        XCTAssertEqual(settingsWindows.count, 1)
        finiteWindow(settings)
        // N15.1: the list has Sync and Collection; the Sync pane holds the Service control.
        _ = unique(settings, "settings.root.sync")
        _ = unique(settings, "settings.root.collection")
        let picker = unique(settings, "settings.sync.service")
        XCTAssertEqual(picker.elementType, .popUpButton)
        actionable(picker)
        // N15.2 / T19.2: native menu titles expose accessibility names;
        // iCloud's accessibility label is "iCloud, Beta", including its Beta label.
        let accessibilityNames = ["Off", "Meguri Sync"]

        func choose(_ accessibilityName: String) throws {
            actionable(picker)
            try click(picker, app: app, bundle: bundle)
            let items = picker.menuItems
            XCTAssertTrue(items.matching(NSPredicate(format: "title == %@", "Meguri Sync"))
                .element(boundBy: 0).waitForExistence(timeout: 10))
            XCTAssertEqual(items.count, 2, "Off is the first value of the one Service control")
            XCTAssertEqual(items.allElementsBoundByIndex.map(\.title), accessibilityNames,
                "Require the full native menu's exact accessibility names, in order")
            for title in accessibilityNames {
                let options = items.matching(NSPredicate(format: "title == %@", title))
                XCTAssertEqual(options.count, 1, "Require the exact native service accessibility name: \(title)")
                XCTAssertEqual(options.element(boundBy: 0).elementType, .menuItem)
                actionable(options.element(boundBy: 0))
            }
            let intended = items.matching(NSPredicate(format: "title == %@", accessibilityName))
            XCTAssertEqual(intended.count, 1)
            let option = intended.element(boundBy: 0)
            XCTAssertEqual(option.title, accessibilityName)
            XCTAssertEqual(option.elementType, .menuItem)
            actionable(option)
            try click(option, app: app, bundle: bundle)
        }
        func count(_ id: String) -> Int {
            settings.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@", id)).count
        }
        func meguriForm() {
            waitFor({ picker.value as? String == "Meguri Sync" }, "The real Picker must retain Meguri selection")
            actionable(picker)
            for name in ["address", "username", "password"] {
                let field = unique(settings, "settings.sync.meguri.\(name)")
                XCTAssertEqual(field.elementType, name == "password" ? .secureTextField : .textField)
                actionable(field)
            }
            let secure = settings.secureTextFields.matching(NSPredicate(format: "identifier == %@", "settings.sync.meguri.password"))
            XCTAssertEqual(secure.count, 1, "Password must be an actual native secure field")
            let signIn = unique(settings, "settings.sync.meguri.signIn")
            XCTAssertEqual(signIn.elementType, .button)
            XCTAssertFalse(signIn.isEnabled, "The empty setup form cannot sign in")
            // T21.2: before the first sign-in the section is the form alone: no status,
            // Sync Automatically or Sync Now. T19.6: no media toggle, Pause, Sign Out, Stop Using or Connect.
            for id in ["settings.sync.status", "settings.sync.automatic", "settings.sync.syncNow",
                       "settings.sync.media", "settings.sync.pause", "settings.sync.stop", "settings.sync.connect",
                       "settings.sync.meguri.signOut", "settings.sync.privacyFooter"] {
                XCTAssertEqual(count(id), 0, id)
            }
        }
        // A choice made while the value is Off opens no confirmation (T19.2).
        try choose("Meguri Sync")
        XCTAssertEqual(settings.sheets.count, 0)
        meguriForm()
        // T21.2: before its first sign-in Meguri Sync holds nothing to lose, so leaving
        // it asks nothing. The question (T21.1) and Return's refusal are checked once
        // signed in, when the journey turns sync off.
        try choose("Off")
        waitFor({ picker.value as? String == "Off" }, "Leaving an unfinished setup changes the service at once")
        XCTAssertEqual(settings.sheets.count, 0)
        try choose("Meguri Sync")
        XCTAssertEqual(settings.sheets.count, 0)
        meguriForm()
        if let journey {
            // Input actions may be recorded by XCTest; MG retains this mode's
            // entire raw result privately. SecureField is not a redaction claim.
            func enter(_ text: String, id: String) throws {
                let field = unique(settings, id)
                actionable(field)
                try click(field, app: app, bundle: bundle)
                try app.bringToFront(bundleIdentifier: bundle)
                field.typeKey("a", modifierFlags: .command)
                try app.bringToFront(bundleIdentifier: bundle)
                field.typeText(text)
            }
            func waitForJourney(_ predicate: @escaping () -> Bool, _ message: String) {
                let expectation = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in predicate() }, object: nil)
                XCTAssertEqual(XCTWaiter.wait(for: [expectation], timeout: 60), .completed, message)
            }
            // Connected and settled: Sync Now can run, no status action waits on the person.
            func availableSync() -> Bool {
                let button = settings.buttons.matching(identifier: "settings.sync.syncNow").element(boundBy: 0)
                return button.exists && button.isEnabled && button.isHittable && settings.sheets.count == 0
                    && ["settings.sync.statusAction", "settings.sync.issues", "settings.sync.meguri.signIn"].allSatisfy {
                        settings.descendants(matching: .any).matching(identifier: $0).count == 0
                    }
            }
            try enter(journey.address, id: "settings.sync.meguri.address")
            try enter(journey.username, id: "settings.sync.meguri.username")
            try enter(journey.password, id: "settings.sync.meguri.password")
            let signIn = unique(settings, "settings.sync.meguri.signIn")
            actionable(signIn)
            journeyCleanup.pending = true
            try click(signIn, app: app, bundle: bundle)
            // MP6.3: signing in is the consent to set the service up. Both sides hold a
            // collection, so Meguri asks which one to keep (N15.3).
            let keeps = settings.sheets.containing(NSPredicate(format: "identifier == %@", "sync.keepCollection.keepDevice"))
            let keep = keeps.element(boundBy: 0)
            XCTAssertTrue(keep.waitForExistence(timeout: 60), "Require the keep-collection sheet after sign-in")
            XCTAssertEqual(keeps.count, 1)
            XCTAssertEqual(settings.sheets.count, 1)
            XCTAssertEqual(count("settings.sync.meguri.signIn"), 0, "The sign-in fields give way to the Account row")
            // Both choices wait for the comparison.
            waitForJourney({ unique(keep, "sync.keepCollection.keepDevice").isEnabled }, "The comparison must end")
            for id in ["keepDevice", "keepService", "cancel"] {
                let control = unique(keep, "sync.keepCollection.\(id)")
                XCTAssertEqual(control.elementType, .button)
                actionable(control)
            }
            try app.bringToFront(bundleIdentifier: bundle)
            keep.typeKey(XCUIKeyboardKey.return.rawValue, modifierFlags: [])
            XCTAssertTrue(keep.exists, "Return must confirm neither destructive choice")
            // N15.3: a button of the sheet is the confirmation, bound by the core to the
            // facts shown; no preview sheet and no alert follow it.
            for caption in [
                "Only on this Mac", "Only on the server",
                "Meguri first saves the collection you don’t keep in Backups, without its media files. Media then syncs both ways. On either side, files can be added, replaced or deleted."
            ] {
                let content = keep.staticTexts.matching(NSPredicate(format: "label == %@ OR value == %@", caption, caption))
                XCTAssertTrue(content.element(boundBy: 0).waitForExistence(timeout: 10), "Require the choice's consequence in the sheet")
                XCTAssertEqual(content.count, 1)
            }
            let keepDevice = unique(keep, "sync.keepCollection.keepDevice")
            try click(keepDevice, app: app, bundle: bundle)
            XCTAssertEqual(settings.descendants(matching: .any).matching(identifier: "sync.meguriSetup.confirm").count, 0,
                "No second confirmation follows the sheet's button")
            // The sheet stays through the transfer and says where each copy is.
            let done = settings.buttons.matching(identifier: "sync.keepCollection.done").element(boundBy: 0)
            XCTAssertTrue(done.waitForExistence(timeout: 120), "The sheet must show the end of the replacement")
            try click(done, app: app, bundle: bundle)
            waitForJourney({ availableSync() }, "Setup must finish with available native Sync Now and no unresolved setup sheet")
            XCTAssertEqual(unique(settings, "settings.sync.syncNow").elementType, .button)
            // N15.2 row 2: once signed in, one Account row takes the fields' place.
            _ = unique(settings, "settings.sync.meguri.account")
            _ = unique(settings, "settings.sync.troubleshooting")

            waitForJourney({ availableSync() }, "Native Sync Now must be available before the daily action")
            let syncNow = unique(settings, "settings.sync.syncNow")
            actionable(syncNow)
            func successSequence() -> UInt64? {
                let prefix = "meguri-round-success-sequence:"
                guard let value = syncNow.value as? String, value.hasPrefix(prefix) else { return nil }
                let digits = value.dropFirst(prefix.count)
                guard !digits.isEmpty, digits.utf8.allSatisfy({ (48...57).contains($0) }),
                      let sequence = UInt64(digits), String(sequence) == String(digits) else { return nil }
                return sequence
            }
            try app.bringToFront(bundleIdentifier: bundle)
            let baseline = try XCTUnwrap(successSequence(), "Require the exact numeric Meguri round success observation")
            syncNow.clickOrTap()
            waitForJourney({
                guard let sequence = successSequence(), sequence > baseline else { return false }
                return availableSync()
            }, "Require a fresh successful collection/media round and available controls before review")
            let automatic = unique(settings, "settings.sync.automatic")
            XCTAssertTrue(automatic.isEnabled, "Require the ready binding's native Sync Automatically control")
            // P25.3: with no stored value Sync Automatically reads on from the first completed setup.
            XCTAssertTrue(automatic.value as? String == "1" || automatic.value as? NSNumber == NSNumber(value: 1),
                "Sync Automatically must report the exact native ON value after bootstrap")

            actionable(automatic)
            try click(automatic, app: app, bundle: bundle)
            try app.bringToFront(bundleIdentifier: bundle)
            waitForJourney({
                availableSync() && automatic.exists && automatic.isEnabled && automatic.isHittable
                    && (automatic.value as? String == "0" || automatic.value as? NSNumber == NSNumber(value: 0))
            }, "Require settled native OFF and available controls before closing Settings")
            XCTAssertEqual(picker.value as? String, "Meguri Sync")
            let offSequence = try XCTUnwrap(successSequence(), "Require the exact settled OFF success sequence before review")
            settings.typeKey("w", modifierFlags: .command)
            XCTAssertTrue(settings.waitForNonExistence(timeout: 10), "Close the actual Settings window")
            let deck = namedRow(app, prefix: "home.sidebar.deck.", path: "Local Review › Cards")
            actionable(deck)
            try click(deck, app: app, bundle: bundle)
            let study = unique(main, "home.deck.study")
            actionable(study)
            try click(study, app: app, bundle: bundle)
            // The native Mac workspace replaces Home during a review; its
            // window must be scoped by the real review subtree at this phase.
            let reviewWindows = app.windows.containing(NSPredicate(format: "identifier == %@", "review.session.screen"))
            let review = reviewWindows.element(boundBy: 0)
            XCTAssertTrue(review.waitForExistence(timeout: 10))
            XCTAssertEqual(reviewWindows.count, 1)
            _ = unique(review, "review.session.screen")
            let reveal = unique(review, "review.session.reveal")
            actionable(reveal)
            try click(reveal, app: app, bundle: bundle)
            let good = unique(review, "review.session.rate.good")
            actionable(good)
            try click(good, app: app, bundle: bundle) // Exactly one native answer.
            let close = unique(review, "review.session.close")
            actionable(close)
            try click(close, app: app, bundle: bundle)
            XCTAssertTrue(review.waitForNonExistence(timeout: 10))
            XCTAssertTrue(homeScreens.element(boundBy: 0).waitForExistence(timeout: 10))
            XCTAssertEqual(homeScreens.count, 1)
            let recorded = unique(main, "home.session.recorded")
            let expected = "1 answer recorded"
            waitFor({ recorded.label == expected || recorded.value as? String == expected }, "Require exactly the existing one-answer presentation")

            try app.bringToFront(bundleIdentifier: bundle)
            main.typeKey(",", modifierFlags: .command)
            XCTAssertTrue(settings.waitForExistence(timeout: 10))
            XCTAssertEqual(settingsWindows.count, 1)
            waitForJourney({
                availableSync() && automatic.exists && automatic.isEnabled && automatic.isHittable
                    && (automatic.value as? String == "0" || automatic.value as? NSNumber == NSNumber(value: 0))
            }, "Require native OFF retained with available controls after review")
            XCTAssertEqual(picker.value as? String, "Meguri Sync")
            // This observes no completed round before re-enabling, not zero HTTP requests.
            XCTAssertEqual(try XCTUnwrap(successSequence()), offSequence,
                "The successful-round sequence must remain at the settled OFF value")
            actionable(automatic)
            try click(automatic, app: app, bundle: bundle)
            // A higher sequence attributes neither a trigger nor a request count;
            // MG separately checks the exact persisted Good without a manual sync.
            waitForJourney({
                guard let sequence = successSequence(), sequence > offSequence else { return false }
                return availableSync() && automatic.exists && automatic.isEnabled && automatic.isHittable
                    && (automatic.value as? String == "1" || automatic.value as? NSNumber == NSNumber(value: 1))
            }, "Require a fresh successful collection/media round and available controls before turning sync off")
            // V27.5, T19.2: the Off picker asks once and its destructive button
            // is not the default. Cancel keeps the connected Sync pane usable.
            try choose("Off")
            // T21.1: a system alert; its buttons are found by label.
            let offSheets = settings.sheets
            let offSheet = offSheets.element(boundBy: 0)
            XCTAssertTrue(offSheet.waitForExistence(timeout: 10))
            XCTAssertEqual(offSheets.count, 1)
            let offConfirm = offSheet.buttons["Turn Off Sync"]
            XCTAssertTrue(offConfirm.waitForExistence(timeout: 10))
            XCTAssertEqual(offConfirm.elementType, .button)
            try app.bringToFront(bundleIdentifier: bundle)
            offSheet.typeKey(XCUIKeyboardKey.return.rawValue, modifierFlags: [])
            XCTAssertTrue(offSheet.exists, "Return must not turn sync off")
            XCTAssertEqual(picker.value as? String, "Meguri Sync")
            try click(offSheet.buttons["Cancel"], app: app, bundle: bundle)
            XCTAssertTrue(offSheet.waitForNonExistence(timeout: 10))
            waitForJourney({ availableSync() }, "Cancelling Off must preserve the usable connected Sync pane")
            XCTAssertEqual(picker.value as? String, "Meguri Sync")

            // N15.2: Account's Sign Out commits the actual owned handoff. While
            // Account is pushed, query its controls rather than the parent picker.
            let account = unique(settings, "settings.sync.meguri.account")
            actionable(account)
            try click(account, app: app, bundle: bundle)
            let accountPage = unique(settings, "settings.sync.meguri.account.content")
            _ = unique(accountPage, "settings.sync.meguri.account.address")
            _ = unique(accountPage, "settings.sync.meguri.account.username")
            let signOut = unique(accountPage, "settings.sync.meguri.signOut")
            XCTAssertEqual(signOut.elementType, .button)
            XCTAssertEqual(signOut.label, "Sign Out")
            actionable(signOut)
            try click(signOut, app: app, bundle: bundle)
            XCTAssertTrue(offSheet.waitForExistence(timeout: 10))
            XCTAssertEqual(offSheets.count, 1)
            XCTAssertTrue(offSheet.staticTexts["Turn Off Sync?"].exists)
            XCTAssertTrue(offConfirm.waitForExistence(timeout: 10))
            actionable(offConfirm)
            try click(offConfirm, app: app, bundle: bundle)
            XCTAssertTrue(accountPage.waitForNonExistence(timeout: 60), "Successful sign-out must return from Account")
            func offIsReady() -> Bool {
                settings.sheets.count == 0 && picker.exists && picker.isEnabled && picker.isHittable && picker.value as? String == "Off"
                    && settings.staticTexts["Choose a service to sync this collection."].exists
                    && ["settings.sync.meguri.signIn", "settings.sync.meguri.account", "settings.sync.syncNow",
                        "settings.sync.status", "settings.sync.automatic", "settings.sync.troubleshooting"].allSatisfy {
                        settings.descendants(matching: .any).matching(identifier: $0).count == 0
                    }
            }
            waitForJourney({ offIsReady() }, "Account sign-out must return to the usable Off service picker")
            try choose("Meguri Sync")
            XCTAssertEqual(settings.sheets.count, 0)
            meguriForm()
            // Exercise native editing without a second sign-in or screenshots
            // containing the disposable journey's credentials.
            for (name, value) in [("address", "https://reconnect.example.test/"),
                                  ("username", "another-account"), ("password", "synthetic-password")] {
                try enter(value, id: "settings.sync.meguri.\(name)")
                if name != "password" {
                    XCTAssertEqual(unique(settings, "settings.sync.meguri.\(name)").value as? String, value)
                }
            }
            actionable(unique(settings, "settings.sync.meguri.signIn"))
            try choose("Off")
            waitForJourney({ offIsReady() }, "Owned provider journey cleanup-pending")
            journeyCleanup.pending = false
        }
        try app.bringToFront(bundleIdentifier: bundle)
        settings.typeKey("q", modifierFlags: .command)
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 10), "Native Quit must finish actual close and owned cleanup")
    }

    func testIncompleteSignInReturnRetainsPassword() throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundle = try build.bundleIdentifier
        guard build.configuration == .debug, bundle == "com.antoinefink.meguri.dev" else {
            throw XCTSkip("Requires an isolated development fixture launch")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(
            locale: "en_US", animations: false,
            route: "settings/sync/window/meguri-never-signed-in").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        let windows = app.windows.containing(.any, identifier: "settings.root.content")
        let settings = windows.firstMatch
        XCTAssertTrue(settings.waitForExistence(timeout: 10))
        XCTAssertEqual(windows.count, 1)

        func control(_ type: XCUIElement.ElementType, _ id: String) -> XCUIElement {
            let matches = settings.descendants(matching: type).matching(identifier: id)
            let target = matches.firstMatch
            XCTAssertTrue(target.waitForExistence(timeout: 10), id)
            XCTAssertEqual(matches.count, 1, id)
            return target
        }
        func actionable(_ target: XCUIElement) {
            let ready = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
                target.exists && target.isEnabled && target.isHittable
            }, object: nil)
            XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 10), .completed,
                "Native action must be enabled and hittable: \(target.identifier)")
        }
        func focus(_ target: XCUIElement) throws {
            try app.bringToFront(bundleIdentifier: bundle)
            actionable(target)
            target.click()
        }

        let address = control(.textField, "settings.sync.meguri.address")
        let username = control(.textField, "settings.sync.meguri.username")
        let password = control(.secureTextField, "settings.sync.meguri.password")
        let signIn = control(.button, "settings.sync.meguri.signIn")
        // Address edits clear the password, so finish the synthetic endpoint first.
        let endpoint = "https://meguri-40.invalid"
        try focus(address)
        try app.bringToFront(bundleIdentifier: bundle)
        address.typeKey("a", modifierFlags: .command)
        try app.bringToFront(bundleIdentifier: bundle)
        address.typeText(endpoint)
        let entered = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            address.value as? String == endpoint
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [entered], timeout: 10), .completed)
        XCTAssertEqual(username.value as? String, "", "Username must stay empty for the refused Return")
        try focus(password)
        try app.bringToFront(bundleIdentifier: bundle)
        password.typeText("Meguri40SyntheticPassword")
        XCTAssertFalse(signIn.isEnabled, "An incomplete form cannot sign in")
        // Return belongs only to the native secure field, with Username still empty.
        try focus(password)
        try app.bringToFront(bundleIdentifier: bundle)
        password.typeKey(.return, modifierFlags: [])

        try focus(username)
        try app.bringToFront(bundleIdentifier: bundle)
        username.typeText("meguri-40-synthetic-user")
        // Do not read the secure value or submit: actionability proves retention.
        actionable(signIn)
    }

    func testSettingsSearchFindsLocalizedTroubleshootingFromCollection() throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundle = try build.bundleIdentifier
        guard build.configuration == .debug, bundle == "com.antoinefink.meguri.dev" else {
            throw XCTSkip("Requires an isolated development fixture launch")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(
            locale: "en_US", animations: false,
            route: "settings/sync/window/meguri-connected").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        let settings = app.windows.containing(.any, identifier: "settings.root.content").firstMatch
        XCTAssertTrue(settings.waitForExistence(timeout: 10))

        func control(_ id: String) -> XCUIElement {
            let matches = settings.descendants(matching: .any).matching(identifier: id)
            let target = matches.firstMatch
            XCTAssertTrue(target.waitForExistence(timeout: 10), id)
            XCTAssertEqual(matches.count, 1, id)
            return target
        }
        func press(_ target: XCUIElement) throws {
            try app.bringToFront(bundleIdentifier: bundle)
            let actionable = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
                target.exists && target.isEnabled && target.isHittable
            }, object: nil)
            XCTAssertEqual(XCTWaiter.wait(for: [actionable], timeout: 10), .completed,
                "Native action must be enabled and hittable: \(target.identifier)")
            target.click()
        }
        let query = "Troubleshooting" // sync.settings.troubleshooting, en_US (T19.6).
        XCTAssertEqual(control("settings.sync.troubleshooting").label, query)
        let collection = control("settings.root.collection")
        try press(collection)
        _ = control("settings.root.importCollection")
        _ = control("settings.root.sync")

        let search = control("settings.root.search")
        XCTAssertEqual(search.elementType, .searchField)
        try press(search)
        try app.bringToFront(bundleIdentifier: bundle)
        search.typeKey("a", modifierFlags: .command)
        try app.bringToFront(bundleIdentifier: bundle)
        search.typeText(query)
        let entered = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            search.value as? String == query
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [entered], timeout: 10), .completed,
            "The native Settings search field must contain the exact localized label")
        // The current detail can persist after filtering; only sidebar rows prove results.
        XCTAssertTrue(collection.waitForNonExistence(timeout: 10), "Search must remove the unrelated Collection result")
        let sync = control("settings.root.sync")
        XCTAssertFalse(collection.exists, "Verify filtering before selecting the Sync result")
        try press(sync)
        let troubleshooting = control("settings.sync.troubleshooting")
        XCTAssertEqual(troubleshooting.label, query)
        try press(troubleshooting)
        XCTAssertEqual(control("sync.trouble.replaceDevice").elementType, .button,
            "Search must lead to the real Troubleshooting destination")
    }

    func testSettingsSectionsDiscardPushedSyncPageAndKeepNativeBack() throws {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundle = try build.bundleIdentifier
        guard build.configuration == .debug, bundle == "com.antoinefink.meguri.dev" else {
            throw XCTSkip("Requires an isolated development fixture launch")
        }
        let app = XCUIApplication()
        app.launchArguments = MeguriLaunch(
            locale: "en_US", animations: false,
            route: "settings/sync/window/meguri-connected").arguments
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        let settings = app.windows.containing(.any, identifier: "settings.root.content").firstMatch
        XCTAssertTrue(settings.waitForExistence(timeout: 10))

        func control(_ id: String) -> XCUIElement {
            let matches = settings.descendants(matching: .any).matching(identifier: id)
            let target = matches.firstMatch
            XCTAssertTrue(target.waitForExistence(timeout: 10), id)
            XCTAssertEqual(matches.count, 1, id)
            return target
        }
        func press(_ target: XCUIElement) throws {
            try app.bringToFront(bundleIdentifier: bundle)
            let actionable = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
                target.exists && target.isEnabled && target.isHittable
            }, object: nil)
            XCTAssertEqual(XCTWaiter.wait(for: [actionable], timeout: 10), .completed,
                "Native action must be enabled and hittable: \(target.identifier)")
            target.click()
        }
        func syncRoot() throws {
            try press(control("settings.root.sync"))
            _ = control("settings.sync.service")
            XCTAssertFalse(settings.descendants(matching: .any).matching(identifier: "sync.trouble.replaceDevice").firstMatch.exists)
        }
        func troubleshooting() throws {
            try press(control("settings.sync.troubleshooting"))
            XCTAssertFalse(control("sync.trouble.replaceDevice").isEnabled,
                "Replacement is unavailable in the connected render fixture")
        }
        try syncRoot()
        try troubleshooting()
        let back = settings.toolbars.buttons["Back"].firstMatch
        XCTAssertTrue(back.waitForExistence(timeout: 10))
        try press(back)
        _ = control("settings.sync.service")
        try troubleshooting()
        try press(control("settings.root.collection"))
        _ = control("settings.root.importCollection")
        let attachment = XCTAttachment(screenshot: settings.screenshot())
        attachment.name = "Collection after leaving pushed Sync Troubleshooting"
        attachment.lifetime = .keepAlways
        add(attachment)
        for (row, reached) in [("settings.backups.open", "settings.backups.create"),
                               ("settings.root.integrations", "settings.integrations.migaku.enabled")] {
            try syncRoot()
            try troubleshooting()
            try press(control(row))
            _ = control(reached)
        }
        try syncRoot()
    }

    func testExpandedTreesKeepUniqueIDsNativeDisclosureSelectionAndChildMenus() throws {
        let (app, bundle) = try launchFixture()
        // N14.1: the sidebar is the Mac's only deck outline; with no deck selected the
        // The detail column shows the Today page and no second deck list.
        let sidebarParent = namedRow(app, prefix: "home.sidebar.deck.", path: "Local Review")
        let sidebarChild = namedRow(app, prefix: "home.sidebar.deck.", path: "Local Review › Cards")
        let parentID = String(sidebarParent.identifier.dropFirst("home.sidebar.deck.".count))
        let childID = String(sidebarChild.identifier.dropFirst("home.sidebar.deck.".count))
        assertTodayRoot(app, readyDeckID: childID)
        try assertExpandedHierarchy(app, parentID: parentID, childID: childID)

        // Each click hits the real AppKit triangle in this deck's native row.
        try click(triangle(app, rowID: sidebarParent.identifier), app: app, bundle: bundle)
        XCTAssertTrue(sidebarChild.waitForNonExistence(timeout: 10))
        assertExpansionState(app, parentID: parentID, expanded: false)
        XCTAssertTrue(sidebarParent.exists)
        // Today lists what waits whatever the outline shows.
        assertTodayRoot(app, readyDeckID: childID)
        try assertUniqueIDs(app)

        try click(triangle(app, rowID: sidebarParent.identifier), app: app, bundle: bundle)
        XCTAssertTrue(sidebarChild.waitForExistence(timeout: 10))
        assertExpansionState(app, parentID: parentID, expanded: true)
        assertTodayRoot(app, readyDeckID: childID)
        try assertExpandedHierarchy(app, parentID: parentID, childID: childID)

        try click(sidebarParent, app: app, bundle: bundle)
        assertPage(app, deckID: parentID)
        XCTAssertTrue(sidebarChild.exists, "Selecting a parent must not collapse it")
        try openChildMenu(sidebarChild, deckID: childID, app: app, bundle: bundle)
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey(XCUIKeyboardKey.escape.rawValue, modifierFlags: [])
        XCTAssertTrue(menuItem(app, action: "study", deckID: childID).waitForNonExistence(timeout: 10))
        // N20.2: the menu has no Overview; the row itself opens the child's page.
        try click(sidebarChild, app: app, bundle: bundle)
        assertPage(app, deckID: childID)
        try showDecksRoot(app, bundle: bundle)
        assertTodayRoot(app, readyDeckID: childID)
        XCTAssertTrue(sidebarChild.waitForExistence(timeout: 10))
        try click(sidebarChild, app: app, bundle: bundle)
        assertPage(app, deckID: childID)
        assertExpansionState(app, parentID: parentID, expanded: true)

        // Collapsing a sidebar ancestor must leave the selected child's page alone.
        try click(triangle(app, rowID: sidebarParent.identifier), app: app, bundle: bundle)
        XCTAssertTrue(sidebarChild.waitForNonExistence(timeout: 10))
        assertExpansionState(app, parentID: parentID, expanded: false)
        assertPage(app, deckID: childID)
        try click(triangle(app, rowID: sidebarParent.identifier), app: app, bundle: bundle)
        XCTAssertTrue(sidebarChild.waitForExistence(timeout: 10))
        assertExpansionState(app, parentID: parentID, expanded: true)
        try click(sidebarParent, app: app, bundle: bundle)
        assertPage(app, deckID: parentID)
        XCTAssertTrue(sidebarChild.exists, "Selecting a parent must not collapse it")
        try click(sidebarChild, app: app, bundle: bundle)
        assertPage(app, deckID: childID)
        try showDecksRoot(app, bundle: bundle)
        assertTodayRoot(app, readyDeckID: childID)
        try assertExpandedHierarchy(app, parentID: parentID, childID: childID)
    }

    func testSavedStudyCollapseSurvivesRestartWithoutReseeding() throws {
        let (app, bundle) = try launchFixture()
        let parent = namedRow(app, prefix: "home.sidebar.deck.", path: "Local Review")
        let child = namedRow(app, prefix: "home.sidebar.deck.", path: "Local Review › Cards")
        let parentID = String(parent.identifier.dropFirst("home.sidebar.deck.".count))
        let childID = String(child.identifier.dropFirst("home.sidebar.deck.".count))
        try assertExpandedHierarchy(app, parentID: parentID, childID: childID)
        try click(triangle(app, rowID: parent.identifier), app: app, bundle: bundle)
        XCTAssertTrue(child.waitForNonExistence(timeout: 10))
        assertExpansionState(app, parentID: parentID, expanded: false)
        // Native Quit awaits ReviewCollection.close and its pending collapse write.
        // Relaunch only after that graceful termination, without replacing the DB.
        try app.bringToFront(bundleIdentifier: bundle)
        app.typeKey("q", modifierFlags: .command)
        XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))
        app.launchArguments = launchArguments()
        app.launch()
        try showDecksRoot(app, bundle: bundle)
        let sidebarRowID = "home.sidebar.deck.\(parentID)"
        XCTAssertTrue(element(app, sidebarRowID).waitForExistence(timeout: 20))
        XCTAssertFalse(element(app, "home.sidebar.deck.\(childID)").exists)
        assertExpansionState(app, parentID: parentID, expanded: false)
        assertTodayRoot(app, readyDeckID: childID)
        try assertUniqueIDs(app)
        try click(triangle(app, rowID: sidebarRowID), app: app, bundle: bundle)
        XCTAssertTrue(element(app, "home.sidebar.deck.\(childID)").waitForExistence(timeout: 10))
        assertExpansionState(app, parentID: parentID, expanded: true)
        try assertExpandedHierarchy(app, parentID: parentID, childID: childID)
    }

    func testHeatmapClickOwnsDayKeysAndEscapeReturnsHomeKeys() throws {
        let (app, bundle) = try launchFixture()
        let grids = app.descendants(matching: .any).matching(identifier: "home.activity.grid")
        let grid = grids.element(boundBy: 0)

        func snapshot(matching matches: @escaping (Data) -> Bool) throws -> Data {
            var image: Data?
            let ready = expectation(for: NSPredicate { _, _ in
                guard grid.exists, grid.isHittable else { return false }
                let current = grid.screenshot().pngRepresentation
                image = current
                return matches(current)
            }, evaluatedWith: nil)
            wait(for: [ready], timeout: 20)
            return try XCTUnwrap(image)
        }
        var previous: Data?
        let closed = try snapshot { current in
            let stable = previous == current
            previous = current
            return stable
        }
        XCTAssertEqual(grids.count, 1)
        let frame = grid.frame
        // N14.11: 10-point squares, 2-point gaps; the first row is Sunday in en_US.
        let weeks = Int((frame.width + 2) / 12)
        XCTAssertGreaterThan(weeks, 17)
        // Sunday sixteen weeks back has no history in this recipe. The caption and
        // footnote surround the 82-point grid with the same line height and spacing.
        let day = grid.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(
            dx: CGFloat(weeks - 17) * 12 + 5, dy: (frame.height - 82) / 2 + 5))
        try click(day, app: app, bundle: bundle)
        let clicked = try snapshot { $0 != closed }

        func key(_ key: XCUIKeyboardKey) throws {
            try app.bringToFront(bundleIdentifier: bundle)
            app.typeKey(key, modifierFlags: [])
        }
        try key(.leftArrow)
        let left = try snapshot { $0 != closed && $0 != clicked }
        try key(.downArrow)
        let down = try snapshot { $0 != closed && $0 != clicked && $0 != left }
        try key(.return)
        _ = try snapshot { $0 == down }
        XCTAssertFalse(element(app, "review.session.screen").exists)
        // A single click changes the pinned day after keyboard movement.
        try click(day, app: app, bundle: bundle)
        _ = try snapshot { $0 != closed && $0 != down }
        try key(.escape)
        _ = try snapshot { $0 == closed }
        XCTAssertFalse(element(app, "review.session.screen").exists)
        // No click between closing the day and starting Study from Home's keyboard.
        try key(.return)
        XCTAssertTrue(element(app, "review.session.screen").waitForExistence(timeout: 20))
    }

    private func launchFixture() throws -> (XCUIApplication, String) {
        continueAfterFailure = false
        let build = try BuildUnderTest.current()
        let bundle = try build.bundleIdentifier
        guard build.hasHooks, bundle.hasSuffix(".dev") else {
            throw XCTSkip("The generated recipe requires an isolated development test container")
        }
        let app = XCUIApplication()
        app.launchArguments = launchArguments(fixture: build.repositoryRoot.appending(path: "build/fixtures/recipes/local-review-1"))
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        try showDecksRoot(app, bundle: bundle)
        return (app, bundle)
    }

    private func launchArguments(fixture: URL? = nil) -> [String] {
        // In particular, the restart omits -MeguriFixture, which replaces the DB.
        MeguriLaunch(fixture: fixture, now: "2030-01-15T10:00:00+01:00", timeZone: "Europe/Paris",
            locale: "en_US", animations: false).arguments
    }

    private func showDecksRoot(_ app: XCUIApplication, bundle: String) throws {
        let home = element(app, "shell.root.sidebar.home")
        XCTAssertTrue(home.waitForExistence(timeout: 20))
        try click(home, app: app, bundle: bundle)
        XCTAssertTrue(element(app, "home.collection.screen").waitForExistence(timeout: 20),
            "Stage the generated local-review-1 fixture through tools/mg")
    }

    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).element(boundBy: 0)
    }

    private func namedRow(_ app: XCUIApplication, prefix: String, path: String) -> XCUIElement {
        let rows = app.descendants(matching: .any).matching(NSPredicate(
            format: "identifier BEGINSWITH %@ AND label == %@", prefix, path))
        XCTAssertTrue(rows.element(boundBy: 0).waitForExistence(timeout: 20))
        XCTAssertEqual(rows.count, 1, "Each deck retains its own selection identifier")
        return rows.element(boundBy: 0)
    }

    private func triangle(_ app: XCUIApplication, rowID: String) -> XCUIElement {
        let outlines = app.outlines.containing(.any, identifier: rowID)
        XCTAssertEqual(outlines.count, 1)
        let rows = outlines.element(boundBy: 0).outlineRows.containing(.any, identifier: rowID)
        XCTAssertEqual(rows.count, 1)
        let triangles = rows.element(boundBy: 0).cells.disclosureTriangles
            .matching(identifier: "NSOutlineViewDisclosureButtonKey")
        XCTAssertEqual(triangles.count, 1, "Scope repeated system IDs to the deck's native outline row/cell")
        let target = triangles.element(boundBy: 0)
        XCTAssertEqual(target.elementType, .disclosureTriangle)
        XCTAssertTrue(target.isEnabled)
        XCTAssertTrue(target.isHittable)
        return target
    }

    private func click(_ target: XCUIElement, app: XCUIApplication, bundle: String) throws {
        try app.bringToFront(bundleIdentifier: bundle)
        target.clickOrTap()
    }

    private func click(_ target: XCUICoordinate, app: XCUIApplication, bundle: String) throws {
        try app.bringToFront(bundleIdentifier: bundle)
        target.click()
    }

    private func assertExpansionState(_ app: XCUIApplication, parentID: String, expanded: Bool) {
        for prefix in ["home.sidebar.deck"] {
            let target = triangle(app, rowID: "\(prefix).\(parentID)")
            let state = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
                target.exists && Self.nativeExpansionValue(target.value) == expanded
            }, object: nil)
            XCTAssertEqual(XCTWaiter.wait(for: [state], timeout: 10), .completed,
                "The row's native triangle must report exactly 0 or 1 for the expected expansion state")
            XCTAssertEqual(Self.nativeExpansionValue(target.value), expanded)
        }
    }

    private nonisolated static func nativeExpansionValue(_ value: Any?) -> Bool? {
        if let value = value as? String {
            switch value {
            case "0": return false
            case "1": return true
            default: return nil
            }
        }
        if let value = value as? NSNumber {
            if value == NSNumber(value: 0) { return false }
            if value == NSNumber(value: 1) { return true }
        }
        return nil
    }

    /// N14.1, N24.2: with no deck selected the detail is Today: one Study for every
    /// deck with cards waiting and its summary, no deck rows, and no second deck outline.
    private func assertTodayRoot(_ app: XCUIApplication, readyDeckID: String) {
        XCTAssertTrue(element(app, "home.collection.screen").exists)
        XCTAssertFalse(app.buttons["home.deck.study"].exists, "Disclosure must not select a deck or start Study")
        let study = app.buttons.matching(identifier: "home.today.studyAll")
        XCTAssertTrue(study.element(boundBy: 0).waitForExistence(timeout: 10), "Today must offer Study while cards wait")
        XCTAssertEqual(study.count, 1)
        XCTAssertTrue(study.element(boundBy: 0).isEnabled)
        XCTAssertTrue(element(app, "home.today.studyAll.summary").exists)
        XCTAssertFalse(element(app, "home.today.deck.\(readyDeckID)").exists, "Today lists no decks (N24.2)")
        XCTAssertEqual(app.descendants(matching: .any).matching(NSPredicate(
            format: "identifier BEGINSWITH %@", "home.deck.row.")).count, 0, "The sidebar is the only deck outline")
        XCTAssertFalse(element(app, "review.session.screen").exists)
    }

    private func assertPage(_ app: XCUIApplication, deckID: String) {
        XCTAssertTrue(element(app, "home.deck.page.\(deckID)").waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["home.deck.study"].exists)
        XCTAssertFalse(element(app, "review.session.screen").exists, "Selection must not start Study")
    }

    private func menuItem(_ app: XCUIApplication, action: String, deckID: String) -> XCUIElement {
        app.menuItems.matching(identifier: "home.deckMenu.\(action).\(deckID)").element(boundBy: 0)
    }

    private func openChildMenu(_ row: XCUIElement, deckID: String, app: XCUIApplication, bundle: String) throws {
        try app.bringToFront(bundleIdentifier: bundle)
        row.rightClick()
        // N20.2: Normal decks expose all ten actions in DeckMenu order.
        let actions = [(action: "study", title: "Study"), (action: "addNote", title: "Add Note"),
            (action: "browse", title: "Browse Cards"), (action: "statistics", title: "Deck Statistics"),
            (action: "customStudy", title: "Custom Study"), (action: "rename", title: "Rename"),
            (action: "subdeck", title: "New Subdeck"), (action: "options", title: "Deck Options"),
            (action: "export", title: "Export Deck"), (action: "delete", title: "Delete Deck")]
        for (action, title) in actions {
            let matches = app.menuItems.matching(identifier: "home.deckMenu.\(action).\(deckID)")
            XCTAssertTrue(matches.element(boundBy: 0).waitForExistence(timeout: 10))
            XCTAssertEqual(matches.count, 1)
            XCTAssertTrue(matches.element(boundBy: 0).isEnabled)
            XCTAssertTrue(matches[title].exists, "The owned action must have its native caption: \(title)")
        }
        let ownedItems = app.menuItems.matching(NSPredicate(
            format: "identifier BEGINSWITH %@ AND identifier ENDSWITH %@", "home.deckMenu.", ".\(deckID)"))
        XCTAssertEqual(ownedItems.allElementsBoundByIndex.map(\.identifier),
            actions.map { "home.deckMenu.\($0.action).\(deckID)" }, "Owned actions must retain their menu order")
    }

    private func assertExpandedHierarchy(_ app: XCUIApplication, parentID: String, childID: String) throws {
        XCTAssertEqual(parentID, "1884308400001")
        XCTAssertEqual(childID, "1884308400002")
        assertExpansionState(app, parentID: parentID, expanded: true)
        let tree = try HierarchyExport.tree(app)
        // These are the generated fixture's exported selection controls, including
        // AppKit's staticText parent labels and numeric sidebar badge values.
        let expectedRows = [
            (id: "home.sidebar.deck.1884308400001", type: "staticText", label: "Local Review", value: "4"),
            (id: "home.sidebar.deck.1884308400002", type: "button", label: "Local Review › Cards", value: "4")
        ]
        for expected in expectedRows {
            let rows = tree.elements(expected.id)
            XCTAssertEqual(rows.count, 1, "Each deck must expose exactly one selection control: \(expected.id)")
            let row = try XCTUnwrap(rows.first)
            XCTAssertEqual(row.type, expected.type, expected.id)
            XCTAssertEqual(row.label, expected.label, expected.id)
            XCTAssertEqual(row.value, expected.value, expected.id)
            XCTAssertTrue(row.enabled, expected.id)
        }
        try assertUniqueIDs(app)
    }

    private func assertUniqueIDs(_ app: XCUIApplication) throws {
        let tree = try HierarchyExport.tree(app)
        let home = tree.root.allNodes().filter { $0.identifier.hasPrefix("home.deck.") || $0.identifier.hasPrefix("home.sidebar.") || $0.identifier.hasPrefix("home.today.") }
        let identifiers = home.map(\.identifier)
        XCTAssertEqual(Set(identifiers).count, identifiers.count, "Own Home/sidebar IDs must be unique in the real native tree")
        let attachment = XCTAttachment(data: try HierarchyExport.json(tree, platform: "mac",
            screenshotOrigin: tree.window.origin, screenshotScale: 1), uniformTypeIdentifier: "public.json")
        attachment.name = "production-mac-home-hierarchy"
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
#endif
