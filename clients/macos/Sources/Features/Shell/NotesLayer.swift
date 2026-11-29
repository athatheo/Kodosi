import AppKit
import KodosiDesign
import SwiftUI

/// The page of My notes over the whole window. The page draws its own sheet, with its tabs beside
/// it, so it lies in no sheet of the app.
struct NotesLayer: View {
    @Environment(AppDependencies.self) private var deps
    /// A sheet or Go to comes over the window, and the page gives way to it.
    let yields: Bool
    @State private var monitor: Any?

    var body: some View {
        let notes = deps.notes
        ZStack {
            if notes.inSight {
                // A second view of the page while the first one leaves would attach its `WebPage` twice.
                NotesDesk(notes: notes).transition(.identity)
            }
        }
        .ignoresSafeArea()
        .onChange(of: yields) { _, yields in
            if yields {
                notes.lower()
            }
        }
        .onChange(of: notes.raised, initial: true) { _, raised in
            if raised {
                watchEscape()
            } else {
                stopWatching()
            }
        }
        .onDisappear(perform: stopWatching)
    }

    /// While the page has the keyboard, Escape is its own: it first closes the page's menu, or ends
    /// the writing of a character that takes several keys.
    private func watchEscape() {
        guard monitor == nil else { return }
        let notes = deps.notes
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard event.keyCode == 53, !KodosiPopoverState.shown, !event.goesToSheetOrAlert, !notes.hears(event) else { return event }
            notes.lower()
            return nil
        }
    }

    private func stopWatching() {
        if let monitor {
            NSEvent.removeMonitor(monitor)
        }
        monitor = nil
    }
}
