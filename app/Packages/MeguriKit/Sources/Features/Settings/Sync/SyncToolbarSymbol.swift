#if os(macOS)
import AppModel
import DesignSystem
import SwiftUI

/// A live symbol over the Menu's static toolbar image.
struct SyncToolbarSymbol: View {
    let status: SyncMainStatus
    let turning: Bool
    let accented: Bool
    @Binding var turn: SyncTurn?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    // The end task follows changes that arrive while it sleeps.
    @State private var keepTurning = false

    var body: some View {
        ZStack {
            if !reduceMotion && (turn != nil || turning) {
                let shown = turn
                TimelineView(.animation) { context in
                    Image(systemName: SyncSymbol.moving)
                        .rotationEffect(.degrees(shown?.degrees(at: context.date) ?? 0))
                        .transaction { $0.animation = nil }
                }
                .transition(Motion.turningSymbol(reduceMotion: reduceMotion))
            } else {
                Image(systemName: SyncSymbol.glyph(status.symbol))
                    .foregroundStyle(colour)
                    .id(SyncSymbol.glyph(status.symbol))
                    .transition(Motion.syncResult(drawn: status.symbol == SyncSymbol.upToDate, reduceMotion: reduceMotion))
            }
        }
        .imageScale(.large)
        .fontWeight(.medium)
        .animation(Motion.standard.animation(reduceMotion: reduceMotion), value: turn == nil && !turning)
        .animation(Motion.standard.animation(reduceMotion: reduceMotion), value: status.symbol)
        .animation(Motion.lingering.animation(reduceMotion: reduceMotion), value: accented)
        .onChange(of: turning, initial: true) { _, _ in updateTurn() }
        .onChange(of: reduceMotion) { _, _ in updateTurn() }
        .task(id: turn?.end) {
            guard let end = turn?.end else { return }
            let remaining = end.timeIntervalSinceNow
            if remaining > 0 { try? await Task.sleep(for: .seconds(remaining)) }
            guard !Task.isCancelled else { return }
            turn = keepTurning ? SyncTurn(start: .now) : nil
        }
        .accessibilityHidden(true)
        .allowsHitTesting(false)
    }

    private var colour: Color {
        if status.needsYou { return .orange }
        if accented, turn == nil, !turning, status.symbol == SyncSymbol.upToDate { return .accentColor }
        if status.symbol == SyncSymbol.off { return .secondary }
        return .primary
    }

    private func updateTurn() {
        keepTurning = turning && !reduceMotion
        guard !reduceMotion else { turn = nil; return }
        // Use real time for the picture; appClock can be frozen by tests.
        let now = Date.now
        if turning {
            if turn == nil { turn = SyncTurn(start: now) }
            else { turn?.resume(at: now) }
        } else {
            turn?.finish(at: now)
        }
    }
}
#endif
