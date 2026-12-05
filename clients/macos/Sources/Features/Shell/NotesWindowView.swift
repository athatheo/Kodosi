import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct NotesWindowView: View {
    private static let keysHeight: CGFloat = 32
    private static let windowButtonsWidth: CGFloat = 78

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.appearsActive) private var appearsActive
    @State private var pinWidth: CGFloat = 0

    var body: some View {
        let pinned = deps.settings.notesKeepOnTop
        ZStack {
            NotesGround()
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    Color.clear.titleBarGap()
                    NotesPin(pinned: pinned) { deps.settings.notesKeepOnTop.toggle() }
                        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { pinWidth = $0 }
                        .padding(.trailing, 8)
                }
                .frame(height: Self.keysHeight)
                .overlay {
                    Text("Notes")
                        .appTextStyle(.subhead)
                        .foregroundStyle(appearsActive ? theme.colors.ink : theme.colors.inkFaint)
                        .lineLimit(1)
                        .padding(.horizontal, max(Self.windowButtonsWidth, pinWidth + 16))
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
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
        .kodosiPopoverLayer()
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

private struct NotesPin: View {
    @Environment(\.theme) private var theme
    let pinned: Bool
    let toggle: () -> Void

    var body: some View {
        ZStack(alignment: .trailing) {
            if pinned {
                Button(action: toggle) {
                    Label("On top", icon: .pin.fill).labelStyle(.titleAndIcon)
                }
                .buttonStyle(.kodosi(.tinted, size: .small))
                .tip("Keep on top")
                .accessibilityLabel(Text("Keep on top"))
                .accessibilityAddTraits([.isToggle, .isSelected])
                .accessibilityIdentifier("notes.pin")
                .transition(.opacity)
            } else {
                IconButton(title: "Keep on top", symbol: .pin, identifier: "notes.pin", action: toggle)
                    .accessibilityAddTraits(.isToggle)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: pinned)
    }
}
