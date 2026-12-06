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
        .onDisappear { notes.lower() }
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
            onSend: { targetId, payload in send(payload, to: targetId) },
            onShare: { payload in shareNative(payload) },
            onOpenUrl: { url in UIApplication.shared.open(url) },
        )
    }

    private var shareTargets: [NotesTarget] {
        var list: [NotesTarget] = []
        if model.dosi.state != .unavailable {
            let state = model.dosi.state == .working ? "working" : "idle"
            list.append(NotesTarget(id: "dosi", name: "Dosi", subtitle: nil, kind: "dosi", state: state))
        }
        for session in model.sessions.entries where !session.hidden && !session.isDosi && session.status == .running {
            let parts = [session.program, session.hostName].compactMap { $0?.isEmpty == false ? $0 : nil }
            let subtitle = parts.isEmpty ? session.workingDir : parts.joined(separator: " · ")
            let state: String = if session.working {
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
                Task {
                    do {
                        try await model.dosi.send(payload.text, context: DosiContext())
                    } catch {
                        model.notices.show(error)
                    }
                }
            } else {
                model.dosi.ask(about: payload.text)
                if inSheet {
                    model.notes.lower()
                }
            }
            return
        }
        guard let session = model.sessions.session(targetId) else { return }
        if session.shownFace == .chat, session.face != nil {
            let chat = model.sessions.canvas.chat(session.id)
            chat.write(payload.text)
            if immediate {
                chat.submit()
            } else if inSheet {
                model.notes.lower()
            }
            return
        }
        Task {
            do {
                try await model.sessions.mutate(
                    "session.input",
                    session: session,
                    fields: ["text": .string(payload.text), "enter": .bool(immediate)],
                )
                if !immediate, inSheet {
                    model.notes.lower()
                }
            } catch {
                model.notices.show(error)
            }
        }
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
