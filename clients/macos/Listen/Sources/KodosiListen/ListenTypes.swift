import Foundation

package enum ListenSide: String, Sendable {
    case you, others
}

package struct ListenWord: Sendable, Equatable {
    package var text: String
    package var start: Double
    package var end: Double
    package var speaker: Int?
}

package enum ListenEvent: Sendable {
    case heard(side: ListenSide, words: [ListenWord], until: Double)
    case level(side: ListenSide, level: Double)
    case silent(side: ListenSide)
    case ended(any Error?)
}

package enum ListenFailure: Error, Sendable {
    case microphoneDenied
    case noMicrophone
    case noSound(OSStatus)
    case languageUnsupported
}

package struct Recognized: Sendable {
    var words: [ListenWord] = []
    var until: Double = 0

    package init(words: [ListenWord] = [], until: Double = 0) {
        self.words = words
        self.until = until
    }
}

package protocol Recognizer: Sendable {
    func hear(_ samples: [Float]) async throws -> Recognized
    func finish() async throws -> Recognized
}

let sampleRate = 16000.0
