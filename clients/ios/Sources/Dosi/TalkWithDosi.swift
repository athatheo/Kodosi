import AppIntents

public nonisolated struct TalkWithDosi: AppIntent {
    public static let title: LocalizedStringResource = "Talk with Dosi"
    public static let supportedModes: IntentModes = .foreground
    public static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

    @MainActor static var start: () -> Void = {}

    public init() {}

    @MainActor
    public func perform() async throws -> some IntentResult {
        Self.start()
        return .result()
    }
}
