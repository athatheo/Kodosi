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
        if deps.canAskDosi {
            let state = deps.dosi.state == .working ? "working" : "idle"
            list.append(NotesTarget(id: "dosi", name: "Dosi", subtitle: deps.dosiLine, kind: "dosi", state: state))
        }
        for session in deps.listedSessions where
            session.canControl && session.isOwner && !session.hidden && !session.isDosi &&
            session.agent.isAgent && session.face != nil && deps.workbench.showsChat(session)
        {
            let parts = [session.agent.label, session.hostLabel].filter { !$0.isEmpty }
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
            let token = "chat:\(session.id):\(session.incarnationId):\(session.agent.rawValue)"
            list.append(NotesTarget(id: token, name: session.name, subtitle: subtitle, kind: "session", state: state))
        }
        return list
    }

    private func send(_ payload: NotesSharePayload, to targetId: String) async -> Bool {
        let immediate = payload.immediate == true
        let text = payload.text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return false }
        if targetId == "dosi" {
            if immediate {
                guard deps.canAskDosi else { return false }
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
        let parts = targetId.split(separator: ":", maxSplits: 3, omittingEmptySubsequences: false)
        guard parts.count == 4, parts[0] == "chat" else { return false }
        let sessionId = String(parts[1])
        let expectedIncarnation = String(parts[2])
        let expectedAgent = String(parts[3])
        guard let session = deps.session(sessionId),
              session.canControl, session.isOwner,
              session.incarnationId == expectedIncarnation,
              session.agent.isAgent, session.agent.rawValue == expectedAgent,
              deps.workbench.showsChat(session), session.face != nil
        else { return false }
        let chat = deps.canvas.chat(session.id)
        if immediate {
            return await chat.sendStandalone(text, promptFor: (expectedAgent, expectedIncarnation))
        }
        guard deps.activateSession(session.id, inProject: session.projectId) else { return false }
        chat.write(text)
        deps.showWindow()
        return true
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
