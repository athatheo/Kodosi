import KodosiBridge
import KodosiDesign
import SwiftUI
import UIKit

struct NotesPlace: View {
    @Environment(AppModel.self) private var model

    private var notes: MyNotes {
        model.notes
    }

    var body: some View {
        ZStack {
            NotesGround().ignoresSafeArea()
            if notes.raised {
                NotesHostView(inSheet: false)
            }
        }
        .onAppear { notes.raise() }
        .onDisappear {
            UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
            notes.lower()
        }
    }
}

struct NotesKey: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if model.notes.notebook != nil {
            Button { model.notes.raise() } label: {
                Label("Notes", icon: .notes)
            }
            .buttonStyle(.kodosi(.ghost, size: .small))
            .accessibilityIdentifier("launch.notes")
        }
    }
}

extension View {
    func myNotes(sheet: Bool) -> some View {
        modifier(NotesPresentation(sheet: sheet))
    }
}

private struct NotesPresentation: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let sheet: Bool
    /// A sheet that is up stays up when the sign-in comes back and the app gets its bar.
    @State private var up = false

    private var notes: MyNotes {
        model.notes
    }

    private var inSheet: Binding<Bool> {
        Binding(
            get: { up && notes.raised },
            set: { shown in
                if !shown {
                    notes.lower()
                }
            },
        )
    }

    func body(content: Content) -> some View {
        content
            .sheet(isPresented: inSheet) {
                NotesHostView(inSheet: true)
                    .presentationDetents([.large])
                    .presentationDragIndicator(.visible)
                    .kodosiSheet(fill: theme.colors.surface)
            }
            .onChange(of: notes.raised, initial: true) { _, raised in
                up = raised && sheet
            }
    }
}

private struct NotesHostView: View {
    @Environment(AppModel.self) private var model
    let inSheet: Bool

    var body: some View {
        NotesView(
            notes: model.notes,
            targets: shareTargets,
            onSend: { targetId, payload in await send(payload, to: targetId) },
            onShare: { payload in shareNative(payload) },
            onOpenUrl: { url in UIApplication.shared.open(url) },
        )
    }

    private var shareTargets: [NotesTarget] {
        var list: [NotesTarget] = []
        if model.dosi.state != .unavailable, model.dosi.state != .off, model.dosiConnected, let computer = model.dosiComputer {
            let state = model.dosi.state == .working ? "working" : "idle"
            list.append(NotesTarget(id: "dosi", name: "Dosi", subtitle: computer.name, kind: "dosi", state: state))
        }
        for session in model.sessions.entries where
            session.isOwner && !session.hidden && !session.isDosi &&
            session.canOpen && session.status != .offline &&
            session.agent.isAgent && session.face != nil && session.shownFace == .chat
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
                guard let computer = model.dosiComputer else { return false }
                do {
                    try await model.dosi.send(text, context: DosiContext(), to: computer)
                    return true
                } catch {
                    model.notices.show(error)
                    return false
                }
            }
            model.dosi.ask(about: text)
            if inSheet {
                model.notes.lower()
            }
            model.shareRoute = .dosi
            return true
        }
        let parts = targetId.split(separator: ":", maxSplits: 3, omittingEmptySubsequences: false)
        guard parts.count == 4, parts[0] == "chat" else { return false }
        let sessionId = String(parts[1])
        let expectedIncarnation = String(parts[2])
        let expectedAgent = String(parts[3])
        guard var session = model.sessions.session(sessionId),
              session.isOwner, session.canOpen, session.status != .offline,
              session.incarnationId == expectedIncarnation,
              session.agent.isAgent, session.agent.rawValue == expectedAgent,
              session.shownFace == .chat, session.face != nil
        else { return false }
        if !session.isConnected {
            try? await model.sessions.open(session.id)
            let deadline = ContinuousClock.now + .seconds(8)
            while ContinuousClock.now < deadline, model.sessions.session(session.id)?.isConnected != true {
                do {
                    try await Task.sleep(for: .milliseconds(50))
                } catch {
                    return false
                }
            }
            guard let updated = model.sessions.session(session.id),
                  updated.isOwner,
                  updated.incarnationId == expectedIncarnation,
                  updated.agent.isAgent, updated.agent.rawValue == expectedAgent,
                  updated.shownFace == .chat, updated.face != nil
            else { return false }
            session = updated
        }
        guard session.canControl else { return false }
        let chat = model.sessions.canvas.chat(session.id)
        if immediate {
            return await chat.sendStandalone(text, promptFor: (expectedAgent, expectedIncarnation))
        }
        chat.write(text)
        if inSheet {
            model.notes.lower()
        }
        model.shareRoute = .session(session.id)
        return true
    }

    private func shareNative(_ payload: NotesSharePayload) {
        guard let scene = UIApplication.shared.connectedScenes.first(where: { $0.activationState == .foregroundActive }) as? UIWindowScene,
              let root = scene.windows.first(where: \.isKeyWindow)?.rootViewController
        else { return }
        var presenter = root
        while let presented = presenter.presentedViewController {
            presenter = presented
        }
        let controller = UIActivityViewController(activityItems: [payload.text], applicationActivities: nil)
        if let popover = controller.popoverPresentationController {
            popover.sourceView = presenter.view
            popover.sourceRect = CGRect(x: presenter.view.bounds.midX, y: 80, width: 1, height: 1)
            popover.permittedArrowDirections = .up
        }
        presenter.present(controller, animated: true)
    }
}
