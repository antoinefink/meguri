#if MEGURI_TEST_HOOKS
import AppModel
import Settings
import SwiftUI

extension TestHooks {
    enum MediaMaintenanceRoutes {
        static func register(in registry: inout RouteRegistry) {
            registry.register("settings/media/report") { _ in .screen { CheckMediaPreview.screen() } }
            registry.register("settings/media/collection") { _ in .screen { CheckMediaPreview.screen(collectionPage: true) } }
        }
    }
}
#endif
