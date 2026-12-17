import Foundation
@testable import KodosiBridge
@testable import KodosiDesign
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

func canvasTerminal(canvas: [String: JSONValue]?, remote: Bool = false, overrides: [String: JSONValue] = [:]) throws -> RuntimeSession {
    var fields: [String: JSONValue] = [
        "id": .string("01992e43-53db-7040-8e02-f6ebf4149b28"), "incarnationId": .string("01992e43-53db-7040-8e02-f6ebf4149b29"),
        "kind": .string(remote ? "remote" : "local"), "name": .string("checkout"), "program": .string("claude"),
        "isOwner": .bool(true), "status": .string("running"), "attention": .bool(false), "hidden": .bool(false), "working": .bool(false),
        "connectionState": .string(remote ? "connected" : "local"), "sharedWith": .array([]), "shownFace": .string("terminal"),
    ]
    fields["canvas"] = canvas.map(JSONValue.object)
    fields.merge(overrides) { _, value in value }
    return try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode(fields))
}

private let canvasNotes = CanvasItem(key: "notes.txt", name: "notes.txt", kind: .document, view: .text, revision: 1, bytes: 4, changed: 1)

@Test func `Notes rejects a stale chat recipient`() throws {
    func chat(_ changes: [String: JSONValue]) throws -> RuntimeSession {
        let fields: [String: JSONValue] = ["face": .string("chat"), "shownFace": .string("chat")]
        return try canvasTerminal(canvas: nil, overrides: fields.merging(changes) { _, value in value })
    }
    let original = try chat([:])
    let id = try #require(NotesTarget.list([original], dosiLine: nil, dosiWorking: false).first?.id)
    #expect(NotesTarget.session(for: id, in: [original]) == original)
    for change: [String: JSONValue] in [
        ["incarnationId": .string("replacement")], ["program": .string("codex")],
        ["isOwner": .bool(false)], ["hidden": .bool(true)], ["shownFace": .string("terminal")],
    ] {
        let current = try chat(change)
        #expect(NotesTarget.session(for: id, in: [current]) == nil)
    }
}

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

