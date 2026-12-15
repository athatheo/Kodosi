import Foundation

public nonisolated struct CallListenSource: Identifiable, Hashable, Sendable {
    public enum Kind: Hashable, Sendable {
        case app(bundleID: String)
        case everything
        case room
    }

    public let kind: Kind
    public let name: String
    public let bundle: URL?
    public let playing: Bool

    public var id: Kind {
        kind
    }

    public init(kind: Kind, name: String, bundle: URL?, playing: Bool) {
        self.kind = kind
        self.name = name
        self.bundle = bundle
        self.playing = playing
    }

    public static let everything = CallListenSource(kind: .everything, name: "", bundle: nil, playing: false)
    public static let room = CallListenSource(kind: .room, name: "", bundle: nil, playing: false)

    static func named(_ name: String, in apps: [CallListenSource]) -> CallListenSource? {
        switch name.lowercased() {
        case "room": return .room
        case "all": return .everything
        default:
            let matching = apps.filter { app in
                if case let .app(id) = app.kind, id == name { return true }
                return app.name.caseInsensitiveCompare(name) == .orderedSame
            }
            return matching.count == 1 ? matching.first : nil
        }
    }
}

public nonisolated enum CallListenSide: String, Sendable {
    case you, others
}

public nonisolated struct CallListenWord: Sendable, Equatable {
    public var text: String
    public var start: Double
    public var end: Double
    public var speaker: Int?

    public init(text: String, start: Double, end: Double, speaker: Int? = nil) {
        self.text = text
        self.start = start
        self.end = end
        self.speaker = speaker
    }
}

public nonisolated enum CallListenEvent: Sendable {
    case heard(side: CallListenSide, words: [CallListenWord], until: Double)
    case level(side: CallListenSide, level: Double)
    case silent(side: CallListenSide)
    case ended(any Error?)
}

public nonisolated enum CallListenFailure: Error, Sendable {
    case microphoneDenied
    case noMicrophone
    case noSound(OSStatus)
    case languageUnsupported
}

@MainActor
public protocol CallListenSessionHandle: AnyObject {
    func stop() async
}

public nonisolated protocol CallListenDriver: Sendable {
    @MainActor func apps() -> [CallListenSource]
    func modelSize(for language: Locale.Language) -> Int64
    func modelsReady(in folder: URL, language: Locale.Language) async -> Bool
    func loadModels(in folder: URL, language: Locale.Language, progress: @escaping @Sendable (Double) -> Void) async throws -> any Sendable
    func allowMicrophone() async throws
    @MainActor func start(
        _ source: CallListenSource,
        language: Locale.Language,
        models: any Sendable,
        onEvent: @escaping @Sendable (CallListenEvent) -> Void,
    ) async throws -> any CallListenSessionHandle
}

nonisolated struct NoopListenDriver: CallListenDriver {
    @MainActor func apps() -> [CallListenSource] {
        []
    }

    func modelSize(for _: Locale.Language) -> Int64 {
        0
    }

    func modelsReady(in _: URL, language _: Locale.Language) async -> Bool {
        false
    }

    func loadModels(in _: URL, language _: Locale.Language, progress _: @escaping @Sendable (Double) -> Void) async throws -> any Sendable {
        0
    }

    func allowMicrophone() async throws {
        throw CallListenFailure.noMicrophone
    }

    @MainActor func start(
        _: CallListenSource,
        language _: Locale.Language,
        models _: any Sendable,
        onEvent _: @escaping @Sendable (CallListenEvent) -> Void,
    ) async throws -> any CallListenSessionHandle {
        throw CallListenFailure.noMicrophone
    }
}
