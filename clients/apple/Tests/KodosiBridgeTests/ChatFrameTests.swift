import Foundation
@testable import KodosiBridge
import Testing

@MainActor
@Test func `idle eviction preserves drafts and waits for a snapshot`() {
    let canvas = CanvasStore(commands: CommandSink())
    let chat = canvas.chat("session")
    let snapshot = Data(#"""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
        {"id":"a","at":1,"body":{"kind":"text","text":"First","live":true}}
    ]}}
    """#.utf8)
    chat.receive(snapshot)
    chat.quote = "A passage"
    chat.write("An unfinished reply")
    #expect(chat.writing("a")?.text == "First")
    chat.releaseIdleHistory()
    #expect(chat.items.isEmpty && chat.writing("a") == nil)
    let update = Data(#"{"update":{"revision":2,"changes":[{"change":"text","id":"a","text":" part"}]}}"#.utf8)
    chat.receive(update)
    #expect(!chat.loaded)
    chat.receive(snapshot)
    chat.receive(update)
    #expect(chat.writing("a")?.text == "First part")
    #expect(chat.draft == "An unfinished reply" && chat.quote == "A passage")
}

@MainActor
@Test func `live text belongs to its conversation`() throws {
    let canvas = CanvasStore(commands: CommandSink())
    let chat = canvas.chat("session")
    func show(_ destination: String, _ words: String) {
        chat.receive(Data("""
        {"snapshot":{"destination":"\(destination)","revision":1,"state":"working","facts":{},"items":[
            {"id":"a","at":1,"body":{"kind":"text","text":"\(words)","live":true}}
        ]}}
        """.utf8))
    }
    chat.draft = "Keep my words"
    show("one", "Here")
    let old = try #require(chat.writing("a"))
    show("one", "Here again")
    #expect(chat.writing("a") === old)
    show("two", "Elsewhere")
    #expect(chat.destination == "two" && chat.writing("a")?.text == "Elsewhere")
    #expect(old.text == "Here again" && chat.draft == "Keep my words")
}

@Test func `permission rules retain their scope`() throws {
    for session in [true, false] {
        let body = """
        {"kind":"permission","tool":{"kind":"command","name":"shell","state":"asking"},
         "always":{"kind":"rule","text":"python3","session":\(session)}}
        """
        let decoded = try JSONDecoder().decode(AskBody.self, from: Data(body.utf8))
        guard case let .permission(_, offer?, _) = decoded else {
            Issue.record("Expected a rule")
            return
        }
        #expect(offer.target == .rule("python3"))
        #expect(offer.session == session)
    }
}

@MainActor
@Test func `conversation reset drops helpers`() {
    let canvas = CanvasStore(commands: CommandSink())
    let chat = canvas.chat("session")
    chat.receive(Data(#"""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"idle","facts":{},"items":[],
        "helpers":[{"id":"child:a","name":"check","task":"small","steps":0,"said":""}]}}
    """#.utf8))
    #expect(chat.workingHelpers.map(\.name) == ["check"])
    chat.receive(Data(#"""
    {"update":{"revision":2,"changes":[{"change":"helpers","helpers":[
        {"id":"child:b","name":"review","task":"large","steps":1,"said":"Ready"}
    ]}]}}
    """#.utf8))
    #expect(chat.workingHelpers.map(\.said) == ["Ready"])
    chat.receive(Data(#"{"update":{"revision":3,"changes":[{"change":"reset","destination":"01927cb7-97ae-727d-a720-751ee686bbc4"}]}}"#.utf8))
    #expect(chat.workingHelpers.isEmpty)
}

@MainActor
@Test func `interleaved tool deltas respect UTF-16 clip boundaries`() throws {
    let canvas = CanvasStore(commands: CommandSink())
    let chat = canvas.chat("session")
    chat.receive(Data(#"""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
        {"id":"c","at":1,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"running",
         "detail":{"kind":"command","command":"list","output":"🙂a middle","background":true}}}},
        {"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"running","detail":{"kind":"plan","text":"α"}}}}
    ]}}
    """#.utf8))
    chat.receive(Data(#"""
    {"update":{"revision":2,"changes":[
        {"change":"toolText","id":"c","text":"🧑β","clip":{"head":3,"tail":3,"separator":"\n…\n"}},
        {"change":"toolText","id":"p","text":"β"}
    ]}}
    """#.utf8))
    try #require(chat.items.count == 2)
    guard case let .tool(command) = chat.items[0].body, case let .tool(plan) = chat.items[1].body else {
        Issue.record("Expected a command and a plan")
        return
    }
    #expect(command.detail == .command(command: "list", output: "🙂a\n…\n🧑β", background: true))
    #expect(plan.detail == .plan("αβ"))
}

@MainActor
@Test func `earlier messages arrive without restarting the streaming reply`() throws {
    let chat = CanvasStore(commands: CommandSink()).chat("session")
    chat.receive(Data(#"""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
        {"id":"b","at":2,"body":{"kind":"text","text":"Here","live":true}}
    ]}}
    """#.utf8))
    let writing = try #require(chat.writing("b"))
    chat.receive(Data(#"""
    {"update":{"revision":2,"changes":[
        {"change":"insert","index":0,"items":[{"id":"a","at":1,"body":{"kind":"text","text":"Checking."}}]},
        {"change":"text","id":"b","text":" again"}
    ]}}
    """#.utf8))
    #expect(chat.items.map(\.id) == ["a", "b"])
    #expect(chat.writing("b") === writing)
    #expect(writing.text == "Here again")
    chat.receive(Data(#"""
    {"update":{"revision":3,"changes":[
        {"change":"insert","index":4,"items":[]},
        {"change":"text","id":"b","text":" wrong"}
    ]}}
    """#.utf8))
    #expect(!chat.linked)
    #expect(writing.text == "Here again")
}

@MainActor
@Test func `streamed replies match the reconnect snapshot`() throws {
    let url = URL(filePath: #filePath).deletingLastPathComponent()
        .appending(path: "../../../../runtime/src/chat/fixtures/clients/replies.jsonl")
    var frames = try Data(contentsOf: url).split(separator: 10).makeIterator()
    let canvas = CanvasStore(commands: CommandSink())
    let chat = canvas.chat("session")
    func next() throws {
        let frame = frames.next()
        try chat.receive(#require(frame))
    }
    try next()
    #expect(chat.now == nil)
    try next()
    #expect(chat.now == .retrying)
    let writing = try #require(chat.writing("middle")?.text)
    try next()
    #expect(chat.now == nil)
    let settled = chat.items
    #expect(settled.first { $0.id == "middle" }?.body == .text(writing, live: false))
    try next()
    #expect(chat.items == settled)
    try next()
    guard case .turn(.stopped, _) = chat.items.last?.body else { Issue.record("Missing interruption"); return }
}

@Test func `relayed messages keep sender and project attribution`() throws {
    let data = Data(#"""
    {"kind":"person","text":"Review","relay":{"person":"Ben","agent":"codex","agentLabel":"Codex","session":"Reviewer","project":"Launch"}}
    """#.utf8)
    let body = try JSONDecoder().decode(ChatBody.self, from: data)
    guard case let .person(said, _) = body else { Issue.record("Missing sender"); return }
    #expect(said.relay?.person == "Ben")
    #expect(said.relay?.agent == "codex")
    #expect(said.relay?.session == "Reviewer")
    #expect(said.relay?.project == "Launch")
}
