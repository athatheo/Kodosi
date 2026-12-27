import Foundation
import Observation

/// The questions of the agent, with what the person puts in their answers.
@MainActor
@Observable
final class ChatReplies {
    @MainActor
    @Observable
    final class Reply {
        enum State { case editing, sent, unconfirmed }

        let ask: ChatAsk
        fileprivate(set) var state = State.editing
        var text = ""
        /// The words sent with the answer. Any other text in the field remains unsent.
        private var submitted = ""
        fileprivate(set) var picks: [Int: [ChatPick]] = [:]
        /// The person turned to the question from a message that they had begun.
        fileprivate var turnedTo = false

        init(_ ask: ChatAsk) {
            self.ask = ask
        }

        /// The person answers in words, or is about to.
        var begun: Bool {
            turnedTo || !text.allSatisfy(\.isWhitespace)
        }

        fileprivate var unsent: String? {
            text == submitted || text.allSatisfy(\.isWhitespace) ? nil : text
        }

        func answered(_ answer: ChatAnswer, sent: Bool) {
            if sent {
                // Only a denial carries the typed words. With any other answer they stay, for the message.
                submitted = if case let .deny(words?) = answer { words } else { "" }
                if !submitted.isEmpty { text = submitted }
            }
            state = sent ? .sent : .unconfirmed
        }
    }

    private var all: [Reply] = []

    /// The first question that waits for the person.
    var current: Reply? {
        all.first { $0.state != .sent }
    }

    var sent: Int { all.count { $0.state == .sent } }

    func turnToCurrent() {
        current?.turnedTo = true
    }

    func picks(for ask: ChatAsk) -> [Int: [ChatPick]] {
        all.first { $0.ask == ask }?.picks ?? [:]
    }

    func pick(_ picks: [ChatPick], at index: Int, for ask: ChatAsk) {
        guard let current, current.ask == ask, case let .question(fields) = ask.body, fields.indices.contains(index) else { return }
        current.picks[index] = picks
    }

    /// Update the agent's questions and return unsent text from closed questions. Delivery is uncertain
    /// for answers sent before the link was `renewed`.
    func follow(_ asks: [ChatAsk], renewed: Bool = false) -> [String] {
        let left = all.filter { !asks.contains($0.ask) }.compactMap(\.unsent)
        all = asks.map { ask in
            guard let kept = all.first(where: { $0.ask == ask }) else { return Reply(ask) }
            if renewed, kept.state == .sent { kept.state = .unconfirmed }
            return kept
        }
        return left
    }

    func rejected(_ ask: String) {
        guard let reply = all.first(where: { $0.ask.id == ask }), reply.state == .sent else { return }
        reply.state = .unconfirmed
    }

    func forget() {
        all = []
    }

    func forgetUntouched() {
        all.removeAll { $0.state == .editing && $0.text.isEmpty && $0.picks.isEmpty }
    }
}
