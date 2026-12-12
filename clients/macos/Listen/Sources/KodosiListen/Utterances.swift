import Accelerate

struct SpeechLevel {
    private static let lowest: Float = 0.004
    private static let filled: Float = 0.000_1
    private static let highestFloor: Float = 0.02

    private var floor: Float = 0.001

    mutating func take(_ frame: [Float]) -> (level: Float, speech: Bool) {
        var level: Float = 0
        vDSP_rmsqv(frame, 1, &level, vDSP_Length(frame.count))
        if level > Self.filled {
            if level < floor {
                floor = floor * 0.95 + level * 0.05
            } else {
                let target = min(level, floor * 2, Self.highestFloor)
                floor = floor * 0.992 + target * 0.008
            }
        }
        return (level, level > max(floor * 4, Self.lowest))
    }
}

struct Utterances {
    struct Utterance: Equatable {
        var start: Int
        var samples: [Float]
    }

    private static let frame = 320
    private static let pause = 30
    private static let kept = 10
    private static let longest = 700
    private static let cutWindow = 200

    private var position = 0
    private var rest: [Float] = []
    private var before: [Float] = []
    private var open: [Float] = []
    private var openStart = 0
    private var levels: [Float] = []
    private var quiet = 0
    private var speechLevel = SpeechLevel()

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
        var spoken = levels.count > quiet
        if !rest.isEmpty {
            if !spoken, speechLevel.take(rest).speech {
                spoken = true
                if open.isEmpty {
                    openStart = position - before.count
                    open = before
                }
            }
            open.append(contentsOf: rest)
            position += rest.count
            rest = []
        }
        let last = spoken ? Utterance(start: openStart, samples: open) : nil
        open = []
        levels = []
        quiet = 0
        return last
    }

    private mutating func take(frame: [Float]) -> Utterance? {
        let (level, speech) = speechLevel.take(frame)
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
            let spoken = levels.count - quiet
            let utterance = spoken > 0
                ? Utterance(start: openStart, samples: Array(open.prefix((spoken + Self.kept) * Self.frame))) : nil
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
        quiet = min(quiet, levels.count)
        return utterance
    }
}
