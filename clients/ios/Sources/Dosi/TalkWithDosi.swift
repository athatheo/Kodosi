import AppIntents

nonisolated struct TalkWithDosi: AppIntent {
    static let title: LocalizedStringResource = "Talk with Dosi"
    static let supportedModes: IntentModes = .foreground
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

    @MainActor static var start: () -> Void = {}

    @MainActor
    func perform() async throws -> some IntentResult {
        Self.start()
        return .result()
    }
}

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
