import KodosiDesign
import SwiftUI

struct NotesPlace: View {
    @Environment(AppModel.self) private var model

    private var notes: MyNotes {
        model.notes
    }

    var body: some View {
        ZStack {
            NotesGround().ignoresSafeArea()
            if notes.raised {
                NotesView(notes: notes)
            }
        }
        .onAppear { notes.raise() }
        .onDisappear { notes.lower() }
    }
}

/// Opens My notes where the app shows no bar: while nobody is signed in on a phone that kept a notebook.
struct NotesKey: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if model.notes.notebook != nil {
            Button { model.notes.raise() } label: {
                Label("My notes", icon: .notes)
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
    /// A sheet that is up stays up when the app gets a bar with a key for My notes, as it does when the sign-in
    /// comes back while the person writes.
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
                NotesView(notes: notes)
                    .presentationDetents([.large])
                    .presentationDragIndicator(.visible)
                    .kodosiSheet(fill: theme.colors.lifted)
            }
            .onChange(of: notes.raised, initial: true) { _, raised in
                up = raised && sheet
            }
    }
}
