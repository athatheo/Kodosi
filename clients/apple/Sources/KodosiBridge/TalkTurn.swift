import Foundation

public struct TalkTurn: Sendable {
    public enum Step: Equatable, Sendable {
        case wait
        case send(String)
        case end
    }

    public static let pause: TimeInterval = 6
    private static let settling: TimeInterval = 2
    private static let idle: TimeInterval = 120

    public private(set) var words = TalkWords()
    public private(set) var quietSince: Date?
    public private(set) var sendAsked: Date?
    private var sendAnswers = false
    private var voice = TalkVoice()
    private var lastWord: Date
    private var holding = false
    private let requireFinal: Bool

    public init(at time: Date, requireFinal: Bool = false) {
        lastWord = time
        self.requireFinal = requireFinal
    }

    public mutating func hear(_ result: TalkResult, at time: Date, holding: Bool) -> Step {
        hold(holding, at: time)
        if words.hear(result) {
            quietSince = time
            lastWord = time
        }
        return deliverIfSettled(at: time)
    }

    public mutating func sound(_ decibels: Double, at time: Date) {
        if voice.hears(decibels, at: time), !words.isEmpty {
            quietSince = time
        }
    }

    public mutating func askToSend(at time: Date, holding: Bool) -> Step {
        hold(holding, at: time)
        guard !words.isEmpty, sendAsked == nil else { return .wait }
        sendAsked = time
        sendAnswers = holding
        return deliverIfSettled(at: time)
    }

    public mutating func tick(at time: Date, holding: Bool) -> Step {
        hold(holding, at: time)
        if let quietSince, !holding, sendAsked == nil, !words.isEmpty, time.timeIntervalSince(quietSince) >= Self.pause {
            sendAsked = time
            sendAnswers = false
        }
        let step = deliverIfSettled(at: time)
        if step == .wait, time.timeIntervalSince(lastWord) >= Self.idle {
            return .end
        }
        return step
    }

    public mutating func takeUnsent() -> String {
        quietSince = nil
        sendAsked = nil
        return words.take()
    }

    private mutating func hold(_ holding: Bool, at time: Date) {
        if holding, sendAsked != nil, !sendAnswers {
            sendAsked = nil
        }
        if self.holding, !holding, quietSince != nil {
            quietSince = time
        }
        self.holding = holding
    }

    private mutating func deliverIfSettled(at time: Date) -> Step {
        guard let asked = sendAsked, words.tentative.isEmpty || time.timeIntervalSince(asked) >= Self.settling else { return .wait }
        if requireFinal, !words.confirmed { return .end }
        sendAsked = nil
        guard !words.isEmpty else { return .wait }
        quietSince = nil
        lastWord = time
        return .send(words.take())
    }
}
