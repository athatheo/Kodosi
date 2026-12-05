import AppIntents
import KodosiMobileCore

nonisolated struct KodosiShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: TalkWithDosi(),
            phrases: [
                "Talk with \(.applicationName)",
                "Talk with Dosi in \(.applicationName)",
                "Talk to Dosi in \(.applicationName)",
                "Start a talk in \(.applicationName)",
            ],
            shortTitle: "Talk with Dosi",
            systemImageName: "waveform",
        )
    }
}
