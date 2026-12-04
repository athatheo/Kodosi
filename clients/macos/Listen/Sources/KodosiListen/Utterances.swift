import Accelerate

/// Cuts the sound of one side into the pieces between pauses, so that a recognizer that takes
/// whole pieces writes each one when its speaker stops.
struct Utterances {
    struct Utterance: Equatable {
        /// The place of the first sample in the side's sound.
        var start: Int
        var samples: [Float]
    }

    private static let frame = 320
    private static let pause = 30
    private static let kept = 10
    private static let longest = 700
    private static let cutWindow = 200
    private static let lowest: Float = 0.004

    private var position = 0
    private var rest: [Float] = []
    private var before: [Float] = []
    private var open: [Float] = []
    private var openStart = 0
    private var levels: [Float] = []
    private var quiet = 0
    private var floor: Float = 0.001

    /// The place in the sound before which every utterance was given out.
    var settled: Int {
        open.isEmpty ? position : openStart
    }

    mutating func take(_ samples: [Float]) -> [Utterance] {
        rest.append(contentsOf: samples)
        var found: [Utterance] = []
        var taken = 0
        while rest.count - taken >= Self.frame {
            let frame = Array(rest[taken ..< taken + Self.frame])
            taken += Self.frame
            if let utterance = take(frame: frame) {
                found.append(utterance)
            }
        }
        rest.removeFirst(taken)
        return found
    }

    mutating func finish() -> Utterance? {
        let last = open.isEmpty ? nil : Utterance(start: openStart, samples: open)
        open = []
        levels = []
        quiet = 0
        return last
    }

    private mutating func take(frame: [Float]) -> Utterance? {
        var level: Float = 0
        vDSP_rmsqv(frame, 1, &level, vDSP_Length(frame.count))
        floor = level < floor ? level : floor * 0.9999 + level * 0.0001
        let speech = level > max(floor * 4, Self.lowest)
        defer { position += Self.frame }
        if open.isEmpty {
            if speech {
                openStart = position - before.count
                open = before + frame
                levels = Array(repeating: 0, count: before.count / Self.frame) + [level]
                before = []
                quiet = 0
            } else {
                before.append(contentsOf: frame)
                if before.count > Self.kept * Self.frame {
                    before.removeFirst(before.count - Self.kept * Self.frame)
                }
            }
            return nil
        }
        open.append(contentsOf: frame)
        levels.append(level)
        quiet = speech ? 0 : quiet + 1
        if quiet >= Self.pause {
            let spoken = levels.count - quiet + Self.kept
            let utterance = Utterance(start: openStart, samples: Array(open.prefix(spoken * Self.frame)))
            before = Array(open.suffix(Self.kept * Self.frame))
            open = []
            levels = []
            quiet = 0
            return utterance
        }
        guard levels.count >= Self.longest else { return nil }
        let window = levels.count - Self.cutWindow ..< levels.count - 15
        let cut = window.min { levels[$0] < levels[$1] } ?? window.lowerBound
        let utterance = Utterance(start: openStart, samples: Array(open.prefix(cut * Self.frame)))
        open.removeFirst(cut * Self.frame)
        levels.removeFirst(cut)
        openStart += cut * Self.frame
        return utterance
    }
}
