/// A program waits for one answer to each clipboard question, in the order that it asked them, so the
/// questions that come while one shows take the person's answer to it.
@MainActor
struct TerminalClipboardQuestions {
    private var waiting: [@MainActor (Bool) -> Void] = []

    /// Whether the person sees this question, as no other one shows.
    mutating func ask(_ answer: @escaping @MainActor (Bool) -> Void) -> Bool {
        waiting.append(answer)
        return waiting.count == 1
    }

    mutating func answer(_ allowed: Bool) {
        let answers = waiting
        waiting = []
        for answer in answers {
            answer(allowed)
        }
    }
}
