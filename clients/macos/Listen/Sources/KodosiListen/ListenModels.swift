import CoreML
import FluidAudio
import Foundation

/// The models that hear a call. They are downloaded one time into a folder that Kodosi names,
/// each from one fixed version of its source.
public struct ListenModels: @unchecked Sendable {
    /// Share of the download that is done, from 0 to 1.
    public typealias Progress = @Sendable (Double) -> Void

    private static let versions = [
        "FluidInference/nemotron-3-diarization-coreml": "25a90f97f254428d4b30374b76af9c74fdee8327",
        "FluidInference/parakeet-ultra-coreml": "95eaa59a39d4394f047a4dc5cce480388a60d1b6",
    ]
    private static let wordsShare = 0.8
    /// The speaker model's share of the download for a language that the system's recognizer writes.
    private static let systemShare = 0.5

    static let speakersConfig = Nemotron3Config.fast

    /// Core ML lets many threads use one loaded model, which the library's type does not say.
    let speakers: Nemotron3Models
    let words: AsrModels?

    /// The bytes that the first call in `language` downloads.
    public static func size(for language: Locale.Language) -> Int64 {
        ListenLanguage.usesParakeet(language) ? 830_000_000 : 200_000_000
    }

    /// Tells whether the models for `language` are on this Mac, so that a call starts at once.
    public static func ready(in folder: URL, language: Locale.Language) async -> Bool {
        let speakers = folder.appending(path: "nemotron-3-diarization/.fluidaudio-nemotron3-weights")
        guard FileManager.default.fileExists(atPath: speakers.path) else { return false }
        if ListenLanguage.usesParakeet(language) {
            return AsrModels.modelsExist(at: wordsFolder(in: folder), version: .ultra)
        }
        return await AppleRecognizer.installed(language)
    }

    /// Downloads the models for `language` and readies them for this Mac, as the first `load` does,
    /// and frees them again.
    public static func download(in folder: URL, language: Locale.Language, progress: Progress? = nil) async throws {
        _ = try await load(in: folder, language: language, progress: progress)
    }

    public static func load(in folder: URL, language: Locale.Language, progress: Progress? = nil) async throws -> ListenModels {
        ModelRegistry.revisionOverrides.merge(versions) { _, pinned in pinned }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let parakeet = ListenLanguage.usesParakeet(language)
        var words: AsrModels?
        if parakeet {
            words = try await AsrModels.downloadAndLoad(to: wordsFolder(in: folder), version: .ultra) { step in
                progress?(step.fractionCompleted * wordsShare)
            }
        }
        let (from, to) = parakeet ? (wordsShare, 1.0) : (0, systemShare)
        let speakers = try await Nemotron3Models.loadFromHuggingFace(config: speakersConfig, cacheDirectory: folder) { step in
            progress?(from + step.fractionCompleted * (to - from))
        }
        if !parakeet {
            try await AppleRecognizer.install(language) { share in progress?(systemShare + share * (1 - systemShare)) }
        }
        progress?(1)
        return ListenModels(speakers: speakers, words: words)
    }

    private static func wordsFolder(in folder: URL) -> URL {
        folder.appending(path: "parakeet-ultra-coreml")
    }
}

/// Which engine writes the words of a language. Parakeet Ultra is the better one for the
/// languages in this list; Apple's recognizer has the others.
public enum ListenLanguage {
    private static let parakeet: Set<String> = ["en", "de", "fr", "es", "it", "pt", "nl", "pl", "ru"]

    static func usesParakeet(_ language: Locale.Language) -> Bool {
        language.languageCode.map { parakeet.contains($0.identifier) } ?? false
    }
}
