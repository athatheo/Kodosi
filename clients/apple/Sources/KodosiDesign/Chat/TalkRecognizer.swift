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
        let read: @Sendable (@escaping @MainActor (TalkResult) -> Void) async throws -> Void
        let hints: AnalysisContext?
    }

    public let format: AVAudioFormat
    private let analyzer: SpeechAnalyzer
    private let read: @Sendable (@escaping @MainActor (TalkResult) -> Void) async throws -> Void
    private let input: AsyncStream<AnalyzerInput>
    private nonisolated let feed: AsyncStream<AnalyzerInput>.Continuation
    private var reading: Task<Void, Never>?
    private var stopped = false

    /// About ten seconds of the microphone's sound.
    private static let mostUnheard = 100

    private init(
        analyzer: SpeechAnalyzer, format: AVAudioFormat,
        read: @escaping @Sendable (@escaping @MainActor (TalkResult) -> Void) async throws -> Void,
    ) {
        self.analyzer = analyzer
        self.format = format
        self.read = read
        (input, feed) = AsyncStream<AnalyzerInput>.makeStream(bufferingPolicy: .bufferingNewest(Self.mostUnheard))
    }

    @concurrent
    public static func prepare(languages: [String], names: [String], shortForm: Bool = false) async throws -> TalkRecognizer {
        let transcription = try await transcription(languages: languages, names: names, shortForm: shortForm)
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
        do {
            if let hints = transcription.hints {
                try await analyzer.setContext(hints)
            }
            try await analyzer.prepareToAnalyze(in: format)
            try Task.checkCancellation()
        } catch {
            await analyzer.cancelAndFinishNow()
            throw error
        }
        return await MainActor.run {
            TalkRecognizer(analyzer: analyzer, format: format, read: transcription.read)
        }
    }

    public func start(
        heard: @escaping @MainActor (TalkResult) -> Void,
        ended: @escaping @MainActor (any Error?) -> Void,
    ) async throws {
        try await analyzer.start(inputSequence: input)
        guard !stopped else { throw CancellationError() }
        let read = read
        reading = Task { [weak self] in
            var failure: any Error?
            do {
                try await read { [weak self] words in
                    guard let self, !self.stopped else { return }
                    heard(words)
                }
            } catch {
                failure = error
            }
            if let self, !self.stopped {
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
    private static func transcription(languages: [String], names: [String], shortForm: Bool) async throws -> Transcription {
        switch await Transcriber.chosen(among: languages, shortForm: shortForm) {
        case let .speech(locale)?:
            let transcriber = SpeechTranscriber(locale: locale, preset: .progressiveTranscription)
            let read: @Sendable (@escaping @MainActor (TalkResult) -> Void) async throws -> Void = { emit in
                var lastEnd = 0.0
                for try await result in transcriber.results {
                    let words = TalkResult(result.text, final: result.isFinal, range: result.range, fallback: lastEnd)
                    lastEnd = max(lastEnd, words.end)
                    await emit(words)
                }
            }
            return Transcription(module: transcriber, read: read, hints: nil)
        case let .dictation(locale)?:
            let transcriber = DictationTranscriber(locale: locale, preset: shortForm ? .progressiveShortDictation : .progressiveLongDictation)
            let read: @Sendable (@escaping @MainActor (TalkResult) -> Void) async throws -> Void = { emit in
                var lastEnd = 0.0
                for try await result in transcriber.results {
                    let words = TalkResult(result.text, final: result.isFinal, range: result.range, fallback: lastEnd)
                    lastEnd = max(lastEnd, words.end)
                    await emit(words)
                }
            }
            let hints = AnalysisContext()
            hints.contextualStrings[.general] = Array(spokenNames(names).prefix(100))
            return Transcription(module: transcriber, read: read, hints: hints)
        case nil:
            throw Failure.unsupported
        }
    }

    private nonisolated static func spokenNames(_ names: [String]) -> [String] {
        var seen = Set<String>()
        return names.map { $0.replacing(/[-_.\/\\]+/, with: " ").trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && seen.insert($0).inserted }
    }
}

private enum Transcriber {
    case speech(Locale)
    case dictation(Locale)

    static func chosen(among languages: [String], shortForm: Bool = false) async -> Self? {
        for identifier in languages {
            let language = Locale(identifier: identifier)
            // On short repeated commands fast transcription can finalize just
            // the punctuation. Short dictation finalizes the words themselves.
            if shortForm, let locale = await DictationTranscriber.supportedLocale(equivalentTo: language) {
                return .dictation(locale)
            }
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
    init(_ words: AttributedString, final: Bool, range: CMTimeRange, fallback: Double) {
        let start = range.start.isNumeric ? range.start.seconds : fallback
        let end = range.end.isNumeric ? range.end.seconds : start
        self.init(words: String(words.characters), final: final, start: start, end: max(start, end))
    }
}
