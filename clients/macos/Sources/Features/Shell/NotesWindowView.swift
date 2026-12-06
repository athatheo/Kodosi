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
                    NotesView(
                        notes: deps.notes,
                        targets: shareTargets,
                        onSend: { targetId, payload in send(payload, to: targetId) },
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

    private func send(_ payload: NotesSharePayload, to targetId: String) {
        let immediate = payload.immediate == true
        if targetId == "dosi" {
            if immediate {
                deps.sendToDosi(payload.text)
            } else {
                deps.askDosi(about: payload.text)
                deps.showWindow()
            }
            return
        }
        guard let session = deps.session(targetId) else { return }
        if deps.workbench.showsChat(session), session.face != nil {
            let chat = deps.canvas.chat(session.id)
            chat.write(payload.text)
            if immediate {
                chat.submit()
            } else {
                deps.workbench.section = .sessions
                deps.workbench.selectSession(session.id)
                deps.showWindow()
            }
            return
        }
        Task {
            do {
                try await deps.mutateSession(
                    "session.input",
                    session: session,
                    fields: ["text": .string(payload.text), "enter": .bool(immediate)],
                )
                if !immediate {
                    deps.workbench.section = .sessions
                    deps.workbench.selectSession(session.id)
                    deps.showWindow()
                }
            } catch {
                deps.errorMessage = error.localizedDescription
            }
        }
    }

    private func shareNative(_ payload: NotesSharePayload) {
        guard let view = AppWindow.notes.window?.contentView else { return }
        let picker = NSSharingServicePicker(items: [payload.text])
        let anchor = NSRect(x: max(12, view.bounds.maxX - 96), y: max(12, view.bounds.maxY - 64), width: 1, height: 1)
        picker.show(relativeTo: anchor, of: view, preferredEdge: .minY)
    }
}
