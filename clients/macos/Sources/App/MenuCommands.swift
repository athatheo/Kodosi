import KodosiDesign
import SwiftUI

struct KodosiCommands: Commands {
    let dependencies: AppDependencies

    var body: some Commands {
        CommandGroup(after: .appInfo) {
            Button(dependencies.updater.actionTitle) { dependencies.updater.restart() }
                .disabled(!dependencies.updater.canAct)
        }
        CommandGroup(replacing: .newItem) {
            items([.newTerminal, .sameAgent, .quickTerminal, .resume, .newProject], [.goTo])
        }
        CommandGroup(replacing: .saveItem) {
            items([.close])
        }
        CommandMenu("Session") {
            items([.details, .share, .zoom, .minimize], [.findInChat, .recordMeeting])
        }
        CommandGroup(after: .sidebar) {
            items([.sidebar, .dosi, .stopDosi, .notes, .machines, .friends], [.canvas, .canvasFiles, .canvasBrowser],
                  [.face, .layout])
        }
        CommandMenu("Navigate") {
            items([.previousTerminal, .nextTerminal, .leftTerminal, .rightTerminal, .upTerminal, .downTerminal])
        }
        CommandGroup(before: .windowList) {
            Button("Open Notes") { dependencies.openNotes() }
                .disabled(dependencies.notes.notebook == nil)
        }
        CommandGroup(replacing: .appSettings) {
            items([.settings])
        }
    }

    /// The commands of one menu. Each list after the first starts below a divider.
    private func items(_ groups: [AppShortcut]...) -> some View {
        ForEach(groups.indices, id: \.self) { index in
            if index > 0 {
                Divider()
            }
            ForEach(groups[index].filter(dependencies.showsShortcut)) { action in
                Button(action.menuTitle) { dependencies.perform(action) }
                    .keyboardShortcut(dependencies.settings.shortcuts.keys(for: action).first?.keyboardShortcut)
                    .disabled(!dependencies.canPerform(action))
            }
        }
    }
}
