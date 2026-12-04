import FluidAudio
import Foundation

/// Writes the words of each piece between two pauses with Parakeet on the Neural Engine.
actor ParakeetRecognizer: Recognizer {
    private static let shortest = 16000

    private let manager: AsrManager
    private let language: Language?
    private var utterances = Utterances()

    init(models: AsrModels, language: Language?) async throws {
        manager = AsrManager(config: .default)
        try await manager.loadModels(models)
        self.language = language
    }

    func hear(_ samples: [Float]) async throws -> Recognized {
        var recognized = Recognized()
        for utterance in utterances.take(samples) {
            recognized.words += try await words(of: utterance)
        }
        recognized.until = Double(utterances.settled) / sampleRate
        return recognized
    }

    func finish() async throws -> Recognized {
        var recognized = Recognized()
        if let last = utterances.finish() {
            recognized.words = try await words(of: last)
        }
        recognized.until = Double(utterances.settled) / sampleRate
        return recognized
    }

    private func words(of utterance: Utterances.Utterance) async throws -> [ListenWord] {
        var samples = utterance.samples
        if samples.count < Self.shortest {
            samples.append(contentsOf: [Float](repeating: 0, count: Self.shortest - samples.count))
        }
        var state = await TdtDecoderState.make(decoderLayers: manager.decoderLayerCount)
        let result = try await manager.transcribe(samples, decoderState: &state, language: language)
        let start = Double(utterance.start) / sampleRate
        return buildWordTimings(from: result.tokenTimings ?? []).map { word in
            ListenWord(text: " " + word.word, start: start + word.startTime, end: start + word.endTime)
        }
    }
}
