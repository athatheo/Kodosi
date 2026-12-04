import Foundation
@testable import KodosiListen
import Testing

private func sound(_ parts: [(seconds: Double, loud: Bool)]) -> [Float] {
    parts.flatMap { part in
        (0 ..< Int(part.seconds * 16000)).map { index in part.loud ? Float(sin(Double(index) * 0.2) * 0.3) : 0 }
    }
}

@Test func `speech between two pauses comes out whole at its place in the call`() {
    var utterances = Utterances()
    let heard = utterances.take(sound([(1, false), (2, true), (1, false), (1.5, true), (1, false)]))
    #expect(heard.count == 2)
    #expect(heard.map { Double($0.start) / 16000 } == [0.8, 3.8])
    #expect(heard.map { Double($0.samples.count) / 16000 } == [2.4, 1.9])
    #expect(utterances.finish() == nil)
}

@Test func `a long speech is cut before the recognizer's window ends`() {
    var utterances = Utterances()
    let heard = utterances.take(sound([(0.5, false), (30, true)]))
    #expect(!heard.isEmpty)
    #expect(heard.allSatisfy { Double($0.samples.count) / 16000 <= 14.1 })
    let rest = utterances.finish()
    let total = (heard + [rest].compactMap(\.self)).map(\.samples.count).reduce(0, +)
    #expect(abs(Double(total) / 16000 - 30.2) < 0.1)
}

@Test func `a word takes the voice that speaks most in its time, or the nearest one`() {
    var timeline = SpeakerTimeline()
    var probabilities = [Float](repeating: 0, count: 300 * 2)
    for frame in 0 ..< 300 {
        let voice = frame < 100 ? 0 : frame < 150 ? -1 : 1
        if voice >= 0 {
            probabilities[frame * 2 + voice] = 0.9
        }
    }
    timeline.add(probabilities: probabilities, frameCount: 300, voices: 2)
    #expect(timeline.covered == 3)
    #expect(timeline.speaker(from: 0.2, to: 0.6) == 0)
    #expect(timeline.speaker(from: 0.8, to: 1.8) == 1)
    #expect(timeline.speaker(from: 1.05, to: 1.1) == 0)
    #expect(timeline.speaker(from: 1.4, to: 1.45) == 1)
}
