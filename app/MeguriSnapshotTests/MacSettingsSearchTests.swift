#if os(macOS)
import AppKit
import ApplicationServices
@testable import AppModel
import CoreBridge
import Darwin
import Settings
import SwiftUI
import Testing

@MainActor @Suite(.serialized) struct MacSettingsSearchTests {
    @Test(.timeLimit(.minutes(1))) func normalAccountSyncShowsRealMeguriSetupControls() async throws {
        try await SnapshotAppLifecycle.shared.withExclusiveAccess {
            let files = FileManager.default
            let temporary = try #require(realpath(files.temporaryDirectory.path, nil))
            defer { free(temporary) }
            let root = URL(filePath: String(cString: temporary)).appending(path: "synthetic-native-account-sync-\(UUID().uuidString)")
            let directory = root.appending(path: "collection")
            let backups = root.appending(path: "backups")
            let installation = root.appending(path: "installation")
            try files.createDirectory(at: directory, withIntermediateDirectories: true)
            defer { try? files.removeItem(at: root) }
            var configuration = LaunchConfiguration()
            configuration.collectionLocation = AppModel.CollectionLocation(directory: directory, backupsDirectory: backups)
            let sync = SyncCoordinator(directory: directory, defaults: nil)
            let collection = ReviewCollection(configuration: configuration, navigation: AppNavigation(), sync: sync,
                providerDirectory: installation)
            let contentSize = NSSize(width: 900, height: 700)
            let window = NSWindow(contentRect: NSRect(origin: .zero, size: contentSize),
                styleMask: [.titled, .resizable], backing: .buffered, defer: false)
            let windowIdentifier = "synthetic-account-sync-\(UUID().uuidString)"
            window.setAccessibilityIdentifier(windowIdentifier)
            window.isReleasedWhenClosed = false
            let controller = NSHostingController(rootView: AccountSyncView(collection: collection, host: .settings))
            controller.sizingOptions = []
            defer {
                window.contentViewController = nil; window.close()
                withExtendedLifetime(controller) {}
            }
            do {
                await collection.start()
                try #require(collection.state == .noFile)
                // Import the public synthetic package through the ordinary
                // Files owner, with every persistence root under this fixture.
                var checkout = URL(filePath: #filePath)
                for _ in 0..<3 { checkout.deleteLastPathComponent() }
                let source = checkout.appending(path: "app/Fixtures/CollectionEntry/review.colpkg")
                collection.entry.present(); collection.entry.inspect(source)
                await collection.entry.waitForCompletion()
                try #require(collection.entry.preview != nil)
                collection.entry.confirm(); await collection.entry.waitForCompletion()
                try #require(collection.state == .ready)
                try #require(collection.sync.providerState?.selection == .localOnly)
                window.contentViewController = controller
                window.setContentSize(contentSize)
                controller.view.frame = NSRect(origin: .zero, size: contentSize)
                window.orderFront(nil); window.layoutIfNeeded(); controller.view.layoutSubtreeIfNeeded()
                window.displayIfNeeded()
                let accountAX = NativeAccountAX(window: window, controller: controller, windowIdentifier: windowIdentifier,
                    collection: collection)
                do {
                    try await waitForNativeAccountState {
                        let graph = try accountAX.snapshot()
                        return try graph.service()?.value == "Off"
                    }
                    // T19.2: a choice made while the value is Off opens no confirmation.
                    try await accountAX.select("Meguri Sync")
                    try await waitForNativeAccountState {
                        guard collection.sync.providerState?.selection == .meguri, !collection.sync.meguriBusy,
                              !collection.syncPresentation.serviceChanging else { return false }
                        let graph = try accountAX.snapshot()
                        return try graph.nodes.allSatisfy({ $0.role != kAXMenuRole })
                            && graph.service()?.value == "Meguri Sync"
                            && graph.element("settings.sync.meguri.signIn") != nil
                    }
                } catch {
                    print("nativeAccountState phase=first transition")
                    accountAX.lastQuery?.recordDiagnostic()
                    throw error
                }
                #expect(window.attachedSheet == nil)
                let accountGraph = try accountAX.snapshot()
                for id in ["address", "username", "password", "signIn"] {
                    let accountElementResult = try accountGraph.element("settings.sync.meguri.\(id)")
                    let element = try #require(accountElementResult)
                    #expect(element.role == (id == "signIn" ? kAXButtonRole : kAXTextFieldRole))
                }
                let passwordElementResult = try accountGraph.element("settings.sync.meguri.password")
                let password = try #require(passwordElementResult)
                let securePassword = password.subrole == kAXSecureTextFieldSubrole
                #expect(securePassword)
                // T21.2: before the first sign-in the section is the form alone: no status,
                // Sync Automatically or Sync Now. T19.6: no media toggle, Pause, Sign Out,
                // Stop Using or Connect; no iCloud footer.
                #expect(collection.sync.meguriSetupNotFinished)
                for id in ["settings.sync.status", "settings.sync.automatic", "settings.sync.syncNow",
                           "settings.sync.media", "settings.sync.pause", "settings.sync.stop", "settings.sync.connect",
                           "settings.sync.meguri.signOut", "settings.sync.privacyFooter"] {
                    let absent = try accountGraph.element(id) == nil
                    #expect(absent)
                }
                #expect(collection.sync.meguriPhase == .unconfigured)
                #expect(collection.sync.meguriPreview == nil && collection.sync.meguriRoundReport == nil)
                // T21.2: before its first sign-in Meguri Sync holds nothing to lose, so
                // leaving it asks nothing; the question itself (T21.1) is covered once
                // signed in, by MacHomeHierarchyTests.
                do {
                    try await accountAX.select("Off")
                    try await waitForNativeAccountState {
                        guard collection.sync.providerState?.selection == .localOnly,
                              !collection.syncPresentation.serviceChanging else { return false }
                        let graph = try accountAX.snapshot()
                        return try graph.nodes.allSatisfy({ $0.role != kAXMenuRole })
                            && graph.service()?.value == "Off"
                    }
                } catch {
                    print("nativeAccountState phase=second transition")
                    accountAX.lastQuery?.recordDiagnostic()
                    throw error
                }
                #expect(window.attachedSheet == nil)
                #expect(collection.sync.meguriLastCommand == nil && collection.sync.meguriRoundReport == nil)
                try #require(await collection.close())
            } catch { _ = await collection.close(); throw error }
        }
    }
    private func waitForNativeAccountState(line: Int = #line, _ ready: () throws -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(20)
        while ContinuousClock.now < deadline {
            if try ready() { return }
            await Task.yield()
        }
        Issue.record("timeout: waitForNativeAccountState from line \(line)")
        throw NativeAccountStateFailure.notSettled
    }

    private enum NativeAccountStateFailure: Error {
        case notSettled, detached, incompleteGraph, duplicateIdentifier, inappropriateRole, invalidOptions
        case axFailure, malformedAttribute, foreignElement, objectLimit, depthLimit
    }

    private struct NativeAccountNode {
        let element: AXUIElement
        let identifier: String?
        let role: String
        let subrole: String?
        let value: String?
        let title: String?
        let enabled: Bool?
        var children: [Int] = []
    }

    private struct NativeAccountGraph {
        var nodes: [NativeAccountNode] = []

        func element(_ identifier: String) throws -> NativeAccountNode? {
            let matches = nodes.filter { $0.identifier == identifier }
            guard matches.count <= 1 else { throw NativeAccountStateFailure.duplicateIdentifier }
            return matches.first
        }

        func service() throws -> NativeAccountNode? {
            guard let popup = try element("settings.sync.service") else { return nil }
            guard popup.role == kAXPopUpButtonRole, popup.enabled == true,
                  nodes.filter({ $0.role == kAXPopUpButtonRole }).count == 1 else {
                throw NativeAccountStateFailure.inappropriateRole
            }
            return popup
        }

        // Only indices in this complete, bounded snapshot; no further AX roots.
        func descendants(of element: AXUIElement) -> [NativeAccountNode] {
            guard let index = nodes.firstIndex(where: { CFEqual($0.element, element) }) else { return [] }
            var pending = Array(nodes[index].children.reversed())
            var result: [NativeAccountNode] = []
            while let index = pending.popLast() {
                result.append(nodes[index])
                pending.append(contentsOf: nodes[index].children.reversed())
            }
            return result
        }
    }

    // Public CF AX calls stay on the GUI's main actor, including during native menu tracking.
    @MainActor private final class NativeAccountAXQuery {
        let deadline: ContinuousClock.Instant
        var phase = "attachment"
        var firstFailure: String?
        var firstAXError: Int32?
        var windows = 0, matchedWindows = 0, visited = 0, services = 0, popups = 0, menus = 0, items = 0
        var attachedMenus: [AXUIElement] = []
        private let maxObjects = 128

        init(deadline: ContinuousClock.Instant) { self.deadline = deadline }

        func fail(_ error: NativeAccountStateFailure) -> NativeAccountStateFailure {
            if firstFailure == nil { firstFailure = phase }
            return error
        }

        func check(_ error: AXError) throws {
            guard error == .success else {
                if firstAXError == nil { firstAXError = error.rawValue }
                throw fail(.axFailure)
            }
        }

        func prepare(_ element: AXUIElement, phase: String) throws {
            self.phase = phase
            let remaining = ContinuousClock.now.duration(to: deadline).components
            let seconds = Double(remaining.seconds) + Double(remaining.attoseconds) / 1e18
            guard seconds > 0 else { throw fail(.notSettled) }
            try check(AXUIElementSetMessagingTimeout(element, Float(min(seconds, 0.25))))
        }

        func read(_ element: AXUIElement, _ attribute: String, optional: Bool = false) throws -> CFTypeRef? {
            try prepare(element, phase: attribute)
            var value: CFTypeRef?
            let error = AXUIElementCopyAttributeValue(element, attribute as CFString, &value)
            // These are normal absence only for explicitly optional attributes/leaf children.
            if optional && (error == .noValue || error == .attributeUnsupported) {
                guard ContinuousClock.now < deadline else { throw fail(.notSettled) }
                return nil
            }
            try check(error)
            guard ContinuousClock.now < deadline else { throw fail(.notSettled) }
            guard let value else { throw fail(.malformedAttribute) }
            return value
        }

        func string(_ element: AXUIElement, _ attribute: String, optional: Bool = false) throws -> String? {
            guard let value = try read(element, attribute, optional: optional) else { return nil }
            guard CFGetTypeID(value) == CFStringGetTypeID(), let string = value as? String else {
                throw fail(.malformedAttribute)
            }
            return string
        }

        func enabled(_ element: AXUIElement) throws -> Bool {
            guard let value = try read(element, kAXEnabledAttribute), CFGetTypeID(value) == CFBooleanGetTypeID(),
                  let enabled = value as? Bool else {
                throw fail(.malformedAttribute)
            }
            return enabled
        }

        func relation(_ element: AXUIElement, _ attribute: String) throws -> AXUIElement? {
            guard let value = try read(element, attribute, optional: true) else { return nil }
            guard CFGetTypeID(value) == AXUIElementGetTypeID() else { throw fail(.malformedAttribute) }
            return unsafeDowncast(value, to: AXUIElement.self)
        }

        func elements(_ element: AXUIElement, _ attribute: String, optional: Bool = false) throws -> [AXUIElement] {
            guard let value = try read(element, attribute, optional: optional) else { return [] }
            guard CFGetTypeID(value) == CFArrayGetTypeID(), let array = value as? [AXUIElement] else {
                throw fail(.malformedAttribute)
            }
            guard array.count <= maxObjects else { throw fail(.objectLimit) }
            guard array.allSatisfy({ CFGetTypeID($0) == AXUIElementGetTypeID() }) else {
                throw fail(.malformedAttribute)
            }
            return array
        }

        func requireOwnProcess(_ element: AXUIElement) throws {
            try prepare(element, phase: "pid")
            var pid: pid_t = 0
            try check(AXUIElementGetPid(element, &pid))
            guard pid == ProcessInfo.processInfo.processIdentifier else { throw fail(.foreignElement) }
        }

        func perform(_ action: String, on element: AXUIElement) throws {
            try requireOwnProcess(element)
            try prepare(element, phase: action)
            try check(AXUIElementPerformAction(element, action as CFString))
            guard ContinuousClock.now < deadline else { throw fail(.notSettled) }
        }

        func recordDiagnostic() {
            // Counts and fixed API/phase names only; never observed titles, values or identifiers.
            print("nativeAccountAX windows=\(windows) matchedWindows=\(matchedWindows) visited=\(visited)"
                + " exactServiceCount=\(services) popups=\(popups) menus=\(menus) items=\(items)"
                + " phase=\(phase) firstFailure=\(firstFailure ?? "none")"
                + " firstAXError=\(firstAXError.map { String($0) } ?? "none")")
        }
    }

    @MainActor private final class NativeAccountAX {
        let window: NSWindow
        let controller: NSViewController
        let windowIdentifier: String
        let collection: ReviewCollection
        var lastQuery: NativeAccountAXQuery?

        init(window: NSWindow, controller: NSViewController, windowIdentifier: String, collection: ReviewCollection) {
            self.window = window; self.controller = controller; self.windowIdentifier = windowIdentifier
            self.collection = collection
        }

        func modelMatches(_ title: String) -> Bool {
            collection.sync.providerState?.selection == (title == "Off" ? .localOnly : .meguri)
                && !collection.sync.meguriBusy && !collection.syncPresentation.serviceChanging
        }

        func snapshot(deadline: ContinuousClock.Instant? = nil, popup: AXUIElement? = nil) throws -> NativeAccountGraph {
            let snapshotDeadline = ContinuousClock.now + .seconds(2)
            let query = NativeAccountAXQuery(deadline: min(deadline ?? snapshotDeadline, snapshotDeadline))
            lastQuery = query
            // Validate the existing objects before layout or any public AX query.
            guard window.contentViewController === controller, window.contentView === controller.view,
                  controller.view.window === window, window.isVisible else { throw query.fail(.detached) }
            window.layoutIfNeeded(); controller.view.layoutSubtreeIfNeeded(); window.displayIfNeeded()
            let application = AXUIElementCreateApplication(ProcessInfo.processInfo.processIdentifier)
            let windows = try query.elements(application, kAXWindowsAttribute)
            query.windows = windows.count
            var matches: [AXUIElement] = []
            // Candidate windows get only pid/identifier reads, never descendant traversal.
            for candidate in windows {
                try query.requireOwnProcess(candidate)
                if try query.string(candidate, kAXIdentifierAttribute, optional: true) == windowIdentifier {
                    matches.append(candidate)
                }
            }
            query.matchedWindows = matches.count
            guard matches.count == 1, let fixture = matches.first else { throw query.fail(.incompleteGraph) }
            var graph = NativeAccountGraph()
            let leafRoles: Set<String> = [kAXButtonRole, kAXCheckBoxRole, kAXRadioButtonRole, kAXMenuItemRole,
                kAXStaticTextRole, kAXTextFieldRole, kAXImageRole, kAXPopUpButtonRole]
            let standardWindowControlSubroles: Set<String> = [
                "AXZoomButton", "AXCloseButton", "AXMinimizeButton", "AXFullScreenButton"
            ]
            func visit(_ element: AXUIElement, parent: AXUIElement?, depth: Int, underPopup: Bool) throws -> Int {
                guard depth <= 16 else { throw query.fail(.depthLimit) }
                guard graph.nodes.count < 128 else { throw query.fail(.objectLimit) }
                guard !graph.nodes.contains(where: { CFEqual($0.element, element) }) else {
                    throw query.fail(.incompleteGraph) // Cycle or repeated child: never silently truncate.
                }
                try query.requireOwnProcess(element)
                if let parent {
                    let actualParent = try query.relation(element, kAXParentAttribute)
                    let actualWindow = try query.relation(element, kAXWindowAttribute)
                    guard actualParent != nil || actualWindow != nil,
                          actualParent.map({ CFEqual($0, parent) }) != false,
                          actualWindow.map({ CFEqual($0, fixture) }) != false else {
                        throw query.fail(.foreignElement)
                    }
                }
                guard let role = try query.string(element, kAXRoleAttribute),
                      (parent == nil ? role == kAXWindowRole : role != kAXWindowRole && role != kAXApplicationRole) else {
                    throw query.fail(.inappropriateRole)
                }
                // Retain an owned menu for cancellation even if a later subtree read fails.
                if underPopup && role == kAXMenuRole { query.attachedMenus.append(element) }
                let identifier = try query.string(element, kAXIdentifierAttribute, optional: true)
                let isPopup = role == kAXPopUpButtonRole, item = role == kAXMenuItemRole
                let node = NativeAccountNode(element: element, identifier: identifier, role: role,
                    subrole: try query.string(element, kAXSubroleAttribute, optional: true),
                    value: isPopup ? try query.string(element, kAXValueAttribute) : nil,
                    title: item ? try query.string(element, kAXTitleAttribute) : nil,
                    enabled: isPopup || item ? try query.enabled(element) : nil)
                let index = graph.nodes.count
                graph.nodes.append(node)
                query.visited += 1
                if identifier == "settings.sync.service" { query.services += 1 }
                if isPopup { query.popups += 1 }
                if role == kAXMenuRole { query.menus += 1 }
                if item { query.items += 1 }
                // Keep verified standard window controls counted, but stop at their boundary:
                // the zoom button can publish a window-management menu outside the hosted content.
                if parent.map({ CFEqual($0, fixture) }) == true, role == kAXButtonRole,
                   let subrole = node.subrole, standardWindowControlSubroles.contains(subrole) {
                    return index
                }
                // Missing children are valid only on known terminal roles (including a closed popup).
                let children = try query.elements(element, kAXChildrenAttribute, optional: leafRoles.contains(role))
                for child in children {
                    let insidePopup = underPopup || popup.map { CFEqual($0, element) } == true
                    let childIndex = try visit(child, parent: element, depth: depth + 1, underPopup: insidePopup)
                    graph.nodes[index].children.append(childIndex)
                }
                return index
            }
            _ = try visit(fixture, parent: nil, depth: 0, underPopup: false)
            return graph
        }

        func select(_ title: String) async throws {
            let driver = NativeAccountMenuSelection(owner: self, title: title)
            defer { driver.finish() }
            try await driver.run()
        }
    }

    // Tracking-mode polling selects the real AX item; default-only turns open and settle it.
    @MainActor private final class NativeAccountMenuSelection: NSObject {
        let owner: NativeAccountAX
        let title: String
        let deadline = ContinuousClock.now + .seconds(20)
        var timer: Timer?
        var escapeTimer: Timer?
        var popup: AXUIElement?
        var fixtureWindow: AXUIElement?
        var menu: AXUIElement?
        var trackedMenus: [(menu: NSMenu, ended: Bool)] = []
        var result: Result<Void, Error>?
        var continuation: CheckedContinuation<Void, Error>?
        var polling = false, selecting = false, opening = false, openingReturned = false, selected = false
        var cancelling = false, cancellationAttempted = false
        var phase = "popup-snapshot"

        init(owner: NativeAccountAX, title: String) { self.owner = owner; self.title = title }

        func run() async throws {
            try await withCheckedThrowingContinuation { continuation in
                self.continuation = continuation
                // Independent of AX polling, armed before the single opening press.
                let remaining = ContinuousClock.now.duration(to: deadline).components
                let escape = Timer(timeInterval: Double(remaining.seconds) + Double(remaining.attoseconds) / 1e18,
                    target: self, selector: #selector(deadlineEscape(_:)), userInfo: nil, repeats: false)
                escapeTimer = escape
                RunLoop.main.add(escape, forMode: .eventTracking)
                RunLoop.main.add(escape, forMode: .default)
                nextDefaultTurn(#selector(open(_:)))
            }
        }

        private func nextDefaultTurn(_ selector: Selector) {
            timer?.invalidate()
            let timer = Timer(timeInterval: 0, target: self, selector: selector, userInfo: nil, repeats: false)
            self.timer = timer
            RunLoop.main.add(timer, forMode: .default) // Never common modes or Swift task reentrancy.
        }

        @objc private func open(_ timer: Timer) {
            guard result == nil else { return }
            do {
                guard ContinuousClock.now < deadline else { throw NativeAccountStateFailure.notSettled }
                let previousTitle = title == "Off" ? "Meguri Sync" : "Off"
                guard owner.modelMatches(previousTitle) else { nextDefaultTurn(#selector(open(_:))); return }
                let graph = try owner.snapshot(deadline: deadline)
                guard let service = try graph.service(), service.value == previousTitle else {
                    throw NativeAccountStateFailure.incompleteGraph
                }
                // Recheck the mounted, settled picker on this default turn before each opening.
                guard graph.nodes.allSatisfy({ $0.role != kAXMenuRole }) else {
                    throw NativeAccountStateFailure.invalidOptions
                }
                popup = service.element
                fixtureWindow = graph.nodes.first?.element
                NotificationCenter.default.addObserver(self, selector: #selector(trackingBegan(_:)),
                    name: NSMenu.didBeginTrackingNotification, object: nil)
                NotificationCenter.default.addObserver(self, selector: #selector(trackingEnded(_:)),
                    name: NSMenu.didEndTrackingNotification, object: nil)
                let poll = Timer(timeInterval: 0.01, target: self, selector: #selector(poll(_:)),
                    userInfo: nil, repeats: true)
                self.timer = poll
                RunLoop.main.add(poll, forMode: .eventTracking)
                RunLoop.main.add(poll, forMode: .default)
                let query = NativeAccountAXQuery(deadline: deadline)
                phase = "popup-press"
                opening = true
                do { try query.perform(kAXPressAction, on: service.element) } // Exactly one opening action.
                catch { query.recordDiagnostic(); complete(.failure(error)) }
                opening = false
                openingReturned = true
                if let result { escapeTimer?.invalidate(); deliver(result) }
                else if selected { nextDefaultTurn(#selector(settle(_:))) }
            } catch { complete(.failure(error)) }
        }

        private func matches(_ menu: NSMenu) -> Bool {
            menu.supermenu == nil && menu.items.map(\.title) == ["Off", "Meguri Sync"]
                && menu.items.allSatisfy { $0.menu === menu }
        }

        @objc private func trackingBegan(_ notification: Notification) {
            guard result == nil || opening, popup != nil, let menu = notification.object as? NSMenu, matches(menu),
                  owner.window.contentViewController === owner.controller,
                  owner.controller.view.window === owner.window else { return }
            // Only concrete menus with this exact pair, during this fixture's opening.
            trackedMenus.append((menu, false))
        }

        @objc private func trackingEnded(_ notification: Notification) {
            guard let menu = notification.object as? NSMenu else { return }
            for index in trackedMenus.indices where trackedMenus[index].menu === menu {
                trackedMenus[index].ended = true
            }
        }

        @objc private func deadlineEscape(_ timer: Timer) {
            if result == nil { complete(.failure(NativeAccountStateFailure.notSettled)) }
            else { cancelMenu() } // Still independent if an earlier read failed before menu publication.
        }

        @objc private func poll(_ timer: Timer) {
            guard result == nil, !polling, !selecting, !selected else { return }
            polling = true
            defer { polling = false }
            phase = "menu-readiness"
            do {
                guard ContinuousClock.now < deadline else { throw NativeAccountStateFailure.notSettled }
                let graph = try owner.snapshot(deadline: deadline, popup: popup)
                guard let service = try graph.service(), let popup, CFEqual(service.element, popup) else {
                    throw NativeAccountStateFailure.incompleteGraph
                }
                let menus = graph.descendants(of: popup).filter { $0.role == kAXMenuRole }
                guard !menus.isEmpty else { return }
                guard menus.count == 1, graph.nodes.filter({ $0.role == kAXMenuRole }).count == 1,
                      let attached = menus.first else {
                    throw NativeAccountStateFailure.invalidOptions
                }
                menu = attached.element
                phase = "menu-options"
                let options = graph.descendants(of: attached.element)
                guard options.count == 2, options.allSatisfy({ $0.role == kAXMenuItemRole && $0.enabled == true }),
                      options.map(\.title) == ["Off", "Meguri Sync"],
                      let target = options.first(where: { $0.title == title }) else {
                    throw NativeAccountStateFailure.invalidOptions
                }
                selecting = true // No nested callback can issue another item press.
                defer { selecting = false }
                let query = NativeAccountAXQuery(deadline: deadline)
                phase = "item-press"
                do { try query.perform(kAXPressAction, on: target.element) }
                catch { query.recordDiagnostic(); throw error }
                guard result == nil else { return }
                selected = true
                nextDefaultTurn(#selector(settle(_:)))
            } catch { complete(.failure(error)) }
        }

        @objc private func settle(_ timer: Timer) {
            guard result == nil, openingReturned, selected else { return }
            // Selection can remount the service; retire the old AX objects once tracking ends.
            if trackedMenus.allSatisfy({ $0.ended }) {
                popup = nil
                menu = nil
            }
            phase = "selection-settle"
            do {
                guard ContinuousClock.now < deadline else { throw NativeAccountStateFailure.notSettled }
                // No transition AX traversal before the model; notifications alone never prove success.
                guard trackedMenus.allSatisfy({ $0.ended }), owner.modelMatches(title) else {
                    nextDefaultTurn(#selector(settle(_:))); return
                }
                let graph = try owner.snapshot(deadline: deadline)
                guard let service = try graph.service(), let fixtureWindow,
                      let window = graph.nodes.first?.element, CFEqual(window, fixtureWindow) else {
                    throw NativeAccountStateFailure.incompleteGraph
                }
                guard service.value == title,
                      graph.nodes.allSatisfy({ $0.role != kAXMenuRole }) else {
                    nextDefaultTurn(#selector(settle(_:))); return
                }
                complete(.success(()))
            } catch { complete(.failure(error)) }
        }

        private func complete(_ result: Result<Void, Error>) {
            guard self.result == nil else { return }
            self.result = result
            timer?.invalidate()
            if !opening { escapeTimer?.invalidate() }
            if case .failure = result {
                if menu == nil, let query = owner.lastQuery, query.attachedMenus.count == 1 {
                    menu = query.attachedMenus[0]
                }
                print("nativeAccountMenu phase=\(phase) menuAttached=\(menu != nil)"
                    + " selected=\(selected) openingReturned=\(openingReturned)"
                    + " trackingBegan=\(trackedMenus.count) trackingEnded=\(trackedMenus.filter { $0.ended }.count)"
                    + " deadlineReached=\(ContinuousClock.now >= deadline)")
                owner.lastQuery?.recordDiagnostic()
                cancelMenu()
            }
            if !opening { deliver(result) }
        }

        private func deliver(_ result: Result<Void, Error>) {
            continuation?.resume(with: result)
            continuation = nil
        }

        private func cancelMenu() {
            guard !cancelling, !cancellationAttempted, let popup, let fixtureWindow else { return }
            cancelling = true
            defer { cancelling = false }
            let query = NativeAccountAXQuery(deadline: .now + .seconds(2))
            do {
                if menu == nil {
                    // Bounded fallback: only the verified popup's immediate, owned menu.
                    try query.requireOwnProcess(popup)
                    let children = try query.elements(popup, kAXChildrenAttribute, optional: true)
                    var menus: [AXUIElement] = []
                    for child in children {
                        try query.requireOwnProcess(child)
                        guard try query.string(child, kAXRoleAttribute) == kAXMenuRole else { continue }
                        let parent = try query.relation(child, kAXParentAttribute)
                        let window = try query.relation(child, kAXWindowAttribute)
                        guard parent.map({ CFEqual($0, popup) }) == true,
                              window.map({ CFEqual($0, fixtureWindow) }) != false else {
                            throw query.fail(.foreignElement)
                        }
                        menus.append(child)
                    }
                    guard menus.count <= 1 else { throw query.fail(.invalidOptions) }
                    menu = menus.first
                }
                if let menu {
                    cancellationAttempted = true
                    try query.perform(kAXCancelAction, on: menu)
                }
            } catch {
                query.recordDiagnostic()
                Issue.record("nativeAccountMenu menu cancellation failed")
            }
            // Never AXCancel a popup: a closed popup may reopen. Escape unpublished AX
            // only through one still-tracking, exact native menu observed in this opening.
            let active = trackedMenus.filter { !$0.ended }
            if active.count == 1, let tracked = active.first?.menu, matches(tracked),
               owner.window.contentViewController === owner.controller,
               owner.controller.view.window === owner.window {
                cancellationAttempted = true
                tracked.cancelTrackingWithoutAnimation()
            }
        }

        func finish() {
            timer?.invalidate(); timer = nil
            escapeTimer?.invalidate(); escapeTimer = nil
            NotificationCenter.default.removeObserver(self)
            if case .success? = result { return }
            cancelMenu()
        }
    }

    @Test func nativeSidebarSearchIdentifiersSurviveRemountWithText() throws {
        let collection = ReviewCollection(configuration: LaunchConfiguration(), navigation: AppNavigation())
        collection.syncPresentation.settingsSearch = "Meguri Sync"
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 700),
            styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let controllers = (0..<2).map { _ in
            NSHostingController(rootView: MacSettingsView(collection: collection, present: { _ in }))
        }
        defer {
            window.contentViewController = nil
            window.close()
            withExtendedLifetime(controllers) {}
        }
        for controller in controllers {
            window.contentViewController = controller
            window.setContentSize(NSSize(width: 900, height: 700))
            let host = controller.view
            window.orderFront(nil)
            window.layoutIfNeeded()
            host.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
            let fields = searchFields(in: host)
            try #require(fields.count == 1)
            let field = try #require(fields.first)
            let fieldVisibleRect = field.visibleRect
            let hasVisibleGeometry = !fieldVisibleRect.isEmpty
            let geometryDiagnostic = "Search field must have visible geometry before AX traversal"
                + " capturedVisibleRect=\(fieldVisibleRect) hasVisibleGeometry=\(hasVisibleGeometry)"
            try #require(hasVisibleGeometry, "\(geometryDiagnostic)")
            try recordSearchGeometryDiagnostic(window: window, field: field, host: host,
                fieldVisibleRect: fieldVisibleRect)
            #expect((field as any NSAccessibilityProtocol).accessibilityIdentifier() == "settings.root.search")
            let cell = try #require(field.cell as? NSSearchFieldCell)
            let searchLabel = try #require(cell.searchButtonCell?.accessibilityLabel())
            try #require(!searchLabel.isEmpty)
            var visited: Set<ObjectIdentifier> = []
            let buttons = try accessibilityButtons(in: field, visited: &visited)
            let matches = buttons.filter {
                accessibilityString(in: $0, selector: #selector(NSAccessibilityProtocol.accessibilityLabel)) == searchLabel
            }
            recordSearchAccessibilityDiagnostic(window: window, field: field, cell: cell,
                matchCount: matches.count, fieldVisibleRect: fieldVisibleRect)
            try #require(matches.count == 1)
            let search = try #require(matches.first)
            #expect(accessibilityString(in: search,
                selector: #selector(NSAccessibilityProtocol.accessibilityIdentifier)) == "settings.root.searchButton")
            let identified = buttons.filter {
                accessibilityString(in: $0,
                    selector: #selector(NSAccessibilityProtocol.accessibilityIdentifier)) == "settings.root.searchButton"
            }
            try #require(identified.count == 1)
            #expect(identified[0] === search)
            #expect(field.stringValue == "Meguri Sync")
            // A remount must identify the new native elements, without relying
            // on a retained field, timer or global window lookup.
            window.contentViewController = nil
        }
    }

    private func searchFields(in view: NSView) -> [NSSearchField] {
        if let field = view as? NSSearchField { return [field] }
        return view.subviews.flatMap { searchFields(in: $0) }
    }

    private func recordSearchGeometryDiagnostic(window: NSWindow, field: NSSearchField,
        host: NSView, fieldVisibleRect: NSRect) throws {
        let maxNodes = 16
        var chain: [NSView] = []
        var identities: Set<ObjectIdentifier> = []
        var current: NSView? = field
        var reachedHost = false
        var repeated = false
        while let view = current, chain.count < maxNodes {
            guard identities.insert(ObjectIdentifier(view)).inserted else {
                repeated = true
                break
            }
            chain.append(view)
            if view === host {
                reachedHost = true
                break
            }
            current = view.superview
        }
        print("settingsSearchGeometry ownedHostReached=\(reachedHost) nodes=\(chain.count)"
            + " maxNodes=\(maxNodes) repeated=\(repeated)"
            + " hostBounds=\(host.bounds) windowContentLayoutRect=\(window.contentLayoutRect)")
        // Validate ownership before recording any ancestor geometry. Never
        // inspect the host's parent or emit metadata from an unowned chain.
        try #require(reachedHost, "Search field ancestor chain must reach this test's hosting view")
        let publicClasses: [(AnyClass, String)] = [
            (NSSearchField.self, "NSSearchField"), (NSTextField.self, "NSTextField"),
            (NSClipView.self, "NSClipView"), (NSScrollView.self, "NSScrollView"),
            (NSStackView.self, "NSStackView"), (NSView.self, "NSView")
        ]
        for (index, view) in chain.enumerated() {
            let identity = view === field ? "field" : view === host ? "ownedHost" : "ancestor"
            let publicClass = view === host ? "NSHostingView"
                : publicClasses.first { type(of: view) == $0.0 }?.1 ?? "other"
            let visibleRect = view === field ? fieldVisibleRect : view.visibleRect
            let visibleIntersection = view.bounds.intersection(visibleRect)
            print("settingsSearchGeometry index=\(index) identity=\(identity) class=\(publicClass)"
                + " frame=\(view.frame) bounds=\(view.bounds) visibleRect=\(visibleRect)"
                + " frameEmpty=\(view.frame.isEmpty) boundsEmpty=\(view.bounds.isEmpty)"
                + " visibleRectEmpty=\(visibleRect.isEmpty)"
                + " visibleIntersection=\(visibleIntersection) visibleIntersectionEmpty=\(visibleIntersection.isEmpty)"
                + " hidden=\(view.isHidden) hiddenBySelfOrAncestor=\(view.isHiddenOrHasHiddenAncestor)")
            if index + 1 < chain.count {
                let parent = chain[index + 1]
                let intersection = view.frame.intersection(parent.bounds)
                print("settingsSearchGeometry index=\(index) parentIndex=\(index + 1)"
                    + " parentBoundsIntersection=\(intersection) parentBoundsIntersectionEmpty=\(intersection.isEmpty)"
                    + " clippedByParentBounds=\(!parent.bounds.contains(view.frame))")
            }
        }
    }

    // Fixed-safe attachment and match evidence only.
    private func recordSearchAccessibilityDiagnostic(window: NSWindow, field: NSSearchField,
        cell: NSSearchFieldCell, matchCount: Int, fieldVisibleRect: NSRect) {
        print("settingsSearchAX windowContentAttached=\(window.contentView != nil)"
            + " windowVisible=\(window.isVisible) windowMiniaturized=\(window.isMiniaturized)"
            + " fieldAttached=\(field.window === window) fieldHidden=\(field.isHidden)"
            + " fieldHiddenBySelfOrAncestor=\(field.isHiddenOrHasHiddenAncestor)"
            + " capturedFieldVisibleRectEmpty=\(fieldVisibleRect.isEmpty)"
            + " cellAttached=\(cell.controlView === field) matches=\(matchCount)")
    }

    // Keep the Objective-C collection intact: typed Swift getter bridging can
    // trap before traversal can inspect a native accessibility child.
    private func accessibilityChildArray(in object: NSObject,
                                         selector: Selector) throws -> NSArray {
        guard let result = accessibilityValue(in: object, selector: selector) else { return NSArray() }
        return try #require(result as? NSArray)
    }

    private func accessibilityString(in object: NSObject, selector: Selector) -> String? {
        accessibilityValue(in: object, selector: selector) as? String
    }

    private func accessibilityValue(in object: NSObject, selector: Selector) -> AnyObject? {
        // A supported modern getter owns its result, including nil or a wrong type.
        if object.responds(to: selector) {
            return object.perform(selector)?.takeUnretainedValue()
        }
        let attribute: NSAccessibility.Attribute
        switch selector {
        case #selector(NSAccessibilityProtocol.accessibilityRole):
            attribute = .role
        case #selector(NSAccessibilityProtocol.accessibilitySubrole):
            attribute = .subrole
        case #selector(NSAccessibilityProtocol.accessibilityLabel):
            attribute = .description
        case #selector(NSAccessibilityProtocol.accessibilityIdentifier):
            attribute = .identifier
        case #selector(NSAccessibilityProtocol.accessibilityChildren):
            attribute = .children
        default:
            return nil
        }
        let legacyGetter = NSSelectorFromString("accessibilityAttributeValue:")
        guard object.responds(to: legacyGetter) else { return nil }
        return object.perform(legacyGetter, with: attribute.rawValue as NSString)?.takeUnretainedValue()
    }

    private func accessibilityButtons(in element: NSObject,
                                      visited: inout Set<ObjectIdentifier>) throws -> [NSObject] {
        guard visited.insert(ObjectIdentifier(element)).inserted else { return [] }
        let role = accessibilityString(in: element, selector: #selector(NSAccessibilityProtocol.accessibilityRole))
        var buttons: [NSObject] = role == NSAccessibility.Role.button.rawValue ? [element] : []
        let children = try accessibilityChildArray(in: element,
            selector: #selector(NSAccessibilityProtocol.accessibilityChildren))
        defer { withExtendedLifetime(children) {} }
        for index in 0..<children.count {
            let child = try #require(children.object(at: index) as? NSObject)
            buttons += try accessibilityButtons(in: child, visited: &visited)
        }
        return buttons
    }
}
#endif
