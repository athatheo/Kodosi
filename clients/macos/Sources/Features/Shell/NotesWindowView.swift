import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct NotesWindowView: View {
    private static let keysHeight: CGFloat = 32

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme

    var body: some View {
        let pinned = deps.settings.notesKeepOnTop
        ZStack {
            NotesGround()
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    Color.clear.titleBarGap()
                    IconButton(
                        title: "Keep on top", symbol: pinned ? .pin.fill : .pin, identifier: "notes.pin", size: 26, active: pinned,
                    ) {
                        deps.settings.notesKeepOnTop.toggle()
                    }
                    .padding(.trailing, 8)
                }
                .frame(height: Self.keysHeight)
                if deps.notes.notebook != nil {
                    NotesView(notes: deps.notes)
                        .onAppear { deps.notes.raise() }
                        .onDisappear { deps.notes.lower() }
                }
            }
            .frame(maxHeight: .infinity, alignment: .top)
            if deps.question == .notes {
                theme.dim
                    .accessibilityHidden(true)
                    .transition(.opacity)
            }
        }
        .ignoresSafeArea()
        .titleBarDrag()
        .frame(minWidth: 360, minHeight: 420)
        .animation(theme.motion.fade, value: deps.question == .notes)
        .onChange(of: pinned, initial: true) { _, pinned in
            guard let window = AppWindow.notes.window else { return }
            window.level = pinned ? .floating : .normal
            guard !window.styleMask.contains(.fullScreen) else { return }
            // AppKit lets a window have a full-screen space of its own or join another one, not both.
            if pinned {
                window.collectionBehavior.remove(.fullScreenPrimary)
                window.collectionBehavior.formUnion([.fullScreenAuxiliary, .moveToActiveSpace])
            } else {
                window.collectionBehavior.subtract([.fullScreenAuxiliary, .moveToActiveSpace])
                window.collectionBehavior.insert(.fullScreenPrimary)
            }
        }
    }
}
