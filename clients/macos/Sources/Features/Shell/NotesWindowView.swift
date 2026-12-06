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
                    NotesView(
                        notes: deps.notes,
                        targets: shareTargets,
                        onSend: { targetId, payload in await send(payload, to: targetId) },
                        onShare: { payload in shareNative(payload) },
                        onOpenUrl: { url in deps.openExternalURL(url) },
                    )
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
        .frame(minWidth: 380, minHeight: 460)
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

    private var shareTargets: [NotesTarget] {
        var list: [NotesTarget] = []
        if deps.dosi.state != .unavailable {
            let state = deps.dosi.state == .working ? "working" : "idle"
            list.append(NotesTarget(id: "dosi", name: "Dosi", subtitle: deps.dosiLine, kind: "dosi", state: state))
        }
        for session in deps.listedSessions where !session.isDosi && session.status == .running {
            let parts = [session.program, session.hostName].compactMap { $0?.isEmpty == false ? $0 : nil }
            let subtitle = parts.isEmpty ? session.workingDir : parts.joined(separator: " · ")
            let state = if session.working {
                "working"
            } else if session.needsUser {
                "waiting"
            } else if session.waiting == .done {
                "done"
            } else {
                "idle"
            }
            list.append(NotesTarget(id: session.id, name: session.name, subtitle: subtitle, kind: "session", state: state))
        }
        return list
    }

    private func send(_ payload: NotesSharePayload, to targetId: String) async -> Bool {
        let immediate = payload.immediate == true
        let text = payload.text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return false }
        if targetId == "dosi" {
            if immediate {
                do {
                    try await deps.dosi.send(text, context: deps.dosiContext)
                    return true
                } catch {
                    deps.errorMessage = error.localizedDescription
                    return false
                }
            } else {
                deps.askDosi(about: text)
                deps.showWindow()
                return true
            }
        }
        guard let session = deps.session(targetId) else { return false }
        if deps.workbench.showsChat(session), session.face != nil {
            let chat = deps.canvas.chat(session.id)
            if immediate {
                let target = session.agent.isAgent ? (session.agent.rawValue, session.incarnationId) : nil
                return await chat.sendStandalone(text, promptFor: target)
            }
            chat.write(text)
            deps.workbench.section = .sessions
            deps.workbench.selectSession(session.id)
            deps.showWindow()
            return true
        }
        let safeText = text.replacingOccurrences(of: "\u{1B}", with: "")
        let bracketed = "\u{1B}[200~\(safeText)\u{1B}[201~"
        do {
            try await deps.mutateSession(
                "session.input",
                session: session,
                fields: ["text": .string(bracketed), "enter": .bool(immediate)],
            )
            if !immediate {
                deps.workbench.section = .sessions
                deps.workbench.selectSession(session.id)
                deps.showWindow()
            }
            return true
        } catch {
            deps.errorMessage = error.localizedDescription
            return false
        }
    }

    private func shareNative(_ payload: NotesSharePayload) {
        guard let view = AppWindow.notes.window?.contentView else { return }
        let picker = NSSharingServicePicker(items: [payload.text])
        let anchor = NSRect(x: max(12, view.bounds.maxX - 96), y: max(12, view.bounds.maxY - 64), width: 1, height: 1)
        picker.show(relativeTo: anchor, of: view, preferredEdge: .minY)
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
