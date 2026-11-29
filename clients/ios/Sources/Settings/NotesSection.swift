import KodosiDesign
import SwiftUI

/// The way to My notes on a wide screen. A narrow bar lists My notes with its places.
struct NotesSection: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        ListGroup {
            Button { model.notes.raise(.desk) } label: {
                ListRow(String(localized: "My notes"), symbol: "note.text", tint: TileTint.amber) {
                    Disclosure()
                }
            }
            .buttonStyle(ListRowButtonStyle())
            .accessibilityIdentifier("settings.notes")
        }
    }
}

/// My notes as a place of the bar. The page comes up when the person enters the place and goes down when they leave.
struct NotesPlace: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme

    private var notes: MyNotes {
        model.notes
    }

    var body: some View {
        ZStack {
            theme.colors.lifted.ignoresSafeArea()
            if notes.inSight, notes.frame == .fill {
                NotesView(notes: notes)
            }
        }
        .onAppear { notes.raise(.fill) }
        .onDisappear { notes.lower() }
    }
}

extension View {
    /// Shows My notes over the app when the person raises them: a page on its desk, or a sheet where `sheet` is true.
    /// The notes that are a place of the bar need no sheet.
    func myNotes(sheet: Bool) -> some View {
        modifier(NotesPresentation(sheet: sheet))
    }
}

private struct NotesPresentation: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @State private var onDesk = false
    let sheet: Bool

    private var notes: MyNotes {
        model.notes
    }

    private var inSheet: Binding<Bool> {
        Binding(
            get: { sheet && notes.raised && notes.frame == .fill },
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
            .fullScreenCover(isPresented: $onDesk, onDismiss: { notes.lower() }) {
                NotesDesk(notes: notes).presentationBackground(.clear)
            }
            // The page rises and falls by itself, so the cover comes and goes without its own motion.
            .onChange(of: notes.inSight && notes.frame == .desk, initial: true) { _, shown in
                withTransaction(\.disablesAnimations, true) { onDesk = shown }
            }
    }
}
