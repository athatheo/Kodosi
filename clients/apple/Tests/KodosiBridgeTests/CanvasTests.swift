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
