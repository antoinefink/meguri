#if os(macOS)
import SwiftUI

/// Gives the keyboard back to the page around a grid whose day closed.
public struct ActivityGridFocusRelease {
    private let action: @MainActor () -> Void

    public init(_ action: @escaping @MainActor () -> Void) { self.action = action }

    @MainActor func callAsFunction() { action() }
}

extension EnvironmentValues {
    @Entry public var activityGridFocusRelease: ActivityGridFocusRelease?
}

/// Editing focus works with the Mac's default keyboard navigation setting.
public struct ActivityGridKeyboardFocus: ViewModifier {
    private let pinned: Bool
    @FocusState private var focused: Bool
    @Environment(\.activityGridFocusRelease) private var releaseFocus

    public init(pinned: Bool) { self.pinned = pinned }

    public func body(content: Content) -> some View {
        content
            // Keep the first click available to the day's tap gesture.
            .focusable(interactions: pinned || focused ? [.activate, .edit] : .activate)
            .focused($focused)
            .onChange(of: pinned) { _, pinned in
                if pinned {
                    focused = true
                } else if focused {
                    focused = false
                    releaseFocus?()
                }
            }
    }
}
#endif
