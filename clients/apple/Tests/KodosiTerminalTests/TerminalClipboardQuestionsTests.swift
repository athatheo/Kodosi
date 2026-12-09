@testable import KodosiTerminal
import Testing

@MainActor
@Test func `a clipboard read waits for the person's answer and forwards it`() throws {
    let proxy = TerminalRendererDelegateProxy()
    for allowed in [false, true] {
        var decide: (@MainActor (Bool) -> Void)?
        var answers: [Bool] = []
        proxy.clipboardReadRequested = { decide = $0 }
        proxy.terminalDidRequestClipboardRead { answers.append($0) }
        #expect(answers.isEmpty)
        let reply = try #require(decide)
        reply(allowed)
        #expect(answers == [allowed])
    }
}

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
