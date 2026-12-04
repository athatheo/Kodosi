import AVFoundation
import Speech

/// Writes the words with the recognizer of macOS, for the languages that Parakeet does not have.
actor AppleRecognizer: Recognizer {
    private let analyzer: SpeechAnalyzer
    private let format: AVAudioFormat
    private let source: AVAudioFormat
    private let converter: AVAudioConverter
    private let feed: AsyncStream<AnalyzerInput>.Continuation
    private let reading: Task<Void, any Error>
    private let heard: Heard
    private var position = 0

    /// What the recognizer has made final, for the engine to take when it gives more sound.
    private final class Heard: @unchecked Sendable {
        private let lock = NSLock()
        private var words: [ListenWord] = []
        private var until = 0.0

        func add(_ more: [ListenWord], until: Double) {
            lock.withLock {
                words += more
                self.until = max(self.until, until)
            }
        }

        func take() -> Recognized {
            lock.withLock {
                defer { words = [] }
                return Recognized(words: words, until: until)
            }
        }
    }

    init(language: Locale.Language) async throws {
        let wanted = Locale(identifier: language.maximalIdentifier)
        let heard = Heard()
        let module: any SpeechModule
        let reading: Task<Void, any Error>
        if SpeechTranscriber.isAvailable, let locale = await SpeechTranscriber.supportedLocale(equivalentTo: wanted) {
            let transcriber = SpeechTranscriber(
                locale: locale, transcriptionOptions: [], reportingOptions: [], attributeOptions: [.audioTimeRange],
            )
            module = transcriber
            reading = Task {
                for try await result in transcriber.results where result.isFinal {
                    heard.add(Self.words(of: result.text, in: result.range), until: result.range.end.seconds)
                }
            }
        } else if let locale = await DictationTranscriber.supportedLocale(equivalentTo: wanted) {
            let transcriber = DictationTranscriber(
                locale: locale, contentHints: [], transcriptionOptions: [.punctuation], reportingOptions: [],
                attributeOptions: [.audioTimeRange],
            )
            module = transcriber
            reading = Task {
                for try await result in transcriber.results where result.isFinal {
                    heard.add(Self.words(of: result.text, in: result.range), until: result.range.end.seconds)
                }
            }
        } else {
            throw ListenFailure.languageUnsupported
        }
        if let installation = try await AssetInventory.assetInstallationRequest(supporting: [module]) {
            try await installation.downloadAndInstall()
        }
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [module]),
              let source = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: sampleRate, channels: 1, interleaved: false),
              let converter = AVAudioConverter(from: source, to: format)
        else {
            throw ListenFailure.languageUnsupported
        }
        let analyzer = SpeechAnalyzer(modules: [module])
        try await analyzer.prepareToAnalyze(in: format)
        let (input, feed) = AsyncStream<AnalyzerInput>.makeStream()
        try await analyzer.start(inputSequence: input)
        self.analyzer = analyzer
        self.format = format
        self.source = source
        self.converter = converter
        self.feed = feed
        self.reading = reading
        self.heard = heard
    }

    func hear(_ samples: [Float]) async throws -> Recognized {
        if let buffer = converted(samples) {
            feed.yield(AnalyzerInput(buffer: buffer))
        }
        position += samples.count
        return heard.take()
    }

    func finish() async throws -> Recognized {
        feed.finish()
        try await analyzer.finalizeAndFinishThroughEndOfInput()
        try await reading.value
        var last = heard.take()
        last.until = Double(position) / sampleRate
        return last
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

    /// The pieces of a result with their own times, or the whole result at its range.
    private static func words(of text: AttributedString, in range: CMTimeRange) -> [ListenWord] {
        var words: [ListenWord] = []
        for run in text.runs {
            let piece = String(text[run.range].characters)
            guard !piece.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                if !words.isEmpty {
                    words[words.count - 1].text += piece
                }
                continue
            }
            let time = run.audioTimeRange ?? range
            words.append(ListenWord(text: piece, start: time.start.seconds, end: time.end.seconds))
        }
        if let first = words.indices.first, !words[first].text.hasPrefix(" ") {
            words[first].text = " " + words[first].text
        }
        return words
    }
}
