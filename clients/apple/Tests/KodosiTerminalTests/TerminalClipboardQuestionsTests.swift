@testable import KodosiTerminal
import Testing

@MainActor
@Test func `clipboard questions that come while one shows each take the person's answer in order`() {
    var questions = TerminalClipboardQuestions()
    var answers: [String] = []
    #expect(questions.ask { answers.append("first \($0)") })
    #expect(!questions.ask { answers.append("second \($0)") })
    questions.answer(false)
    #expect(answers == ["first false", "second false"])
    #expect(questions.ask { answers.append("third \($0)") })
    questions.answer(true)
    #expect(answers == ["first false", "second false", "third true"])
}
