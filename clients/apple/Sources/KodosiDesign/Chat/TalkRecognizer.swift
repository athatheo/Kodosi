import AVFoundation
import KodosiBridge
import Speech

@MainActor
public final class TalkRecognizer {
    public enum Failure: Error {
        case unsupported
    }

    private struct Transcription {
        let module: any SpeechModule
        let results: AsyncThrowingStream<TalkResult, any Error>
        let hints: AnalysisContext?
    }

    public let format: AVAudioFormat
    private let analyzer: SpeechAnalyzer
    private let results: AsyncThrowingStream<TalkResult, any Error>
    private let input: AsyncStream<AnalyzerInput>
    private nonisolated let feed: AsyncStream<AnalyzerInput>.Continuation
    private var reading: Task<Void, Never>?
    private var stopped = false

    /// About ten seconds of the microphone's sound.
    private static let mostUnheard = 100

    private init(analyzer: SpeechAnalyzer, format: AVAudioFormat, results: AsyncThrowingStream<TalkResult, any Error>) {
        self.analyzer = analyzer
        self.format = format
        self.results = results
        (input, feed) = AsyncStream<AnalyzerInput>.makeStream(bufferingPolicy: .bufferingNewest(Self.mostUnheard))
    }

    @concurrent
    public static func prepare(languages: [String], names: [String]) async throws -> TalkRecognizer {
        let transcription = try await transcription(languages: languages, names: names)
        guard await AssetInventory.status(forModules: [transcription.module]) != .unsupported else {
            throw Failure.unsupported
        }
        if let installation = try await AssetInventory.assetInstallationRequest(supporting: [transcription.module]) {
            try await installation.downloadAndInstall()
        }
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcription.module]) else {
            throw Failure.unsupported
        }
        let analyzer = SpeechAnalyzer(
            modules: [transcription.module], options: .init(priority: .userInitiated, modelRetention: .lingering),
        )
        if let hints = transcription.hints {
            try await analyzer.setContext(hints)
        }
        try await analyzer.prepareToAnalyze(in: format)
        try Task.checkCancellation()
        return await MainActor.run {
            TalkRecognizer(analyzer: analyzer, format: format, results: transcription.results)
        }
    }

    public func start(
        heard: @escaping @MainActor (TalkResult) -> Void,
        ended: @escaping @MainActor (any Error?) -> Void,
    ) async throws {
        try await analyzer.start(inputSequence: input)
        guard !stopped else { throw CancellationError() }
        reading = Task {
            var failure: any Error?
            do {
                for try await words in results where !stopped {
                    heard(words)
                }
            } catch {
                failure = error
            }
            if !stopped {
                ended(failure)
            }
        }
    }

    public nonisolated func hear(_ buffer: AVAudioPCMBuffer) {
        feed.yield(AnalyzerInput(buffer: buffer))
    }

    public func settle() async {
        try? await analyzer.finalize(through: nil)
    }

    public func stop() async {
        stopped = true
        feed.finish()
        reading?.cancel()
        await analyzer.cancelAndFinishNow()
    }

    @concurrent
    public static func available(languages: [String]) async -> Bool {
        guard let chosen = await Transcriber.chosen(among: languages) else { return false }
        let module = chosen.module
        guard await AssetInventory.status(forModules: [module]) != .unsupported else { return false }
        guard await chosen.installed else { return true }
        return await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [module]) != nil
    }

    @concurrent
    private static func transcription(languages: [String], names: [String]) async throws -> Transcription {
        switch await Transcriber.chosen(among: languages) {
        case let .speech(locale)?:
            let transcriber = SpeechTranscriber(locale: locale, preset: .progressiveTranscription)
            let results = heardWords(transcriber.results) { TalkResult($0.text, final: $0.isFinal, range: $0.range) }
            return Transcription(module: transcriber, results: results, hints: nil)
        case let .dictation(locale)?:
            let transcriber = DictationTranscriber(locale: locale, preset: .progressiveLongDictation)
            let results = heardWords(transcriber.results) { TalkResult($0.text, final: $0.isFinal, range: $0.range) }
            let hints = AnalysisContext()
            hints.contextualStrings[.general] = Array(spokenNames(names).prefix(100))
            return Transcription(module: transcriber, results: results, hints: hints)
        case nil:
            throw Failure.unsupported
        }
    }

    private nonisolated static func spokenNames(_ names: [String]) -> [String] {
        var seen = Set<String>()
        return names.map { $0.replacing(/[-_.\/\\]+/, with: " ").trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && seen.insert($0).inserted }
    }

    private nonisolated static func heardWords<Results: AsyncSequence & Sendable>(
        _ results: Results, words: @escaping @Sendable (Results.Element) -> TalkResult,
    ) -> AsyncThrowingStream<TalkResult, any Error> where Results.Element: Sendable {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    for try await result in results {
                        continuation.yield(words(result))
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }
}

private enum Transcriber {
    case speech(Locale)
    case dictation(Locale)

    static func chosen(among languages: [String]) async -> Self? {
        for identifier in languages {
            let language = Locale(identifier: identifier)
            if SpeechTranscriber.isAvailable, let locale = await SpeechTranscriber.supportedLocale(equivalentTo: language) {
                return .speech(locale)
            }
            if let locale = await DictationTranscriber.supportedLocale(equivalentTo: language) {
                return .dictation(locale)
            }
        }
        return nil
    }

    var module: any SpeechModule {
        switch self {
        case let .speech(locale): SpeechTranscriber(locale: locale, preset: .progressiveTranscription)
        case let .dictation(locale): DictationTranscriber(locale: locale, preset: .progressiveLongDictation)
        }
    }

    var installed: Bool {
        get async {
            switch self {
            case let .speech(locale): await SpeechTranscriber.installedLocales.contains(locale)
            case let .dictation(locale): await DictationTranscriber.installedLocales.contains(locale)
            }
        }
    }
}

private extension TalkResult {
    init(_ words: AttributedString, final: Bool, range: CMTimeRange) {
        self.init(words: String(words.characters), final: final, start: range.start.seconds, end: range.end.seconds)
    }
}
