import FluidAudio

struct SpeakerTimeline {
    private static let step = 0.01
    private static let near = 100

    private(set) var frames: [UInt8] = []

    var covered: Double {
        Double(frames.count) * Self.step
    }

    mutating func add(probabilities: [Float], frameCount: Int, voices: Int, threshold: Float = 0.5) {
        for frame in 0 ..< frameCount {
            var mask: UInt8 = 0
            for voice in 0 ..< min(voices, 8) where probabilities[frame * voices + voice] > threshold {
                mask |= 1 << UInt8(voice)
            }
            frames.append(mask)
        }
    }

    func named(_ words: [ListenWord], all: Bool) -> [ListenWord] {
        var result: [ListenWord] = []
        for var word in words {
            guard all || word.end <= covered else { break }
            word.speaker = speaker(from: word.start, to: word.end)
            result.append(word)
        }
        return result
    }

    func speaker(from start: Double, to end: Double) -> Int? {
        guard !frames.isEmpty else { return nil }
        let first = min(max(Int(start / Self.step), 0), frames.count - 1)
        let last = min(max(Int(end / Self.step), first), frames.count - 1)
        var counts = InlineArray<8, Int>(repeating: 0)
        for frame in first ... last {
            var active = frames[frame]
            while active != 0 {
                counts[active.trailingZeroBitCount] += 1
                active &= active - 1
            }
        }
        var most = 0
        for voice in 1 ..< counts.count where counts[voice] > counts[most] {
            most = voice
        }
        if counts[most] > 0 {
            return most
        }
        for distance in 1 ... Self.near {
            for frame in [first - distance, last + distance] where frames.indices.contains(frame) && frames[frame] != 0 {
                return frames[frame].trailingZeroBitCount
            }
        }
        return nil
    }
}

actor Speakers {
    private let diarizer: Nemotron3Diarizer
    private var timeline = SpeakerTimeline()

    init(models: Nemotron3Models, config: Nemotron3Config) {
        diarizer = Nemotron3Diarizer(config: config, models: models)
        diarizer.reset()
    }

    func hear(_ samples: [Float]) throws {
        diarizer.appendAudio(samples)
        try add(diarizer.processBufferedAudio())
    }

    func finish() throws {
        try add(diarizer.finishStream())
    }

    func named(_ words: [ListenWord], all: Bool) -> [ListenWord] {
        timeline.named(words, all: all)
    }

    private func add(_ chunks: [Nemotron3ChunkResult]) {
        for chunk in chunks {
            timeline.add(probabilities: chunk.probabilities, frameCount: chunk.frameCount, voices: chunk.numSpeakers)
        }
    }
}
