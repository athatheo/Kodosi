import CoreGraphics
import Foundation
@testable import KodosiBridge
@testable import KodosiDesign
import Observation
import SwiftUI
import Synchronization
import Testing

private func canvasEvent(_ type: String, fields: [String: JSONValue] = [:]) throws -> RuntimeEvent {
    var value = fields
    value["type"] = .string(type)
    value["accountEpoch"] = .uint(1)
    value["accountUserId"] = .string("owner")
    return try JSONDecoder().decode(RuntimeEvent.self, from: JSONEncoder().encode(value))
}

private func canvasItem(_ name: String, changed: UInt64) -> JSONValue {
    .object([
        "key": .string("/tmp/work/\(name)"), "name": .string(name), "kind": .string("page"),
        "revision": .uint(1), "bytes": .uint(120), "changed": .uint(changed),
    ])
}

func canvasTerminal(canvas: [String: JSONValue]?, remote: Bool = false) throws -> RuntimeSession {
    var fields: [String: JSONValue] = [
        "id": .string("01992e43-53db-7040-8e02-f6ebf4149b28"), "incarnationId": .string("01992e43-53db-7040-8e02-f6ebf4149b29"),
        "kind": .string(remote ? "remote" : "local"), "name": .string("checkout"), "program": .string("claude"),
        "isOwner": .bool(true), "status": .string("running"), "attention": .bool(false), "hidden": .bool(false), "working": .bool(false),
        "connectionState": .string(remote ? "connected" : "local"), "sharedWith": .array([]), "shownFace": .string("terminal"),
    ]
    fields["canvas"] = canvas.map(JSONValue.object)
    return try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode(fields))
}

private let canvasNotes = CanvasItem(key: "notes.txt", name: "notes.txt", kind: .document, view: .text, revision: 1, bytes: 4, changed: 1)

@Test func `Dosi never opens a different file with the same name or a failed receipt`() throws {
    let files: [JSONValue] = ["/one", "/two"].map { root in
        .object(["key": .string("\(root)/notes.md"), "name": .string("notes.md"), "kind": .string("page"),
                 "revision": .uint(1), "bytes": .uint(1), "changed": .uint(1)])
    }
    let canvas = try #require(try canvasTerminal(canvas: ["items": .array(files)]).canvas)
    func tool(_ value: String, _ status: DosiTool.Status) -> DosiTool {
        DosiTool(action: .show, target: DosiTarget(kind: .file, value: value), text: nil, status: status, output: nil)
    }
    #expect(canvas.shown(by: tool("notes.md", .done)) == nil)
    #expect(canvas.shown(by: tool("/two/notes.md", .done))?.key == "/two/notes.md")
    #expect(canvas.shown(by: tool("/one/notes.md", .failed)) == nil)
}

@Test func `editing an agent mention preserves the rest of the draft`() throws {
    let draft = "Ask 🧭 @Ma about @Other and café."
    let caret = try #require(draft.range(of: "@Ma")?.upperBound)
    let target = ProjectMention(id: "m", name: "Map Agent", kind: .terminal(.codex))
    let result = ProjectMentions.completion(in: draft, at: caret, with: target)
    #expect(result.text == "Ask 🧭 @Map Agent about @Other and café.")
    #expect(String(result.text.dropFirst(result.offset)) == " about @Other and café.")
}

@Test func `stale UTF-16 or UTF-8 TextSelection indices never trap when draft shrinks`() {
    let longUTF8 = "🎉🎉🎉hello world this is a long native swift utf8 string"
    let utf8Idx = longUTF8.index(longUTF8.startIndex, offsetBy: 20)
    let shortCocoaChars: [unichar] = Array("αβγδε".utf16)
    let shortCocoa = NSString(characters: shortCocoaChars, length: shortCocoaChars.count) as String
    #expect(ProjectMentionCompletion.caret(in: shortCocoa, selection: TextSelection(insertionPoint: utf8Idx)) == nil)

    let longCocoaChars: [unichar] = Array("αβγδε🎉🎉hello world".utf16)
    let longCocoa = NSString(characters: longCocoaChars, length: longCocoaChars.count) as String
    let utf16Idx = longCocoa.utf16.index(longCocoa.utf16.startIndex, offsetBy: 6)
    #expect(ProjectMentionCompletion.caret(in: "🎉🎉", selection: TextSelection(insertionPoint: utf16Idx)) == nil)
    #expect(ProjectMentionCompletion.caret(in: "", selection: TextSelection(insertionPoint: utf8Idx)) == nil)
}

