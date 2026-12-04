import AVFoundation
import Speech

/// Writes the words with the recognizer of macOS, for the languages that Parakeet does not have.
actor AppleRecognizer: Recognizer {
    /// Languages that write no space between words.
    private static let unspaced: Set<String> = ["ja", "zh", "yue", "th", "lo", "km", "my"]
    /// The recognizer gives the words of a piece of speech within this time after its end.
    private static let latest = 3.0
    private static let frame = 320

    private let analyzer: SpeechAnalyzer
    private let format: AVAudioFormat
    private let source: AVAudioFormat
    private let converter: AVAudioConverter
    private let feed: AsyncStream<AnalyzerInput>.Continuation
    private let reading: Task<Void, Never>
    private let heard: Heard
    private var position = 0
    private var speechLevel = SpeechLevel()
    private var unmeasured: [Float] = []
    private var measured = 0
    /// The end of the last speech in the sound, in seconds.
    private var spoke = 0.0

    /// What the recognizer has made final, for the engine to take when it gives more sound.
    private final class Heard: @unchecked Sendable {
        private let lock = NSLock()
        private var words: [ListenWord] = []
        private var until = 0.0
        private var failure: any Error?

        func add(_ more: [ListenWord], until: Double) {
            lock.withLock {
                words += more
                self.until = max(self.until, until)
            }
        }

        func fail(_ error: any Error) {
            lock.withLock { failure = error }
        }

        func take() throws -> Recognized {
            try lock.withLock {
                if let failure {
                    throw failure
                }
                defer { words = [] }
                return Recognized(words: words, until: until)
            }
        }
    }

    init(language: Locale.Language) async throws {
        let heard = Heard()
        guard let transcriber = await Self.transcriber(for: language, into: heard),
              let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber.module]),
              let source = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: sampleRate, channels: 1, interleaved: false),
              let converter = AVAudioConverter(from: source, to: format)
        else {
            throw ListenFailure.languageUnsupported
        }
        let analyzer = SpeechAnalyzer(modules: [transcriber.module])
        try await analyzer.prepareToAnalyze(in: format)
        let (input, feed) = AsyncStream<AnalyzerInput>.makeStream()
        try await analyzer.start(inputSequence: input)
        self.analyzer = analyzer
        self.format = format
        self.source = source
        self.converter = converter
        self.feed = feed
        self.heard = heard
        reading = Task {
            do {
                try await transcriber.read()
            } catch {
                heard.fail(error)
            }
        }
    }

    /// Installs the speech assets of macOS that a call in `language` needs, telling the share that
    /// is done.
    static func install(_ language: Locale.Language, progress: @escaping @Sendable (Double) -> Void) async throws {
        guard let module = await transcriber(for: language, into: Heard())?.module else {
            throw ListenFailure.languageUnsupported
        }
        guard let installation = try await AssetInventory.assetInstallationRequest(supporting: [module]) else { return }
        let watching = installation.progress.observe(\.fractionCompleted) { step, _ in progress(step.fractionCompleted) }
        defer { watching.invalidate() }
        try await installation.downloadAndInstall()
    }

    static func installed(_ language: Locale.Language) async -> Bool {
        guard let module = await transcriber(for: language, into: Heard())?.module else { return false }
        return await AssetInventory.status(forModules: [module]) == .installed
    }

    /// The transcriber of macOS for `language`, and how to read its final words into `heard`.
    private static func transcriber(
        for language: Locale.Language, into heard: Heard,
    ) async -> (module: any SpeechModule, read: @Sendable () async throws -> Void)? {
        let wanted = Locale(identifier: language.maximalIdentifier)
        let spaced = !Self.unspaced.contains(language.languageCode?.identifier ?? "")
        if SpeechTranscriber.isAvailable, let locale = await SpeechTranscriber.supportedLocale(equivalentTo: wanted) {
            let transcriber = SpeechTranscriber(
                locale: locale, transcriptionOptions: [], reportingOptions: [], attributeOptions: [.audioTimeRange],
            )
            return (transcriber, {
                for try await result in transcriber.results where result.isFinal {
                    heard.add(Self.words(of: result.text, in: result.range, spaced: spaced), until: Self.end(of: result.range, final: result.resultsFinalizationTime))
                }
            })
        }
        if let locale = await DictationTranscriber.supportedLocale(equivalentTo: wanted) {
            let transcriber = DictationTranscriber(
                locale: locale, contentHints: [], transcriptionOptions: [.punctuation], reportingOptions: [],
                attributeOptions: [.audioTimeRange],
            )
            return (transcriber, {
                for try await result in transcriber.results where result.isFinal {
                    heard.add(Self.words(of: result.text, in: result.range, spaced: spaced), until: Self.end(of: result.range, final: result.resultsFinalizationTime))
                }
            })
        }
        return nil
    }

    /// The recognizer makes a piece final only when its speech ends, so while no speech waits for
    /// it, the sound up to now has no more words.
    func hear(_ samples: [Float]) async throws -> Recognized {
        if let buffer = converted(samples) {
            feed.yield(AnalyzerInput(buffer: buffer))
        }
        position += samples.count
        measure(samples)
        var recognized = try heard.take()
        let now = Double(position) / sampleRate
        if spoke <= recognized.until || now - spoke >= Self.latest {
            recognized.until = max(recognized.until, now)
        }
        return recognized
    }

    func finish() async throws -> Recognized {
        feed.finish()
        try await analyzer.finalizeAndFinishThroughEndOfInput()
        await reading.value
        var last = try heard.take()
        last.until = Double(position) / sampleRate
        return last
    }

    private func measure(_ samples: [Float]) {
        unmeasured += samples
        var taken = 0
        while unmeasured.count - taken >= Self.frame {
            let frame = Array(unmeasured[taken ..< taken + Self.frame])
            taken += Self.frame
            measured += Self.frame
            if speechLevel.take(frame).speech {
                spoke = Double(measured) / sampleRate
            }
        }
        unmeasured.removeFirst(taken)
    }

    private func converted(_ samples: [Float]) -> AVAudioPCMBuffer? {
        guard !samples.isEmpty,
              let given = AVAudioPCMBuffer(pcmFormat: source, frameCapacity: AVAudioFrameCount(samples.count)),
              let channel = given.floatChannelData?[0]
        else { return nil }
        samples.withUnsafeBufferPointer { channel.update(from: $0.baseAddress!, count: samples.count) }
        given.frameLength = AVAudioFrameCount(samples.count)
        let capacity = AVAudioFrameCount(Double(samples.count) * format.sampleRate / sampleRate) + 32
        guard let out = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: capacity) else { return nil }
        var taken = false
        var failure: NSError?
        converter.convert(to: out, error: &failure) { _, status in
            if taken {
                status.pointee = .noDataNow
                return nil
            }
            taken = true
            status.pointee = .haveData
            return given
        }
        return failure == nil && out.frameLength > 0 ? out : nil
    }

    private static func end(of range: CMTimeRange, final: CMTime) -> Double {
        final.isNumeric ? final.seconds : range.end.isNumeric ? range.end.seconds : 0
    }

    /// The pieces of a result with their own times, or the whole result at its range. The space
    /// before a result's first word comes as a piece of its own.
    private static func words(of text: AttributedString, in range: CMTimeRange, spaced: Bool) -> [ListenWord] {
        var words: [ListenWord] = []
        var space = ""
        for run in text.runs {
            let piece = String(text[run.range].characters)
            guard !piece.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                if words.isEmpty {
                    space += piece
                } else {
                    words[words.count - 1].text += piece
                }
                continue
            }
            let time = run.audioTimeRange.flatMap { $0.start.isNumeric && $0.end.isNumeric ? $0 : nil } ?? range
            guard time.start.isNumeric, time.end.isNumeric else { continue }
            words.append(ListenWord(text: space + piece, start: time.start.seconds, end: max(time.start.seconds, time.end.seconds)))
            space = ""
        }
        if spaced, let first = words.indices.first, !words[first].text.hasPrefix(" ") {
            words[first].text = " " + words[first].text
        }
        return words
    }
}
