@MainActor
struct TerminalClipboardQuestions {
    private var waiting: [@MainActor (Bool) -> Void] = []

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
