#if os(macOS)
import Foundation
import Testing
@testable import Meguri

@MainActor @Suite struct MacOpenURLInboxTests {
    @Test func identicalBatchesAdvanceRevisionAndDrainOnceInDeliveryOrder() {
        let inbox = MacOpenURLInbox()
        let batch = [URL(fileURLWithPath: "/synthetic/First.apkg"),
                     URL(fileURLWithPath: "/synthetic/Second.colpkg")]
        inbox.enqueue([])
        #expect(inbox.revision == 0)
        // Deliveries can arrive before the first workspace mounts.
        inbox.enqueue(batch)
        inbox.enqueue(batch)
        #expect(inbox.revision == 2)
        #expect(inbox.drain() == batch + batch)
        #expect(inbox.drain().isEmpty)
        #expect(inbox.revision == 2, "draining is not another delivery")

        // The app-scoped inbox survives a workspace closing and reopening.
        inbox.enqueue(batch)
        #expect(inbox.revision == 3)
        #expect(inbox.drain() == batch)
        #expect(inbox.drain().isEmpty)
    }

    @Test func appBundleDeclaresBothPackageDocumentIdentifiers() throws {
        let info = try #require(Bundle.main.infoDictionary)
        let documents = try #require(info["CFBundleDocumentTypes"] as? [[String: Any]])
        let identifiers = Set(documents.flatMap { $0["LSItemContentTypes"] as? [String] ?? [] })
        #expect(identifiers.isSuperset(of: [
            "net.ankiweb.anki.apkg", "net.ankiweb.anki.colpkg",
            "com.antoinefink.meguri.deck-package", "com.antoinefink.meguri.collection-package"
        ]))
    }
}
#endif
