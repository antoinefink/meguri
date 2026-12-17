import SwiftUI
import WidgetKit

/// The widget extension. It reads only the App Group file the app writes and never links
/// the core (KTD16). The same medium widget is offered on iPhone, iPad and Mac
/// (`stats/widget-families` F0).
@main
struct MeguriWidgetBundle: WidgetBundle {
    var body: some Widget {
        ActivityHomeWidget()
    }
}
