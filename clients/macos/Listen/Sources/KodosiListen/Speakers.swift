import FluidAudio

/// Which of the other people speaks at each moment of the call, in steps of 10 ms.
struct SpeakerTimeline {
    private static let step = 0.01
    private static let near = 100

    /// One bit for each voice that speaks in the frame.
    private(set) var frames: [UInt8] = []

    var covered: Double {
        Double(frames.count) * Self.step
    }

    mutating func add(probabilities: [Float], frameCount: Int, voices: Int, threshold: Float = 0.5) {
        frames.reserveCapacity(frames.count + frameCount)
        for frame in 0 ..< frameCount {
            var mask: UInt8 = 0
            for voice in 0 ..< min(voices, 8) where probabilities[frame * voices + voice] > threshold {
                mask |= 1 << UInt8(voice)
            }
            frames.append(mask)
        }
    }

    /// The voice that speaks most between two times, or the nearest one when none speaks there.
    func speaker(from start: Double, to end: Double) -> Int? {
        guard !frames.isEmpty else { return nil }
        let first = min(max(Int(start / Self.step), 0), frames.count - 1)
        let last = min(max(Int(end / Self.step), first), frames.count - 1)
        var counts = [Int](repeating: 0, count: 8)
        for frame in first ... last {
            for voice in 0 ..< 8 where frames[frame] & (1 << UInt8(voice)) != 0 {
                counts[voice] += 1
            }
        }
        if let most = counts.max(), most > 0 {
            return counts.firstIndex(of: most)
        }
        for distance in 1 ... Self.near {
            for frame in [first - distance, last + distance] where frames.indices.contains(frame) && frames[frame] != 0 {
                return frames[frame].trailingZeroBitCount
            }
        }
        return nil
    }
}

/// Follows the voices of the other people's sound with NVIDIA's Nemotron 3 on the Neural Engine.
actor Speakers {
    private let diarizer: Nemotron3Diarizer
    private var timeline = SpeakerTimeline()

    init(models: Nemotron3Models, config: Nemotron3Config) {
        diarizer = Nemotron3Diarizer(config: config, models: models)
        diarizer.reset()
    }

    var covered: Double {
        timeline.covered
    }

    func hear(_ samples: [Float]) throws {
        diarizer.appendAudio(samples)
        try add(diarizer.processBufferedAudio())
    }

    func finish() throws {
        try add(diarizer.finishStream())
    }

    func speaker(from start: Double, to end: Double) -> Int? {
        timeline.speaker(from: start, to: end)
    }

    private func add(_ chunks: [Nemotron3ChunkResult]) {
        for chunk in chunks {
            timeline.add(probabilities: chunk.probabilities, frameCount: chunk.frameCount, voices: chunk.numSpeakers)
        }
    }
}
