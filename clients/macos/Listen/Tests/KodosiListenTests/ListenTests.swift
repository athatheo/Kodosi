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

@Test func `each side counts the call's time from one moment, with silence where its device gave none`() async throws {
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
    let batcher = SoundBatcher(origin: origin) { Issue.record("Unexpected interruption") }
    try batcher.take(buffer(0.5), at: at(0.8))
    try batcher.take(buffer(0.5), at: at(1.35))
    try batcher.take(buffer(0.5), at: at(3))
    batcher.finish()
    let samples = await batcher.sound.reduce(into: [Float]()) { $0 += $1 }
    let sound = { (from: Double, to: Double) in samples[Int(from * 16000) ..< Int(to * 16000)] }
    #expect(sound(0, 0.8).allSatisfy { $0 == 0 })
    #expect(sound(0.8, 1.8).allSatisfy { $0 == 1 })
    #expect(sound(1.8, 3).allSatisfy { $0 == 0 })
    #expect(sound(3, 3.4).allSatisfy { $0 == 1 })
}

private func constant(_ frames: AVAudioFrameCount, rate: Double = sampleRate, value: Float = 0.5) throws -> AVAudioPCMBuffer {
    let format = try #require(AVAudioFormat(standardFormatWithSampleRate: rate, channels: 1))
    let buffer = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames))
    buffer.frameLength = frames
    let samples = try #require(buffer.floatChannelData?[0])
    samples.update(repeating: value, count: Int(frames))
    return buffer
}

@Test func `a silent call side advances on the call clock without waiting for the next speaker`() async {
    let batcher = SoundBatcher(origin: 0) { Issue.record("Unexpected interruption") }
    for second in 1 ... 16 {
        batcher.advanceSilence(at: AVAudioTime.hostTime(forSeconds: Double(second)))
    }
    batcher.finish()
    let silence = await batcher.sound.reduce(into: [Float]()) { $0 += $1 }
    #expect((15 * 16000 ..< 16 * 16000).contains(silence.count))
    #expect(silence.allSatisfy { $0 == 0 })
}

@Test func `stop delivers the last fraction of A word once`() async throws {
    let batcher = SoundBatcher(origin: 0) { Issue.record("Unexpected interruption") }
    let input = try constant(1737)
    batcher.take(input, at: 0)
    batcher.finish()
    batcher.take(input, at: 0)
    batcher.finish()
    let batches = await batcher.sound.reduce(into: [[Float]]()) { $0.append($1) }
    #expect(batches.map(\.count) == [1600, 137])
    var words = Utterances()
    for batch in batches {
        #expect(words.take(batch).isEmpty)
    }
    #expect(words.finish()?.samples == [Float](repeating: 0.5, count: 1737))
    #expect(words.settled == 1737)
    #expect(words.finish() == nil)
}

@Test func `input buffers are copied before A device can reuse them`() async throws {
    let batcher = SoundBatcher(origin: 0) { Issue.record("Unexpected interruption") }
    for value: Float in [0.5, -0.5] {
        try batcher.take(constant(4800, rate: 48000, value: value), at: 0)
    }
    try batcher.take(constant(291, value: 0.75), at: 0)
    batcher.finish()
    let samples = await batcher.sound.reduce(into: [Float]()) { $0 += $1 }
    try #require(samples.count >= 3200)
    #expect(abs(samples[800] - 0.5) < 0.001)
    #expect(abs(samples[2400] + 0.5) < 0.001)
    #expect(samples.suffix(291).allSatisfy { $0 == 0.75 })
    #expect(abs(samples.count - 3491) <= 1)
}

@Test func `long capture gaps stop once and keep completed batches`() async throws {
    try await confirmation("interrupted") { interrupted in
        let batcher = SoundBatcher(origin: 0) { interrupted() }
        let input = try constant(1892)
        batcher.take(input, at: 0)
        let late = AVAudioTime.hostTime(forSeconds: 3600)
        batcher.take(input, at: late)
        batcher.take(input, at: late)
        batcher.finish()
        let batches = await batcher.sound.reduce(into: [Int]()) { $0.append($1.count) }
        #expect(batches == [1600, 292])
    }
}

@Test func `speaker attribution releases only the covered prefix and preserves word order`() {
    var timeline = SpeakerTimeline()
    timeline.add(probabilities: [1, 0, 0, 1, 0, 1], frameCount: 3, voices: 2)
    let words = [
        ListenWord(text: "hello", start: 0, end: 0.01),
        ListenWord(text: "world", start: 0.02, end: 0.05),
    ]
    #expect(timeline.named(words, all: false).map(\.text) == ["hello"])
    let closed = timeline.named(words, all: true)
    #expect(closed.map(\.text) == ["hello", "world"])
    #expect(closed.map(\.speaker) == [0, 1])
}

private actor FailingRecognizer: Recognizer {
    private(set) var finishes = 0

    func hear(_: [Float]) -> Recognized {
        Recognized()
    }

    func finish() throws -> Recognized {
        finishes += 1
        throw ListenFailure.noMicrophone
    }
}

@Test func `a failed finalization cannot finish the recognizer twice`() async {
    let recognizer = FailingRecognizer()
    let (events, results) = AsyncStream<ListenEvent>.makeStream()
    let listener = SideListener(side: .you, recognizer: recognizer, speakers: nil) { results.yield($0) }
    let sound = AsyncStream<[Float]> { $0.finish() }
    await listener.run(sound)
    results.finish()
    #expect(await recognizer.finishes == 1)
    var failures = 0
    for await event in events {
        if case .ended(_?) = event {
            failures += 1
        }
    }
    #expect(failures == 1)
}
