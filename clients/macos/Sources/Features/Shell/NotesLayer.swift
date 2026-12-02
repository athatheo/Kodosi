import AppKit
import KodosiDesign
import SwiftUI

struct NotesLayer: View {
    @Environment(AppDependencies.self) private var deps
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
