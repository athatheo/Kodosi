import KodosiBridge
import SwiftUI

extension View {
    /// Asks before a session ends. One whose computer is away can also hide until it is back.
    func asksToClose(_ session: RuntimeSession, _ asking: Binding<Bool>, canvas: CanvasStore, close: @escaping () -> Void) -> some View {
        confirmationDialog("Close \(session.name)?", isPresented: asking.when(!session.hostOffline), titleVisibility: .visible) {
            Button("Close", role: .destructive) {
                canvas.flushCodeDrafts()
                close()
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            let stop = String(localized: "Its programs stop.")
            let draft = canvas.hasCodeDraft(in: session.id)
            let note = String(localized: "After closing, reopen Code in the same folder within 30 days to recover your draft.")
            Text(verbatim: draft ? stop + " " + note : stop)
        }
        .offlineChoice(asking.when(session.hostOffline), for: [session.id])
    }

    func offlineChoice(_ shown: Binding<Bool>, for ids: [String]) -> some View {
        modifier(OfflineChoice(shown: shown, ids: ids))
    }
}

private struct OfflineChoice: ViewModifier {
    @Environment(AppDependencies.self) private var deps
    @Binding var shown: Bool
    let ids: [String]

    func body(content: Content) -> some View {
        let sessions = shown ? deps.sessions.sessions(ids) : []
        content.confirmationDialog("\(sessions.first?.hostLabel ?? "") is offline", isPresented: $shown, titleVisibility: .visible) {
            Button("Hide until it's back") { sessions.forEach(deps.sessions.hide) }
                .keyboardShortcut(.defaultAction)
            Button("Close forever", role: .destructive) {
                deps.canvas.flushCodeDrafts()
                deps.close(sessions)
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            if sessions.contains(where: { deps.canvas.hasCodeDraft(in: $0.id) }) {
                Text("After closing, reopen Code in the same folder within 30 days to recover your draft.")
            }
        }
    }
}

private extension Binding<Bool> {
    func when(_ holds: Bool) -> Binding<Bool> {
        Binding(get: { wrappedValue && holds }, set: { if holds { wrappedValue = $0 } })
    }
}
