import AVFoundation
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

@Test func `a long speech that ends just before its pause gives no piece of silence`() {
    var speech = sound([(13.42, true)])
    for frame in 0 ..< 45 {
        speech += [Float](repeating: 0.003 - Float(frame) * 0.000_04, count: 320)
    }
    var utterances = Utterances()
    let heard = utterances.take(speech)
    #expect(heard.map(\.start) == [0])
    #expect(heard.map { $0.samples.count / 320 } == [684])
    #expect(utterances.finish() == nil)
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

@Test func `each side counts the call's time from one moment, with silence where its device gave none`() throws {
    let format = try #require(AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16000, channels: 1, interleaved: false))
    let buffer = { (seconds: Double) throws -> AVAudioPCMBuffer in
        let buffer = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(seconds * 16000)))
        buffer.frameLength = buffer.frameCapacity
        for index in 0 ..< Int(buffer.frameLength) {
            buffer.floatChannelData?[0][index] = 1
        }
        return buffer
    }
    let origin = AVAudioTime.hostTime(forSeconds: 100)
    let at = { (seconds: Double) in origin + AVAudioTime.hostTime(forSeconds: seconds) }
    let given = Given()
    let batcher = SoundBatcher(origin: origin) { given.add($0) }
    try batcher.take(buffer(0.5), at: at(0.8))
    try batcher.take(buffer(0.5), at: at(1.35))
    try batcher.take(buffer(0.5), at: at(3))
    let samples = given.samples
    let sound = { (from: Double, to: Double) in samples[Int(from * 16000) ..< Int(to * 16000)] }
    #expect(sound(0, 0.8).allSatisfy { $0 == 0 })
    #expect(sound(0.8, 1.8).allSatisfy { $0 == 1 })
    #expect(sound(1.8, 3).allSatisfy { $0 == 0 })
    #expect(sound(3, 3.4).allSatisfy { $0 == 1 })
}

private final class Given: @unchecked Sendable {
    private let lock = NSLock()
    private var all: [Float] = []

    var samples: [Float] {
        lock.withLock { all }
    }

    func add(_ samples: [Float]) {
        lock.withLock { all += samples }
    }
}
