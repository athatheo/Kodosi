import Foundation
@testable import KodosiBridge
@testable import KodosiDesign
import KodosiKit
import Testing

@Test func `cloud dictation keeps provisional words in the draft when confirmation is lost`() {
    let now = Date(timeIntervalSince1970: 0)
    var turn = TalkTurn(at: now, requireFinal: true)
    let preview = TalkResult(words: "Ναι", final: false, start: 0, end: 0.5)
    #expect(turn.hear(preview, at: now, holding: true) == .wait)
    #expect(turn.askToSend(at: now, holding: true) == .wait)
    #expect(turn.tick(at: now.addingTimeInterval(3), holding: true) == .end)
    #expect(turn.takeUnsent() == "Ναι")
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `reset cannot redirect an in-flight send`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        RuntimeContract.verify(data)
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    let first = "01927cb7-97ae-727d-a720-751ee686bbc3"
    let second = "01927cb7-97ae-727d-a720-751ee686bbc4"
    chat.receive(Data("""
    {"snapshot":{"destination":"\(first)","revision":1,"state":"idle","facts":{},"items":[]}}
    """.utf8))
    chat.write("/review Read the first file")
    try #require(chat.submit())
    chat.receive(Data("""
    {"update":{"revision":2,"changes":[{"change":"reset","destination":"\(second)"}]}}
    """.utf8))
    let sent = try await log.next("chat.send")
    #expect(sent["destination"] as? String == first)
    #expect(sent["literal"] as? Bool == true)
    let refusal = try documentEvent("chat.error", [
        "requestId": #require(sent["requestId"]), "operation": "chat.send", "message": "Conversation changed",
    ])
    #expect(commands.receive(refusal) == .caller)
    try await waitForUpdate { !chat.sending }
    #expect(chat.draft == "/review Read the first file")
    try #require(chat.submit())
    let retry = try await log.next("chat.send")
    #expect(retry["destination"] as? String == second)
    #expect(retry["literal"] as? Bool == true)
    chat.draft += "  indented"
    watching.cancel()
    await watching.value
    #expect(log.take("document.close") == nil)
    let accepted = try documentEvent("chat.result", ["requestId": #require(retry["requestId"]), "operation": "chat.send"])
    #expect(commands.receive(accepted) == .caller)
    _ = try await log.next("document.close")
    #expect(!chat.sending && chat.draft == "  indented")
}

@MainActor
private final class PendingSpeech: TalkInput {
    static let ready = AsyncStream<PendingSpeech>.makeStream()
    static let knownAvailable: Bool? = true
    let heard: @MainActor (TalkResult) -> Void

    private init(heard: @escaping @MainActor (TalkResult) -> Void) {
        self.heard = heard
    }

    static func available() async -> Bool {
        true
    }

    static func open(
        names _: [String], heard: @escaping @MainActor (TalkResult) -> Void, loudness _: @escaping @MainActor (Double) -> Void,
        ended _: @escaping @MainActor (any Error?) -> Void,
    ) async throws -> Self {
        let input = Self(heard: heard)
        ready.continuation.yield(input)
        return input
    }

    func settle() async {}
    func stop() async {}
}

@MainActor
@Test func `late dictation cannot answer a replacement question`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    func show(_ id: String) {
        chat.receive(Data("""
        {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],"asks":[
            {"id":"\(id)","body":{"kind":"plan","text":"\(id)","choices":["go"]}}
        ]}}
        """.utf8))
    }
    show("first")
    let talk = ChatTalk(input: PendingSpeech.self)
    defer { talk.end() }
    talk.begin(in: chat, names: [])
    var voices = PendingSpeech.ready.stream.makeAsyncIterator()
    let voice = try #require(await voices.next())
    voice.heard(TalkResult(words: "Keep original", final: false, start: 0, end: 1))
    talk.send()
    #expect(talk.sendAsked != nil)
    show("second")
    voice.heard(TalkResult(words: "Keep original", final: true, start: 0, end: 1))
    #expect(chat.question?.id == "second")
    #expect(chat.draft == "Keep original")
    #expect(log.take("document.send") == nil)
    #expect(talk.phase == .off)
}

@MainActor
@Test func `only the current question accepts an answer`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    chat.receive(Data("""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],
     "commands":[{"name":"model","opens":"model"}],"asks":[
        {"id":"first","body":{"kind":"plan","text":"Read","choices":["go"]}},
        {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
    ]}}
    """.utf8))
    let first = try #require(chat.displayedQuestion)
    #expect(!chat.answer(chat.asks[1], .plan(.go)))
    #expect(chat.answer(first, .deny(nil)))
    #expect(chat.displayedQuestion?.id == "second" && chat.displayedQuestion == chat.question)
    #expect(!chat.answer(first, .plan(.go)))
    chat.draft = "/model"
    #expect(chat.control(of: chat.draft) == nil)
    #expect(chat.submit())
    #expect(chat.answers["second"] == .deny("/model"))
    #expect(chat.displayedQuestion?.id == "second" && chat.question == nil)
    #expect(chat.control(of: "/model") == .model)
    chat.receive(Data("""
    {"update":{"revision":2,"changes":[{"change":"asks","asks":[{"id":"native","body":{"kind":"terminal"}}]}]}}
    """.utf8))
    #expect(chat.displayedQuestion?.body == .terminal)
    chat.draft = "Private"
    #expect(!chat.canCompose && !chat.submit())
    chat.receive(Data(#"{"update":{"revision":3,"changes":[{"change":"asks","asks":[]}]}}"#.utf8))
    #expect(chat.canCompose && chat.draft == "Private")
}

@MainActor
@Test func `form answers belong to the original question`() throws {
    let store = CanvasStore(commands: CommandSink())
    let chat = store.chat("session")
    func show(_ destination: String = "one", title: String = "Where?") {
        chat.receive(Data("""
        {"snapshot":{"destination":"\(destination)","revision":1,"state":"asking","facts":{},"items":[],"asks":[
            {"id":"form","body":{"kind":"question","questions":[
                {"question":"\(title)","options":[]},{"question":"Route","options":[{"label":"Rail"}]}
            ]}}
        ]}}
        """.utf8))
    }
    show()
    let first = try #require(chat.question)
    chat.pick(["Zürich 🚃"], at: 0, for: first)
    chat.pick(["Rail"], at: 1, for: first)
    chat.releaseIdleHistory()
    show()
    #expect(chat.picks(for: first) == [0: ["Zürich 🚃"], 1: ["Rail"]])
    show(title: "When?")
    let next = try #require(chat.question)
    chat.pick(["stale"], at: 0, for: first)
    #expect(chat.picks(for: next).isEmpty)
    chat.pick(["Tomorrow"], at: 0, for: next)
    show("two", title: "When?")
    #expect(chat.picks(for: next).isEmpty)
}

@MainActor
@Test func `unconfirmed answers recover in order within one conversation`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    func show(_ destination: String = "one", first: String = "Read") {
        chat.receive(Data("""
        {"snapshot":{"destination":"\(destination)","revision":1,"state":"asking","facts":{},"items":[],"asks":[
            {"id":"first","body":{"kind":"plan","text":"\(first)","choices":["go"]}},
            {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
        ]}}
        """.utf8))
    }
    func reply(_ text: String) {
        chat.draft = text
        #expect(chat.submit())
        #expect(log.take("document.send") != nil)
    }
    show()
    reply("Wait")
    reply("Do not write")
    show()
    #expect(chat.draft == "Wait" && chat.unconfirmedAnswer?.id == "first")
    #expect(log.take("document.send") == nil)
    reply("Wait")
    #expect(chat.draft == "Do not write" && chat.unconfirmedAnswer?.id == "second")
    reply("Do not write")
    chat.draft = "My newer draft"
    show()
    #expect(chat.draft == "My newer draft")
    reply("For the old plan")
    show(first: "Publish")
    #expect(chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
    reply("For this conversation")
    show("two", first: "Publish")
    #expect(chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
    let closed = Data(#"{"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}}"#.utf8)
    for edited in [false, true] {
        show()
        reply("For review")
        show()
        #expect(chat.draft == "For review")
        if edited {
            chat.draft = "My changes"
        }
        chat.receive(closed)
        #expect(chat.unconfirmedAnswer == nil)
        #expect(chat.draft == (edited ? "My changes" : ""))
    }
    show()
    reply("Check")
    reply("Keep")
    chat.receive(Data(#"{"answerRejected":"first"}"#.utf8))
    #expect(chat.draft == "Check" && chat.unconfirmedAnswer?.id == "first")
    #expect(chat.answers["second"] == .deny("Keep"))
    chat.draft = "Edit"
    chat.receive(Data(#"{"answerRejected":"first"}"#.utf8))
    #expect(chat.draft == "Edit")
    #expect(log.take("document.send") == nil)
}

@MainActor
@Test func `stale text actions cannot change another draft`() throws {
    let store = CanvasStore(commands: CommandSink())
    let chat = store.chat("session")
    func show(_ destination: String, asks: String = "[]") {
        chat.receive(Data("""
        {"snapshot":{"destination":"\(destination)","revision":1,"state":"idle","facts":{},"items":[],"asks":\(asks)}}
        """.utf8))
    }
    show("one")
    let menu = try #require(chat.messageDraft)
    menu.write("First")
    #expect(chat.draft == "First")
    chat.draft = ""
    show("one", asks: #"[{"id":"question","body":{"kind":"plan","text":"Read","choices":["go"]}}]"#)
    #expect(chat.messageDraft == nil)
    menu.write("Late")
    menu.quote("Later")
    #expect(chat.draft.isEmpty && chat.quote == nil)
    show("two")
    menu.write("First")
    menu.quote("First")
    #expect(chat.draft.isEmpty && chat.quote == nil)
    chat.messageDraft?.quote("Second")
    #expect(chat.quote == "Second")
}

@MainActor
@Test func `a changed plan invalidates approval`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    func show(_ plan: String) {
        chat.receive(Data(#"""
        {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],"asks":[
            {"id":"plan","body":{"kind":"plan","text":"\#(plan)","choices":["go"]}}
        ]}}
        """#.utf8))
    }
    show("Read the report")
    let earlier = try #require(chat.question)
    show("Publish the report")
    #expect(!chat.answer(earlier, .plan(.go)))
    #expect(log.take("document.send") == nil)
    let current = try #require(chat.question)
    #expect(chat.answer(current, .plan(.go)))
    #expect(log.take("document.send") != nil)
}

@MainActor
@Test func `refused answers retain the draft without automatic retry`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        RuntimeContract.verify(data)
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    let snapshot = Data("""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],
    "asks":[{"id":"question","body":{"kind":"question","questions":[]}}]}}
    """.utf8)
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    chat.receive(snapshot)
    chat.draft = "Wait for me"
    commands.transport = { data in
        log.append(data)
        return Int32(KODOSI_FFI_BUSY)
    }
    #expect(!chat.submit())
    #expect(chat.draft == "Wait for me" && chat.question?.id == "question")
    #expect(chat.unconfirmedAnswer == chat.question)
    #expect(chat.answers.isEmpty && !chat.canWrite)
    #expect(log.take("document.send") != nil)
    commands.transport = { data in
        log.append(data)
        return 0
    }
    let pipe = try await opened(log.next("document.open"), on: commands, in: store)
    #expect(!chat.submit())
    chat.receive(snapshot)
    #expect(log.take("document.send") == nil)
    #expect(chat.submit())
    #expect(chat.question == nil && chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
    #expect(log.take("document.send") != nil)
    #expect(log.take("document.send") == nil)

    try store.receive(documentEvent("document.lost", ["pipe": pipe]))
    try store.receive(documentEvent("document.opened", ["pipe": pipe]))
    chat.receive(snapshot)
    #expect(chat.unconfirmedAnswer == chat.question)
    #expect(chat.draft == "Wait for me" && chat.question?.id == "question")
    #expect(log.take("document.send") == nil)
    #expect(chat.submit())
    #expect(log.take("document.send") != nil)
    chat.draft = "A newer thought"
    chat.receive(snapshot)
    #expect(chat.draft == "A newer thought")
    #expect(log.take("document.send") == nil)
    #expect(chat.submit())
    #expect(log.take("document.send") != nil)
    chat.receive(Data(#"{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":2,"state":"working","facts":{},"items":[]}}"#.utf8))
    #expect(chat.unconfirmedAnswer == nil && chat.question == nil && chat.draft.isEmpty)
    #expect(log.take("document.send") == nil)
}

@MainActor
@Test func `chat controls carry the visible conversation and most recent revision`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    let destination = "01927cb7-97ae-727d-a720-751ee686bbc3"
    chat.receive(Data("""
    {"snapshot":{"destination":"\(destination)","revision":7,"state":"working","facts":{},
        "items":[{"id":"a","at":1,"body":{"kind":"text","text":"Hi","live":true}}],
        "peers":[{"terminal":"other","name":"Review","agent":"codex"}],
        "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}}
    """.utf8))
    chat.receive(Data(#"{"update":{"revision":8,"changes":[{"change":"text","id":"a","text":"!"}]}}"#.utf8))
    func check(_ name: String) throws {
        let message = try #require(log.take("document.send")?["data"] as? String)
        let data = try #require(Data(base64Encoded: message))
        let fields = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
        #expect(fields["do"] as? String == name)
        #expect(fields["destination"] as? String == destination)
        if name == "stop" {
            #expect(fields["revision"] as? Int == 8)
        }
    }
    chat.stop()
    try check("stop")
    let peer = try #require(chat.peers.first)
    #expect(chat.handOff(peer))
    try check("handOff")
    chat.askSettings()
    try check("settings")
    let setting = try #require(chat.settings.first)
    chat.set(setting, to: "auto")
    try check("set")
    chat.set(setting, to: "ask")
    #expect(log.take("document.send") == nil)
    #expect(chat.settings.first?.value == "auto")
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `a failed settings change cannot reopen chat across accounts`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    chat.receive(Data("""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],
    "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}}
    """.utf8))
    let setting = try #require(chat.settings.first)
    commands.transport = nil
    chat.set(setting, to: "auto")
    #expect(chat.settings.first?.value == "ask")
    commands.setAccount(userId: "another", epoch: 1)
    commands.transport = { data in
        log.append(data)
        return 0
    }
    try await waitForUpdate { chat.failure != nil }
    #expect(chat.canReopen && !chat.linked)
    #expect(log.take("document.open") == nil)
    #expect(log.take("document.send") == nil)
}

@MainActor
@Test(arguments: [false, true])
func `a close during registration leaves a watched chat able to reopen`(acknowledged: Bool) async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    let opening = try await log.next("document.open")
    let pipe = try #require(opening["pipe"] as? String)
    let reply = try documentEvent("document.result", ["operation": "document.open", "requestId": #require(opening["requestId"])])
    if acknowledged {
        _ = commands.receive(reply)
    }
    try store.receive(documentEvent("document.closed", ["pipe": pipe]))
    try #require(chat.canReopen && !chat.linked)
    chat.reopenIfNeeded()
    if !acknowledged {
        _ = commands.receive(reply)
    }
    let fresh = try await opened(log.next("document.open"), on: commands, in: store)
    #expect(fresh != pipe)
    try store.receive(documentEvent("document.closed", ["pipe": pipe]))
    chat.receive(Data(#"{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"idle","facts":{},"items":[]}}"#.utf8))
    #expect(chat.linked && !chat.canReopen)
    #expect(log.take("document.open") == nil)
}
