import KodosiDesign
import SwiftUI

struct NotesSection: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var onDesk = false

    private var notes: MyNotes {
        model.notes
    }

    private var inSheet: Binding<Bool> {
        Binding(
            get: { notes.raised && notes.frame == .fill },
            set: { shown in
                if !shown {
                    notes.lower()
                }
            },
        )
    }

    var body: some View {
        ListGroup {
            Button { notes.raise(sizeClass == .regular ? .desk : .fill) } label: {
                ListRow(String(localized: "My notes"), symbol: "note.text", tint: TileTint.amber) {
                    Disclosure()
                }
            }
            .buttonStyle(ListRowButtonStyle())
            .accessibilityIdentifier("settings.notes")
        }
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
