import SwiftUI

struct KodosiCommands: Commands {
    let dependencies: AppDependencies

    var body: some Commands {
        CommandGroup(after: .appInfo) {
            Button(dependencies.updater.actionTitle) { dependencies.updater.restart() }
                .disabled(!dependencies.updater.canAct)
        }
        CommandGroup(replacing: .newItem) {
            item("New Session", .newTerminal)
            item("Same Agent", .sameAgent)
            item("Quick Terminal", .quickTerminal)
            item("Resume a Conversation…", .resume)
            item("Go to…", .goTo)
        }
        CommandGroup(replacing: .saveItem) {
            item("Close Session", .close)
        }
        CommandMenu("Session") {
            item("Details", .details)
            item("Share…", .share)
            item("Zoom", .zoom)
            item("Minimize", .minimize)
        }
        CommandGroup(after: .sidebar) {
            item("Show or Hide Sidebar", .sidebar)
            item("Dosi", .dosi)
            item("Stop Dosi", .stopDosi)
            item("Notes", .notes)
        }
        CommandMenu("Navigate") {
            item("Previous Session", .previousTerminal)
            item("Next Session", .nextTerminal)
            item("Session on the Left", .leftTerminal)
            item("Session on the Right", .rightTerminal)
            item("Session Above", .upTerminal)
            item("Session Below", .downTerminal)
        }
        CommandGroup(replacing: .appSettings) {
            item("Settings…", .settings)
        }
    }

    private func item(_ title: LocalizedStringKey, _ action: AppShortcut) -> some View {
        Button(title) { dependencies.perform(action) }
            .keyboardShortcut(dependencies.settings.shortcuts.keys(for: action).first?.keyboardShortcut)
            .disabled(!dependencies.canPerform(action))
    }
}
