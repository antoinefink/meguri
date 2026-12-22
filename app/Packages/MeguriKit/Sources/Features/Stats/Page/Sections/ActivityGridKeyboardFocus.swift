#if os(macOS)
import SwiftUI

struct ActivityGridKeyboardFocus: ViewModifier {
    let pinned: Bool
    let request: Int
    @FocusState private var focused: Bool
    @State private var completedRequest: Int

    init(pinned: Bool, request: Int) {
        self.pinned = pinned
        self.request = request
        _completedRequest = State(initialValue: request)
    }

    func body(content: Content) -> some View {
        content
            .focusable(interactions: focused || (pinned && request != completedRequest) ? [.activate, .edit] : .activate)
            .focusEffectDisabled(pinned)
            .focused($focused)
            .task(id: request) {
                guard request != completedRequest else { return }
                if pinned { focused = true }
                completedRequest = request
            }
            .onChange(of: pinned) { _, pinned in
                if !pinned { focused = false }
            }
    }
}
#endif
