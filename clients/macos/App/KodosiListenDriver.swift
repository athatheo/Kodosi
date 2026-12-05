import Foundation
import KodosiDesktopCore
import KodosiListen

@MainActor
private final class KodosiListenHandle: CallListenSessionHandle {
    private let session: ListenSession

    init(_ session: ListenSession) {
        self.session = session
    }

    func stop() async {
        await session.stop()
    }
}

nonisolated struct KodosiListenDriver: CallListenDriver {
    @MainActor func apps() -> [CallListenSource] {
        CallSources.apps().map(Self.wrap)
    }

    func modelSize(for language: Locale.Language) -> Int64 {
        ListenModels.size(for: language)
    }

    func modelsReady(in folder: URL, language: Locale.Language) async -> Bool {
        await ListenModels.ready(in: folder, language: language)
    }

    func downloadModels(in folder: URL, language: Locale.Language, progress: @escaping @Sendable (Double) -> Void) async throws {
        try await ListenModels.download(in: folder, language: language, progress: progress)
    }

    func loadModels(in folder: URL, language: Locale.Language, progress: @escaping @Sendable (Double) -> Void) async throws -> any Sendable {
        do {
            return try await ListenModels.load(in: folder, language: language, progress: progress)
        } catch {
            throw Self.wrap(error)
        }
    }

    func allowMicrophone() async throws {
        do {
            try await ListenSession.allowMicrophone()
        } catch {
            throw Self.wrap(error)
        }
    }

    @MainActor func start(
        _ source: CallListenSource,
        language: Locale.Language,
        models: any Sendable,
        onEvent: @escaping @Sendable (CallListenEvent) -> Void,
    ) async throws -> any CallListenSessionHandle {
        guard let loaded = models as? ListenModels else {
            throw CallListenFailure.noMicrophone
        }
        do {
            let session = try await ListenSession.start(Self.unwrap(source), language: language, models: loaded) { event in
                onEvent(Self.wrap(event))
            }
            return KodosiListenHandle(session)
        } catch {
            throw Self.wrap(error)
        }
    }

    private static func wrap(_ source: ListenSource) -> CallListenSource {
        let kind: CallListenSource.Kind = switch source.kind {
        case let .app(bundleID): .app(bundleID: bundleID)
        case .everything: .everything
        case .room: .room
        }
        return CallListenSource(kind: kind, name: source.name, bundle: source.bundle, playing: source.playing)
    }

    private static func unwrap(_ source: CallListenSource) -> ListenSource {
        let kind: ListenSource.Kind = switch source.kind {
        case let .app(bundleID): .app(bundleID: bundleID)
        case .everything: .everything
        case .room: .room
        }
        return ListenSource(kind: kind, name: source.name, bundle: source.bundle, playing: source.playing)
    }

    private static func wrap(_ side: ListenSide) -> CallListenSide {
        switch side {
        case .you: .you
        case .others: .others
        }
    }

    private static func wrap(_ event: ListenEvent) -> CallListenEvent {
        switch event {
        case let .heard(side, words, until):
            .heard(
                side: wrap(side),
                words: words.map { CallListenWord(text: $0.text, start: $0.start, end: $0.end, speaker: $0.speaker) },
                until: until,
            )
        case let .level(side, level):
            .level(side: wrap(side), level: level)
        case let .silent(side):
            .silent(side: wrap(side))
        case let .ended(error):
            .ended(error.map(wrap))
        }
    }

    private static func wrap(_ error: any Error) -> any Error {
        guard let failure = error as? ListenFailure else { return error }
        return switch failure {
        case .microphoneDenied: CallListenFailure.microphoneDenied
        case .noMicrophone: CallListenFailure.noMicrophone
        case let .noSound(status): CallListenFailure.noSound(status)
        case .languageUnsupported: CallListenFailure.languageUnsupported
        }
    }
}
