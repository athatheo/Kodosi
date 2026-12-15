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
            targets: NotesTarget.list(
                model.sessions.entries,
                dosiLine: model.dosiConnected ? model.dosiComputer?.name : nil,
                dosiWorking: model.dosi.state == .working,
            ),
            onSend: send,
            onShare: NotesView.share,
            onOpenUrl: { url in UIApplication.shared.open(url) },
        )
    }

    private func send(to targetId: String, text: String, immediate: Bool) async -> Bool {
        if targetId == NotesTarget.dosi {
            guard model.dosiConnected, let computer = model.dosiComputer else { return false }
            if immediate {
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
        guard var session = NotesTarget.session(for: targetId, in: model.sessions.entries) else { return false }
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
            guard let updated = NotesTarget.session(for: targetId, in: model.sessions.entries) else { return false }
            session = updated
        }
        guard session.canControl else { return false }
        let chat = model.sessions.canvas.chat(session.id)
        if immediate {
            return await chat.sendStandalone(text, promptFor: (session.agent.rawValue, session.incarnationId))
        }
        chat.write(text)
        if inSheet {
            model.notes.lower()
        }
        model.shareRoute = .session(session.id)
        return true
    }
}