@MainActor
@Test func `remote canvas announcements follow host order without replaying the initial snapshot`() throws {
    func showing(at time: UInt64) throws -> RuntimeSession {
        try canvasTerminal(canvas: [
            "items": .array([canvasItem("plan.md", changed: time)]),
            "open": .object(["key": .string("/tmp/work/plan.md"), "at": .uint(time)]),
        ], remote: true)
    }

    for hostTime: UInt64 in [1000, 20000] {
        let store = CanvasStore(commands: CommandSink(), started: 10000)
        let initial = try showing(at: hostTime)
        store.observe([initial])
        #expect(store.news(initial).isEmpty)

        let next = try showing(at: hostTime + 1)
        store.observe([next])
        let item = try #require(next.canvas?.shown.first)
        #expect(store.news(next) == [.shown(item)])
        #expect(store.news(next).isEmpty)
    }
}

@MainActor
@Test func `copying sign-ins specifies one domain or an explicit choice of all sites`() async throws {
    let commands = CommandSink()
    var sent: [JSONValue] = []
    commands.transport = { data in
        MainActor.assumeIsolated {
            guard let command = try? JSONDecoder().decode([String: JSONValue].self, from: data),
                  let scope = command["scope"], let request = command["requestId"],
                  let answer = try? canvasEvent("browser.result", fields: [
                      "operation": .string("browser.copy"), "requestId": request, "sites": .uint(1),
                  ]) else { return -1 }
            sent.append(scope)
            commands.receive(answer)
            return 0
        }
    }
    let store = CanvasStore(commands: commands)
    _ = try await store.copySignIns(from: "Firefox", scope: .site("example.com"))
    _ = try await store.copySignIns(from: "Firefox", scope: .all)
    #expect(sent == [.object(["site": .string("example.com")]), .string("all")])
}

@MainActor
@Test func `a document whose frames break ignores delayed frames and close events from the old connection`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let link = store.document(canvasNotes, in: "01992e43-53db-7040-8e02-f6ebf4149b28")
    defer { link.close() }
    let frames = Mutex<[Data]>([])
    link.onFrame = { frame in frames.withLock { $0.append(frame) } }
    func frame(_ pipe: String, _ sequence: UInt64, _ text: String) throws {
        try store.receive(canvasEvent("document.frame", fields: [
            "pipe": .string(pipe), "sequence": .uint(sequence), "more": .bool(false),
            "data": .string(Data(text.utf8).base64EncodedString()),
        ]))
    }

    let opening = Task { try await link.open() }
    let old = try await opened(log.next("document.open"), on: commands, in: store)
    try await opening.value
    try frame(old, 0, "first")
    try frame(old, 3, "gap")
    try frame(old, 4, "later")
    let fresh = try await opened(log.next("document.open"), on: commands, in: store)
    #expect(log.take("document.close")?["pipe"] as? String == old)

    try frame(old, 0, "stale snapshot")
    try store.receive(canvasEvent("document.closed", fields: ["pipe": .string(old)]))
    try frame(fresh, 0, "recovered")
    let received = frames.withLock { $0.map { String(decoding: $0, as: UTF8.self) } }
    #expect(received == ["first", "recovered"])
    #expect(link.send(Data([7])))
    #expect(log.take("document.send")?["pipe"] as? String == fresh)
}

