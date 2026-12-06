import ActivityKit
import AppIntents
import Foundation

nonisolated struct DosiTalkActivity: ActivityAttributes {
    struct ContentState: Codable, Hashable {}

    var started: Date
}

public nonisolated struct TalkWithDosi: LiveActivityIntent {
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

nonisolated struct EndDosiTalk: LiveActivityIntent {
    static let title: LocalizedStringResource = "Stop talking"
    static let isDiscoverable = false

    @MainActor static var end: @MainActor () async -> Void = {}

    @MainActor
    func perform() async throws -> some IntentResult {
        await Self.end()
        return .result()
    }
}
