import ActivityKit
import AppIntents
import Foundation

nonisolated struct DosiTalkActivity: ActivityAttributes {
    struct ContentState: Codable, Hashable {}

    var started: Date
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