@Test func `a recovered page keeps its chat link while Finder opens the saved copy`() throws {
    let key = "/tmp/report.html"
    let file: JSONValue = .object([
        "key": .string(key), "name": .string("report.html"), "kind": .string("page"), "recoveredPath": .string("/saved/page.html"),
        "revision": .uint(1), "bytes": .uint(120), "changed": .uint(1),
    ])
    let canvas = try #require(try canvasTerminal(canvas: ["items": .array([file])]).canvas)
    let tool = DosiTool(action: .show, target: DosiTarget(kind: .file, value: key), text: nil, status: .done, output: nil)
    #expect(canvas.shown(by: tool)?.key == key)
    #expect(canvas.shown(key)?.key == key)
    #expect(canvas.items.first?.filePath == "/saved/page.html")
    #expect(canvasNotes.filePath == canvasNotes.key)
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
@Test(.timeLimit(.minutes(1))) func `closing a canvas stops its file read but leaves a concurrent copy alive`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let session = "01992e43-53db-7040-8e02-f6ebf4149b28"
    let closed = Task { try await store.content(of: canvasNotes, in: session) }
    let cancelled = try await log.next("canvas.request")
    closed.cancel()
    await #expect(throws: CancellationError.self) { try await closed.value }

    let viewer = Task.immediate { @MainActor in try await store.content(of: canvasNotes, in: session) }
    let request = try await log.next("canvas.request")
    let copy = Task.immediate { @MainActor in try await store.content(of: canvasNotes, in: session) }
    viewer.cancel()
    try commands.receive(canvasEvent("canvas.error", fields: [
        "operation": .string("canvas.request"), "requestId": .string(#require(cancelled["requestId"] as? String)),
        "message": .string("Old read failed"),
    ]))
    let data = Data("copy".utf8)
    try commands.receive(canvasEvent("canvas.result", fields: [
        "operation": .string("canvas.request"), "requestId": .string(#require(request["requestId"] as? String)),
        "answer": .object([
            "answer": .string("part"), "key": .string(canvasNotes.key), "revision": .uint(1),
            "offset": .uint(0), "total": .uint(4), "data": .string(data.base64EncodedString()),
        ]),
    ]))
    #expect(try await copy.value.data == data)
    await #expect(throws: CancellationError.self) { try await viewer.value }
    #expect(log.take("canvas.request") == nil)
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
@Test func `canvas prompts exclude terminal control characters`() throws {
    let session = try canvasTerminal(canvas: ["sequence": .uint(1), "items": .array([canvasItem("plan.md", changed: 1)])])
    let shown = try #require(session.canvas?.shown.first)
    let prompt = CanvasQuestion.about(shown, words: " round\neach\u{1B}[2J line\r")
    #expect(prompt.contains("/tmp/work/plan.md") && prompt.contains("round") && prompt.contains("line"))
    #expect(prompt.rangeOfCharacter(from: .controlCharacters) == nil)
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

@MainActor
private struct DesktopRequests {
    let log: ProjectCommandLog
    let commands: CommandSink
    let run = "01992e43-53db-7040-8e02-f6ebf4149b30"

    init() {
        let log = ProjectCommandLog()
        self.log = log
        commands = CommandSink { data in
            RuntimeContract.verify(data)
            log.append(data)
            return 0
        }
    }

    func next(_ action: String, _ fields: [String: JSONValue] = [:]) async throws -> String {
        let request = try await log.next("canvas.request")
        let body = try #require(request["request"] as? [String: Any])
        #expect(body["type"] as? String == "desktop")
        let data = try JSONSerialization.data(withJSONObject: #require(body["intent"]))
        var expected = fields
        expected["do"] = .string(action)
        #expect(try JSONDecoder().decode([String: JSONValue].self, from: data) == expected)
        return try #require(request["requestId"] as? String)
    }

    func answer(_ id: String, phase: String, generation: UInt64 = 1, _ values: [String: JSONValue] = [:]) throws {
        let mine = phase == "human" || phase == "live"
        var state: [String: JSONValue] = [
            "phase": .string(phase), "generation": .uint(generation), "mine": .bool(mine),
            "canResume": .bool(mine), "inputGeneration": .uint(phase == "human" ? generation : generation + 1),
            "watchable": .bool(true), "watching": .array([]),
        ]
        if phase != "idle" {
            state["run"] = .string(run)
            state["revision"] = .uint(generation)
        }
        state.merge(values) { _, new in new }
        try commands.receive(canvasEvent("canvas.result", fields: [
            "operation": .string("canvas.request"), "requestId": .string(id), "answer": .object(["state": .object(state)]),
        ]))
    }

    func turn(_ number: Int64) -> [String: JSONValue] {
        ["run": .string(run), "generation": .int(number)]
    }

    func wait(_ ready: @escaping @MainActor () -> Bool) async {
        for await done in Observations({ ready() }) where done { return }
    }
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `a lost window state reply is retried without replaying an old grant`() async throws {
    let host = DesktopRequests()
    let store = CanvasStore(commands: host.commands)
    let control = try store.desktop(canvasTerminal(canvas: ["desktopRevision": .uint(1)], remote: true))
    let lost = try await host.next("state")
    host.commands.abandonPending()
    let retry = try await host.next("state")
    try host.answer(lost, phase: "human")
    #expect(control.state == nil)
    try host.answer(retry, phase: "agent")
    await host.wait { control.state?.phase == .agent }
    #expect(control.failure == nil && !control.watching)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `a burst of window revisions skips obsolete writer grants and stops reading on release`() async throws {
    let host = DesktopRequests()
    let store = CanvasStore(commands: host.commands)
    let control = try store.desktop(canvasTerminal(canvas: ["desktopRevision": .uint(1)], remote: true))
    let first = try await host.next("state")
    for revision in 2 ... 8 {
        try store.observe([canvasTerminal(canvas: ["desktopRevision": .uint(UInt64(revision))], remote: true)])
    }
    try host.answer(first, phase: "human")
    let last = try await host.next("state")
    #expect(control.state == nil && !control.feed.shared)
    try #require(host.log.take("canvas.request") == nil)
    try host.answer(last, phase: "agent", generation: 8)
    await host.wait { control.state?.generation == 8 }
    control.watch()
    #expect(control.watching && control.feed.shared)
    try store.observe([canvasTerminal(canvas: nil, remote: true)])
    #expect(!control.watching && !control.feed.shared && control.state == nil)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `Takeover opens without agent activity and typed follow ups use the pointed control`() async throws {
    let host = DesktopRequests()
    let store = CanvasStore(commands: host.commands)
    let control = try store.desktop(canvasTerminal(canvas: nil))
    let ready = Task { await control.checkDecisions() }
    try await host.answer(host.next("liveReady"), phase: "idle", ["decisions": .bool(true)])
    await ready.value
    control.startTakeover(.copilot, front: (42, 55))
    let launch = try await host.next("liveWindow", ["pid": .int(42), "window": .int(55)])
    try host.answer(launch, phase: "live", ["localWindow": .int(55), "canResume": .bool(false)])
    await host.wait { !control.changing }
    let live = try #require(control.takeover)
    #expect(!control.usingMicrophone)
    var previous: JSONValue?
    for (index, words) in ["Where is Show icons?", "Turn it on"].enumerated() {
        live.submit(words)
        let reference = "target-\(index + 1)-1-2"
        let item = JSONValue.object(["reference": .string(reference), "label": .string("Show icons"), "kind": .string("toggle")])
        var read = host.turn(1)
        read["words"] = .string(words)
        read["previous"] = previous
        try await host.answer(host.next("liveRead", read), phase: "live", ["controls": .array([item]), "choice": .string(reference)])
        var fields = host.turn(1)
        fields["reference"] = .string(reference)
        try await host.answer(host.next("liveAct", fields), phase: "live", ["result": .string(index == 0 ? "pointed" : "verified")])
        await host.wait { live.feedback != .checking }
        previous = item
    }
    live.close()
    try await host.answer(host.next("stop", ["run": .string(host.run)]), phase: "idle")
    #expect(!control.usingMicrophone && control.takeover == nil)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `steering cancels a pending match and Stop keeps the command bar open`() async throws {
    let host = DesktopRequests()
    let store = CanvasStore(commands: host.commands)
    let control = try store.desktop(canvasTerminal(canvas: nil))
    let ready = Task { await control.checkDecisions() }
    try await host.answer(host.next("liveReady"), phase: "idle", ["decisions": .bool(true)])
    await ready.value
    control.startTakeover(.copilot, front: (42, 55))
    let launch = try await host.next("liveWindow", ["pid": .int(42), "window": .int(55)])
    try host.answer(launch, phase: "live", ["localWindow": .int(55), "canResume": .bool(false)])
    await host.wait { !control.changing }
    let live = try #require(control.takeover)
    live.submit("Start the video")
    var query = host.turn(1)
    query["words"] = .string("Start the video")
    let item = JSONValue.object(["reference": .string("old"), "label": .string("Play"), "kind": .string("button")])
    try await host.answer(host.next("liveRead", query), phase: "live", ["target": .string("start the video"), "controls": .array([item])])
    var match = host.turn(1)
    match["basis"] = .string("old")
    let pending = try await host.next("liveChoose", match)
    live.editing()
    #expect(live.feedback == .ready)
    try host.answer(pending, phase: "live", ["choice": .string("old")])
    live.submit("Stop")
    try await host.answer(host.next("liveRead", host.turn(1)), phase: "live")
    #expect(control.takeover === live && live.feedback == .ready)
    live.submit("Stop control")
    try await host.answer(host.next("stop", ["run": .string(host.run)]), phase: "idle")
    #expect(control.takeover == nil && host.log.take("canvas.request") == nil)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `live speech starts directly on a watched target and does not replay on exit`() async throws {
    final class Input: TakeoverInput {
        func start(_ live: Takeover) { live.started() }
        func settle() async {}
        func stop() {}
    }
    let host = DesktopRequests()
    let store = CanvasStore(commands: host.commands)
    let session = try canvasTerminal(canvas: ["desktopRevision": .uint(1)])
    let control = store.desktop(session)
    try await host.answer(host.next("state"), phase: "agent")
    await host.wait { control.state?.phase == .agent }
    #expect(!control.usingMicrophone)

    let ready = Task { await control.checkDecisions() }
    try await host.answer(host.next("liveReady"), phase: "idle", ["decisions": .bool(true)])
    await ready.value
    control.startTakeover(.copilot)
    try await host.answer(host.next("liveStart", host.turn(1)), phase: "live", generation: 2)
    await host.wait { !control.changing }
    let voice = try #require(control.takeover)
    voice.listen(Input())
    #expect(store.usingMicrophone)
    let button = JSONValue.object(["reference": .string("a"), "label": .string("Play"), "kind": .string("button")])
    for (index, words) in ["Play", "Start the video"].enumerated() {
        let now = Date()
        let start = Double(index)
        voice.hear(TalkResult(words: words, final: true, start: start, end: start + 0.5), at: now)
        voice.tick(at: now + 0.4)
        var query = host.turn(2)
        query["words"] = .string(words)
        var reply: [String: JSONValue] = ["controls": .array([button])]
        if index == 0 {
            reply["choice"] = .string("a")
        } else {
            query["previous"] = button
            reply["target"] = .string(words.lowercased())
        }
        try await host.answer(host.next("liveRead", query), phase: "live", generation: 2, reply)
        if index == 1 {
            var fields = host.turn(2)
            fields["basis"] = .string("a")
            try await host.answer(host.next("liveChoose", fields), phase: "live", generation: 2, ["choice": .string("a")])
        }
        var press = host.turn(2)
        press["reference"] = .string("a")
        try await host.answer(host.next("liveAct", press), phase: "live", generation: 2, ["result": .string("sent")])
        await host.wait { voice.feedback == .sent("Play") }
    }
    voice.close()
    #expect(!voice.listening && !store.usingMicrophone)
    try await host.answer(host.next("resume", host.turn(2)), phase: "agent", generation: 3)
    await host.wait { control.state?.generation == 3 }
    #expect(control.state?.phase == .agent && control.takeover == nil)
    #expect(host.log.take("canvas.request") == nil)
}

@MainActor
@Test(.timeLimit(.minutes(1)), arguments: [true, false])
func `a failed Takeover keeps its reason across window teardown and a late state reply`(endsFirst: Bool) async throws {
    let host = DesktopRequests()
    let store = CanvasStore(commands: host.commands)
    let control = try store.desktop(canvasTerminal(canvas: nil))
    let ready = Task { await control.checkDecisions() }
    try await host.answer(host.next("liveReady"), phase: "idle", ["decisions": .bool(true)])
    await ready.value
    control.startTakeover(.copilot, front: (22, 33))
    let pending = try await host.next("liveWindow", ["pid": .int(22), "window": .int(33)])
    try store.observe([canvasTerminal(canvas: ["desktopRevision": .uint(1)])])
    let reading = try await host.next("state")
    if endsFirst { try store.observe([canvasTerminal(canvas: nil)]) }
    try host.answer(pending, phase: "idle", ["result": .string("target_gone")])
    await host.wait { !control.changing }
    let reason = try #require(control.failure)
    try host.answer(reading, phase: "starting")
    if !endsFirst {
        let fresh = try await host.next("state")
        #expect(control.state?.run == nil && control.failure == reason)
        try store.observe([canvasTerminal(canvas: nil)])
        try host.answer(fresh, phase: "idle")
    }
    #expect(control.failure == reason)
    #expect(control.state == nil && control.takeover == nil)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `a delayed launch cannot replace a newer window or turn on speech`() async throws {
    let host = DesktopRequests()
    let store = CanvasStore(commands: host.commands)
    let control = try store.desktop(canvasTerminal(canvas: nil))
    let ready = Task { await control.checkDecisions() }
    try await host.answer(host.next("liveReady"), phase: "idle", ["decisions": .bool(true)])
    await ready.value
    control.startTakeover(.copilot, front: (22, 33))
    let pending = try await host.next("liveWindow", ["pid": .int(22), "window": .int(33)])
    try store.observe([canvasTerminal(canvas: ["desktopRevision": .uint(3)])])
    try await host.answer(host.next("state"), phase: "live", generation: 3)
    await host.wait { control.state?.generation == 3 }
    try host.answer(pending, phase: "live", ["localWindow": .int(33)])
    await host.wait { !control.changing }
    #expect(control.state?.generation == 3 && control.takeover == nil && !control.usingMicrophone)
}

@Test func `window speech never falls back to tentative words or replays late finals`() {
    var turn = WindowPhrase()
    let now = Date()
    _ = turn.hear(TalkResult(words: "Play", final: false, start: 0, end: 1), at: now)
    #expect(turn.tick(at: now + 0.5) == .settle)
    _ = turn.hear(TalkResult(words: "", final: true, start: 0, end: 1), at: now + 0.6)
    #expect(turn.tick(at: now + 2.5) == .discard)
    _ = turn.sound(through: 1.5, at: now + 3)
    _ = turn.hear(TalkResult(words: "Play", final: true, start: 1, end: 1.2), at: now + 3.1)
    #expect(turn.tick(at: now + 3.5) == .settle)
    #expect(turn.tick(at: now + 5.5) == .discard)
    for i in [3.0, 4.0] {
        let result = TalkResult(words: "Play", final: true, start: i, end: i + 0.5)
        let began = turn.hear(result, at: now + i + 3)
        #expect(began)
        #expect(turn.tick(at: now + i + 3.5) == .commit("Play"))
        let replayed = turn.hear(result, at: now + i + 3.6)
        #expect(!replayed)
    }
}

@Test func `a voice action needs final words covering the last sound but not trailing silence`() {
    let now = Date()
    for lastSound in [1.9, 2.3] {
        var turn = WindowPhrase()
        _ = turn.sound(through: lastSound, at: now)
        _ = turn.hear(TalkResult(words: "Press play", final: false, start: 0, end: 2.36), at: now + 0.2)
        _ = turn.hear(TalkResult(words: "Press play.", final: true, start: 0.9, end: 2.1), at: now + 0.38)
        let result = turn.tick(at: now + 0.4)
        #expect(result == (lastSound < 2.1 ? .commit("Press play.") : .settle))
    }
}

@Test func `window annotations never decode as a screen state or an input grant`() throws {
    let data = Data(#"{"windowMark":{"x":8,"y":7,"width":21,"height":13,"action":"point","step":2,"note":"Here","verified":false}}"#.utf8)
    guard case let .windowMark(marker?) = try JSONDecoder().decode(ScreenMessage.self, from: data),
          case .windowMark(nil) = try JSONDecoder().decode(ScreenMessage.self, from: Data(#"{"windowMark":null}"#.utf8))
    else {
        Issue.record("Expected a transient scoped annotation and its removal")
        return
    }
    #expect(marker.note == "Here")
}
