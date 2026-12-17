#if MEGURI_TEST_HOOKS
@_spi(MeguriTestHooks) import AppModel
import CoreBridge
import Foundation
import Home
import Stats
import SwiftUI

extension TestHooks {
    /// The deck naming form (N20.3) as its sheet shows it, over the sample
    /// deck tree and no collection: New Subdeck of Spanish, and Rename of
    /// Languages, whose two subdecks give the footer.
    enum DeckNameRoutes {
        /// `StatsSampleService.decks`' ids: Languages, and its subdeck Spanish.
        private static let languages: Int64 = 1_700_000_000_101
        private static let spanish: Int64 = 1_700_000_000_103

        static func register(in registry: inout RouteRegistry) {
            registry.register("home/deck-name/subdeck") { context in
                .sheet { DeckNameFormPreview(configuration: context.configuration, action: .subdeck(spanish)) }
            }
            registry.register("home/deck-name/rename") { context in
                .sheet { DeckNameFormPreview(configuration: context.configuration, action: .rename(languages)) }
            }
        }
    }

    struct DeckNameFormPreview: View {
        let action: DeckActionsModel.Action
        @State private var collection: ReviewCollection
        @State private var presented = false

        init(configuration input: LaunchConfiguration, action: DeckActionsModel.Action) {
            var configuration = input
            configuration.initialPresentation = nil
            configuration.homeSnapshotFile = nil
            configuration.deviceDefaults = nil
            configuration.clock = .fixed(Date(timeIntervalSince1970: 1_894_701_600))
            // An isolated nonexistent directory; never the real app's collection.
            configuration.collectionLocation = .init(directory: FileManager.default.temporaryDirectory
                .appending(path: "MeguriDeckName-\(UUID().uuidString)", directoryHint: .isDirectory))
            let collection = ReviewCollection(configuration: configuration, navigation: AppNavigation())
            collection.configureNavigationFixture(generation: 1, tree: {
                CountedDeckTree(generation: 1, nextChangeAt: Int64.max, nodes: StatsSampleService.decks)
            }, select: { _ in 1 }, deckEmpty: { _ in false },
               browse: BrowseModel(backend: SampleBrowseBackend(), store: BrowseDeviceStore(defaults: nil)),
               noteTypes: NoteTypesModel(backend: SampleNoteTypesBackend()))
            self.action = action
            _collection = State(initialValue: collection)
        }

        var body: some View {
            // The form shows once presented, so its own task places the cursor
            // after the name it opens with (D19.3).
            Group {
                if presented { DeckNameForm(model: collection.deckActions) } else { ProgressView() }
            }
            .task {
                // The form reads the tree when it opens: wait for the fixture's read.
                while collection.decks.isEmpty, !Task.isCancelled { try? await Task.sleep(for: .milliseconds(50)) }
                collection.deckActions.present(action)
                presented = true
            }
        }
    }
}
#endif