@MainActor
@Test func `discarding idle history keeps unsent work and resumes from a fresh snapshot`() {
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
@Test func `chat reconnect preserves a writing but a new conversation cannot rewrite the old row`() throws {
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

@Test func `chat approval keeps the duration of a rule separate from its subject`() throws {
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
@Test func `helpers can work after a turn and leave when the conversation changes`() {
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
@Test func `chat command and plan grow independently without splitting emoji`() throws {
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
@Test func `chat search follows live plans and clipped previews without refreshing the transcript`() {
    let canvas = CanvasStore(commands: CommandSink())
    let chat = canvas.chat("session")
    chat.receive(Data(#"""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
        {"id":"c","at":1,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"running",
         "detail":{"kind":"command","command":"list","output":""}}}},
        {"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"running","detail":{"kind":"plan","text":""}}}}
    ]}}
    """#.utf8))
    let notified = Mutex(false)
    withObservationTracking { _ = chat.items } onChange: { notified.withLock { $0 = true } }
    chat.receive(Data(#"""
    {"update":{"revision":2,"changes":[
        {"change":"toolText","id":"c","text":"before"},{"change":"toolText","id":"p","text":"first"}
    ]}}
    """#.utf8))
    #expect(notified.withLock { $0 })
    let rows = ChatRow.rows(chat.items, live: true)
    let folded = ChatRow.rows(chat.items.reversed(), live: true)
    func matches(_ query: String, in history: [ChatRow] = rows) -> [String] {
        history.flatMap { $0.matches(query, includeLive: true) }.filter { $0.matches(query, in: chat) }.map(\.target)
    }
    #expect(matches("before") == ["c"])
    #expect(matches("second").isEmpty)
    notified.withLock { $0 = false }
    withObservationTracking { _ = chat.items } onChange: { notified.withLock { $0 = true } }
    chat.receive(Data(#"""
    {"update":{"revision":3,"changes":[
        {"change":"toolText","id":"c","text":"second","clip":{"head":0,"tail":6,"separator":""}},
        {"change":"toolText","id":"p","text":" second"}
    ]}}
    """#.utf8))
    #expect(!notified.withLock { $0 })
    #expect(matches("before").isEmpty)
    #expect(matches("list") == ["c"])
    #expect(matches("SECOND") == ["c", "p"])
    #expect(matches("SECOND", in: folded) == ["p", "c"])
    chat.receive(Data(#"""
    {"update":{"revision":4,"changes":[
        {"change":"toolText","id":"p","text":" third"},{"change":"state","state":"working"}
    ]}}
    """#.utf8))
    #expect(chat.writing("p")?.text == "first second third")
    chat.receive(Data(#"""
    {"update":{"revision":5,"changes":[
        {"change":"item","item":{"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"done",
         "detail":{"kind":"plan","text":"final"}}}}}
    ]}}
    """#.utf8))
    #expect(notified.withLock { $0 })
    #expect(chat.writing("p") == nil)
    let settled = ChatRow.rows(chat.items, live: true)
    #expect(settled.flatMap { $0.matches("final") }.map(\.target) == ["p"])
    #expect(settled.flatMap { $0.matches("second") }.map(\.target) == ["c"])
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
@Test func `public replies remain visible between commands`() throws {
    let url = URL(filePath: #filePath).deletingLastPathComponent()
        .appending(path: "../../../../runtime/src/chat/fixtures/clients/replies.jsonl")
    var frames = try Data(contentsOf: url).split(separator: 10).makeIterator()
    let canvas = CanvasStore(commands: CommandSink())
    let chat = canvas.chat("session")
    func next() throws -> [ChatRow] {
        let frame = frames.next()
        try chat.receive(#require(frame))
        return ChatRow.rows(chat.items, live: chat.working)
    }
    _ = try next()
    #expect(chat.now == nil)
    let live = try next()
    #expect(chat.now == .retrying)
    let closed = try next()
    #expect(chat.now == nil)
    #expect(try next() == closed)
    let first = ["intro", "work.first", "middle"]
    #expect(live.map(\.id) == first + ["work.third"])
    #expect(closed.map(\.id) == first + ["middle:sources", "work.third", "final"])
    #expect(live[2].kind == .answer(text: "The first sample is ready.", live: true, end: nil))
    #expect(closed[2].kind == .answer(text: "The first sample is ready.", live: false, end: nil))
    #expect(live.prefix(2) == closed.prefix(2) && live.last == closed[4])
    #expect(live.first?.kind == .answer(text: "I can help with that.", live: false, end: nil))
    #expect(closed.last?.kind == .answer(text: "Both checks are complete.", live: false, end: .init(ms: 42000)))
    #expect(closed.flatMap { $0.matches("is ready") } == [ChatFindHit(row: "middle", target: "middle")])
    let interrupted = try next()
    #expect(interrupted.map(\.id) == ["intro", "work.first", "foot.intro"])
    #expect(interrupted.last?.kind == .end(.init(how: .stopped), words: "I can help with that."))
}

@Test func `settled turn folds reasoning and tools into one trail above the answer without swallowing failures into canvas files`() throws {
    func chatItem(_ id: String, _ at: UInt64, _ body: [String: JSONValue]) -> JSONValue {
        .object(["id": .string(id), "at": .uint(at), "body": .object(body)])
    }
    let itemsJSON: [JSONValue] = [
        chatItem("r1", 100, ["kind": .string("reasoning"), "text": .string("Check CLOCK_MONOTONIC wrap"), "live": .bool(false)]),
        chatItem("t1", 101, ["kind": .string("tool"), "tool": .object([
            "name": .string("bash"), "kind": .string("command"), "state": .string("failed"),
            "target": .string("cargo test cache::ttl"),
            "detail": .object(["kind": .string("command"), "command": .string("cargo test"), "output": .string("assertion failed: evicted_bytes == 4096"), "background": .bool(false)]),
        ])]),
        chatItem("c1", 102, ["kind": .string("canvasFile"), "key": .string("/tmp/eviction-audit.md"), "name": .string("eviction-audit.md")]),
        chatItem("a1", 103, ["kind": .string("text"), "text": .string("Switched to monotonic_now()."), "live": .bool(false)]),
        chatItem("s1", 104, ["kind": .string("sources"), "sources": .array([
            .object(["label": .string("clock_gettime(2)"), "url": .string("https://man7.org/linux/man-pages/man2/clock_gettime.2.html")]),
        ])]),
        chatItem("end1", 105, ["kind": .string("turn"), "end": .string("done"), "ms": .uint(42000)]),
    ]
    let items = try JSONDecoder().decode([ChatItem].self, from: JSONEncoder().encode(itemsJSON))
    let rows = ChatRow.rows(items, live: false)
    #expect(rows.count == 5)
    guard case let .work(trail, ms) = rows[0].kind else { Issue.record("Expected 1-line-above trail first"); return }
    #expect(trail.map(\.id) == ["r1", "t1"] && ms == 42000)
    guard case let .answer(text, false, nil) = rows[1].kind else { Issue.record("Expected answer directly below trail without inline footer"); return }
    #expect(text == "Switched to monotonic_now().")
    #expect(rows[2].kind == .canvasFile(key: "/tmp/eviction-audit.md", name: "eviction-audit.md"))
    guard case .sources = rows[3].kind else { Issue.record("Expected quiet references below canvas file"); return }
    guard case let .end(_, footerWords) = rows[4].kind else { Issue.record("Expected Copy/Quote footer at bottom below canvas file and references"); return }
    #expect(footerWords == "Switched to monotonic_now().")

    #expect(rows.flatMap { $0.matches("evicted_bytes") } == [ChatFindHit(row: rows[0].id, target: "t1")])
    #expect(rows.flatMap { $0.matches("CLOCK_MONOTONIC") } == [ChatFindHit(row: rows[0].id, target: "r1")])
    #expect(rows.flatMap { $0.matches("clock_gettime") } == [ChatFindHit(row: rows[3].id, target: rows[3].id)])

    let editsJSON: [JSONValue] = (0 ..< 400).map { i in
        chatItem("e\(i)", UInt64(i), ["kind": .string("tool"), "tool": .object([
            "name": .string("edit"), "kind": .string("edit"), "state": .string("done"),
            "target": .string("runtime/src/file_\(i).rs"),
            "detail": .object(["kind": .string("change"), "path": .string("runtime/src/file_\(i).rs"), "added": .int(2), "removed": .int(1), "lines": .array([])]),
        ])])
    }
    let edits = try JSONDecoder().decode([ChatItem].self, from: JSONEncoder().encode(editsJSON))
    let rail = TrailRailEntry.coalesce(edits)
    #expect(rail.count == 1)
    guard case let .fileBatch(_, batchItems, batchFiles) = rail[0] else { Issue.record("Expected coalesced batch"); return }
    #expect(batchItems.count == 400 && batchFiles.count == 400 && rail[0].added == 800 && rail[0].removed == 400)

    let failedEditJSON: [JSONValue] = (0 ..< 4).map { i in
        chatItem("f\(i)", UInt64(i), ["kind": .string("tool"), "tool": .object([
            "name": .string("edit"), "kind": .string("edit"), "state": .string(i == 2 ? "failed" : "done"),
            "target": .string("runtime/src/file_\(i).rs"),
            "detail": .object(["kind": .string("change"), "path": .string("runtime/src/file_\(i).rs"), "added": .int(2), "removed": .int(1), "lines": .array([])]),
        ])])
    }
    let failedEdits = try JSONDecoder().decode([ChatItem].self, from: JSONEncoder().encode(failedEditJSON))
    let failedRail = TrailRailEntry.coalesce(failedEdits)
    #expect(failedRail.count == 4)
}

@Test func `Dosi settled turn folds reasoning, tools, and answered questions into one trail above the answer while keeping canvas files above the footer`() throws {
    func dosiItem(_ id: String, _ turn: String, _ at: Int64, _ body: [String: JSONValue]) -> JSONValue {
        .object(["id": .string(id), "turn": .string(turn), "at": .int(at), "body": .object(body)])
    }
    let itemsJSON: [JSONValue] = [
        dosiItem("r1", "t1", 1000, ["kind": .string("reasoning"), "text": .string("Inspecting api-refactor and staging memory"), "live": .bool(false), "seconds": .int(2)]),
        dosiItem("s1", "t1", 1500, ["kind": .string("tool"), "action": .string("read"), "target": .object(["kind": .string("terminal"), "value": .string("api-refactor")]), "status": .string("done")]),
        dosiItem("s2", "t1", 2000, ["kind": .string("tool"), "action": .string("edit"), "target": .object(["kind": .string("file"), "value": .string("MEMORY.md")]), "text": .string("Prefer monotonic clocks"), "status": .string("done")]),
        dosiItem("q1", "t1", 2500, ["kind": .string("question"), "question": .string("Deploy to staging?"), "options": .array([.string("Yes"), .string("No")]), "multiple": .bool(false), "answer": .array([.string("Yes")])]),
        dosiItem("f1", "t1", 3000, ["kind": .string("tool"), "action": .string("show"), "target": .object(["kind": .string("file"), "value": .string("/tmp/summary.md")]), "status": .string("done"), "output": .string("shown on canvas")]),
        dosiItem("a1", "t1", 3500, ["kind": .string("text"), "text": .string("All agents look green."), "live": .bool(false)]),
        dosiItem("q2", "t1", 4000, ["kind": .string("question"), "question": .string("Restart worker?"), "options": .array([.string("Now"), .string("Later")]), "multiple": .bool(false)]),
    ]
    let items = try JSONDecoder().decode([DosiItem].self, from: JSONEncoder().encode(itemsJSON))
    let rows = DosiRow.rows(items, live: nil, canvasFile: { item in
        if item.id == "f1" {
            return ("dosi-canvas", "/tmp/summary.md", "summary.md")
        }
        return nil
    })
    #expect(rows.count == 6)
    guard case let .work(trail) = rows[1].kind else { Issue.record("Expected folded Dosi work trail first"); return }
    #expect(trail.map(\.id) == ["r1", "s1", "s2", "q1"] && rows[1].startsTurn)
    guard case let .item(ans) = rows[2].kind else { Issue.record("Expected answer below work trail"); return }
    #expect(ans.id == "a1" && !rows[2].startsTurn)
    guard case let .file(_, name, steps) = rows[3].kind else { Issue.record("Expected dedicated canvas file row"); return }
    #expect(name == "summary.md" && steps.map(\.id) == ["f1"])
    guard case let .footer(text, itemId) = rows[4].kind else { Issue.record("Expected Copy/Quote footer below canvas file"); return }
    #expect(text == "All agents look green." && itemId == "a1")
    guard case let .item(openQ) = rows[5].kind else { Issue.record("Expected open question to stay interactive"); return }
    #expect(openQ.id == "q2")

    #expect(rows.flatMap { $0.matches("monotonic clocks") } == [ChatFindHit(row: rows[1].id, target: "s2")])
    #expect(rows.flatMap { $0.matches("Deploy to staging") } == [ChatFindHit(row: rows[1].id, target: "q1")])
    #expect(rows.flatMap { $0.matches("shown on canvas") } == [ChatFindHit(row: rows[3].id, target: "f1")])
}

@Test func `relayed agent and project messages decode cleanly and match Deep Find by sender or text`() throws {
    let itemJSON: JSONValue = .object([
        "id": .string("p1"),
        "at": .uint(1000),
        "body": .object([
            "kind": .string("person"),
            "text": .string("Can you check the types in lru.rs?"),
            "relay": .object([
                "person": .string("Ben"),
                "agent": .string("codex"),
                "agentLabel": .string("Codex"),
                "session": .string("Reviewer"),
                "project": .string("Launch"),
            ]),
        ]),
    ])
    let items = try JSONDecoder().decode([ChatItem].self, from: JSONEncoder().encode([itemJSON]))
    let rows = ChatRow.rows(items, live: false)
    #expect(rows.count == 1)
    guard case let .person(said, _) = rows[0].kind else { Issue.record("Expected person row"); return }
    #expect(said.relay?.agent == "codex")
    #expect(said.relay?.session == "Reviewer")
    #expect(said.relay?.project == "Launch")
    #expect(rows[0].matches("Reviewer") == [ChatFindHit(row: "p1", target: "p1")])
    #expect(rows[0].matches("Launch") == [ChatFindHit(row: "p1", target: "p1")])
    #expect(rows[0].matches("lru.rs") == [ChatFindHit(row: "p1", target: "p1")])
}

@MainActor
@Test func `after the app falls behind, an open pipe and a pipe whose answer went missing both start again`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let open = store.document(canvasNotes, in: "01992e43-53db-7040-8e02-f6ebf4149b28")
    let waiting = store.document(canvasNotes, in: "01992e43-53db-7040-8e02-f6ebf4149b29")
    defer {
        open.close()
        waiting.close()
    }
    let opening = Task { try await open.open() }
    let first = try await opened(log.next("document.open"), on: commands, in: store)
    try await opening.value
    let registering = Task { try await waiting.open() }
    let unanswered = try await log.next("document.open")
    let second = try #require(unanswered["pipe"] as? String)

    commands.abandonPending()
    store.renewPipes()
    try store.receive(canvasEvent("document.opened", fields: ["pipe": .string(second)]))
    #expect(!waiting.send(Data([1])))
    let a = try await log.next("document.open")
    let b = try await log.next("document.open")
    let closed = [log.take("document.close"), log.take("document.close")].compactMap { $0?["pipe"] as? String }
    #expect(Set(closed) == [first, second])
    _ = try opened(a, on: commands, in: store)
    _ = try opened(b, on: commands, in: store)
    try await registering.value

    _ = try opened(unanswered, on: commands, in: store)
    for old in [first, second] {
        try store.receive(canvasEvent("document.closed", fields: ["pipe": .string(old)]))
    }
    #expect(open.send(Data([2])))
    #expect(waiting.send(Data([3])))
    #expect(log.take("document.send")?["pipe"] as? String == open.pipe)
    #expect(log.take("document.send")?["pipe"] as? String == waiting.pipe)
}

@MainActor
@Test func `ask about this types one line for the person to finish`() throws {
    let session = try canvasTerminal(canvas: ["sequence": .uint(1), "items": .array([canvasItem("plan.md", changed: 1)])])
    let shown = try #require(session.canvas?.shown.first)
    #expect(CanvasQuestion.about(shown, words: nil) == "About /tmp/work/plan.md: ")
    #expect(CanvasQuestion.about(shown, words: " round\neach\u{1B}[2J line\r") == "About /tmp/work/plan.md: \"round each [2J line\" ")
    #expect(CanvasQuestion.about(shown, words: "  ") == "About /tmp/work/plan.md: ")
}

@Test func `screen motion does not reset screen state and can hide the pointer`() throws {
    let moving = Data(#"{"move":{"x":13.5,"y":84,"shape":9007199254740993}}"#.utf8)
    guard case let .motion(pointer?) = try JSONDecoder().decode(ScreenMessage.self, from: moving) else {
        Issue.record("Expected pointer motion")
        return
    }
    #expect(pointer.x == 13.5 && pointer.y == 84 && pointer.shape == 9_007_199_254_740_993)
    let hidden = try JSONDecoder().decode(ScreenMessage.self, from: Data(#"{"move":null}"#.utf8))
    guard case .motion(nil) = hidden else {
        Issue.record("Expected a hidden pointer")
        return
    }
}

@Test func `trackpad keeps clicks inside the visible desktop even with letterboxing`() throws {
    let view = CGSize(width: 400, height: 800)
    let placement = VideoPlacement(source: CGSize(width: 1920, height: 1080), look: CGRect(x: 100, y: 50, width: 800, height: 500))
    let start = try #require(placement.trackpadPoint(from: .zero, by: .zero, in: view, panning: false))
    #expect(start == CGPoint(x: 500, y: 300))
    let point = try #require(placement.trackpadPoint(from: start, by: CGPoint(x: 20, y: -10), in: view, panning: false))
    #expect(point == CGPoint(x: 540, y: 280))
    let edge = try #require(placement.trackpadPoint(from: point, by: CGPoint(x: 5000, y: -5000), in: view, panning: false))
    #expect(placement.look.contains(edge))
    #expect(placement.sourcePoint(placement.viewPoint(edge, in: view), in: view) == edge)
}

@Test func `a zoomed trackpad moves only towards the approached edge and keeps drag coordinates under the pointer`() throws {
    let view = CGSize(width: 400, height: 800)
    let source = CGSize(width: 1920, height: 1080)
    var zoom = VideoZoom()
    let full = try #require(zoom.placement(of: source, in: view))
    zoom.zoom(by: 3, at: CGPoint(x: 200, y: 400), in: view, from: full, maximum: 4)
    let before = try #require(zoom.placement(of: source, in: view))
    let delta = CGPoint(x: 250, y: 0)
    let point = try #require(before.trackpadPoint(from: nil, by: delta, in: view, panning: true))
    #expect(point.x > before.look.maxX)
    zoom = try #require(zoom.following(point, by: delta, from: before))
    let moved = try #require(zoom.placement(of: source, in: view))
    #expect(moved.look.contains(point))
    #expect(moved.look.minY == before.look.minY)
    #expect(moved.sourcePoint(moved.viewPoint(point, in: view), in: view) == point)
    #expect(zoom.following(point, by: .zero, from: moved) == nil)
    #expect(zoom.following(point, by: CGPoint(x: -1, y: 0), from: moved) == nil)
    let far = CGPoint(x: 5000, y: -5000)
    let corner = try #require(moved.trackpadPoint(from: point, by: far, in: view, panning: true))
    #expect(corner == CGPoint(x: 1919.5, y: 0))
    zoom = try #require(zoom.following(corner, by: far, from: moved))
    let edge = try #require(zoom.placement(of: source, in: view))
    #expect(edge.look.contains(corner))
    #expect(zoom.following(corner, by: far, from: edge) == nil)
}
