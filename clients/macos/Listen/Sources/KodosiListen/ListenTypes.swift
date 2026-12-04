import Foundation

/// The sound that words came from: the person's microphone in a call, or the voices that the
/// engine tells apart, which are the call's, or in a room everyone's.
public enum ListenSide: String, Sendable {
    case you, others
}

public struct ListenWord: Sendable, Equatable {
    /// As a sentence has it, with the space before it where the language writes one.
    public var text: String
    /// Seconds from the start of the call.
    public var start: Double
    public var end: Double
    /// The number of the voice on the others' side, when the engine tells the voices apart.
    public var speaker: Int?

    public init(text: String, start: Double, end: Double, speaker: Int? = nil) {
        self.text = text
        self.start = start
        self.end = end
        self.speaker = speaker
    }
}

public enum ListenEvent: Sendable {
    /// `until` is the time of the call up to which this side has no more words to give.
    case heard(side: ListenSide, words: [ListenWord], until: Double)
    /// How loud a side is now, from 0 to 1.
    case level(side: ListenSide, level: Double)
    /// A side has given only silence so far, as when macOS lets Kodosi record no sound.
    case silent(side: ListenSide)
    case ended(any Error?)
}

public enum ListenFailure: Error, Sendable {
    case microphoneDenied
    case noMicrophone
    case noSound(OSStatus)
    case languageUnsupported
}

/// What an engine heard in the sound that it got so far.
struct Recognized: Sendable {
    var words: [ListenWord] = []
    /// Seconds of this side's sound up to which no more words come.
    var until: Double = 0
}

/// Turns the sound of one side into words. The sound comes in order, 16 000 samples a second.
/// A recognizer on a server fits the same shape, and it can name the speakers by itself.
protocol Recognizer: Sendable {
    func hear(_ samples: [Float]) async throws -> Recognized
    func finish() async throws -> Recognized
}

let sampleRate = 16000.0
