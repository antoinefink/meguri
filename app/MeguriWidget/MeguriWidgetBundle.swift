import SwiftUI
import WidgetKit

/// The widget extension. It reads only the App Group file the app writes and never links
/// the core (KTD16). The streak widget is offered on iPhone and iPad only
/// (`stats/widget-families` F0); the Mac build offers no widget.
@main
struct MeguriWidgetBundle: WidgetBundle {
    var body: some Widget {
        #if os(iOS)
        ActivityHomeWidget()
        #endif
    }
}
