import KodosiApp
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

struct NotesHostView: View {
    @Environment(AppModel.self) private var model
    @State private var starting: NewSession?
    let inSheet: Bool

    var body: some View {
        NotesView(
            notes: model.notes,
            openChat: openChat,
            onNewSession: startChat,
            onShare: NotesView.share,
            onOpenUrl: { url in UIApplication.shared.open(url) },
        )
        .showsContentReports()
        .sheet(item: $starting) { draft in
            NewSessionSheet(draft: draft) { _ in }
        }
        .onChange(of: model.account.userId) { starting = nil }
    }

    private var startChat: (@MainActor () -> Void)? {
        guard model.account.isReady else { return nil }
        return {
            guard model.account.isReady, model.notes.raised, starting == nil else { return }
            starting = NewSession(model, chatOnly: true)
        }
    }

    private func openChat(of session: String?) -> Bool {
        guard model.account.isReady, model.notes.raised, session.map({ model.sessions.session($0) != nil }) ?? model.dosi.status.on else { return false }
        if inSheet { model.notes.lower() }
        model.asked = .place(session.map { .session($0) } ?? .dosi)
        return true
    }
}
