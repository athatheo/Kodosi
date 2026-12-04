import Foundation

public enum ListenSide: String, Sendable {
    case you, others
}

public struct ListenWord: Sendable, Equatable {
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

public enum ListenEvent: Sendable {
    case heard(side: ListenSide, words: [ListenWord], until: Double)
    case level(side: ListenSide, level: Double)
    case silent(side: ListenSide)
    case ended(any Error?)
}

public enum ListenFailure: Error, Sendable {
    case microphoneDenied
    case noMicrophone
    case noSound(OSStatus)
    case languageUnsupported
}

struct Recognized: Sendable {
    var words: [ListenWord] = []
    var until: Double = 0
}

protocol Recognizer: Sendable {
    func hear(_ samples: [Float]) async throws -> Recognized
    func finish() async throws -> Recognized
}

let sampleRate = 16000.0
