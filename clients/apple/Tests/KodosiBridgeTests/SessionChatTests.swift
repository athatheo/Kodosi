import Foundation
@testable import KodosiBridge
import KodosiKit
import Testing

@MainActor
@Test func `a change that went missing makes the chat ask its computer for the chat again`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }

    try await runtime.open()
    try runtime.send(#"{"snapshot":{"revision":2,"state":"idle","facts":{},"items":[]}}"#)
    try runtime.send(#"{"update":{"revision":4,"changes":[{"change":"item","item":{"id":"i5","at":5,"body":{"kind":"text","text":"Late"}}}]}}"#)

    #expect(runtime.chat.items.isEmpty)
    #expect(runtime.chat.linked == false)
    let closed = try await runtime.closed()
    #expect(closed == runtime.pipe)
    try await runtime.open()
    try runtime.send(#"{"snapshot":{"revision":4,"state":"idle","facts":{},"items":[{"id":"i5","at":5,"body":{"kind":"text","text":"Late"}}]}}"#)
    #expect(runtime.chat.items.map(\.id) == ["i5"])
}

@MainActor
@Test func `a question that the host still asks after a break of the pipe takes an answer again`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }
    let asking = #"""
    {"snapshot":{"revision":1,"state":"asking","facts":{},"items":[],"asks":[{"id":"a1","item":"i2","body":{"kind":"permission",
      "tool":{"name":"Bash","kind":"command","state":"asking","target":"make test"}}}]}}
    """#

    try await runtime.open()
    try runtime.send(asking)
    try runtime.chat.answer(#require(runtime.chat.question), .allow)
    #expect(runtime.chat.question == nil)
    try runtime.lose()
    try runtime.reopen()
    try runtime.send(asking)

    #expect(runtime.chat.question?.id == "a1")
}

@MainActor
@Test func `a message keeps the agents that it names apart from its words, and a hand-off says whose work it hands over`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }

    try await runtime.open()
    try runtime.send(#"""
    {"snapshot":{"revision":1,"state":"idle","facts":{},"items":[
      {"id":"i1","at":1,"body":{"kind":"person","text":"Ask @Timber Elk for the schema.","mentions":[{"name":"Timber Elk","agent":"copilot"}]}},
      {"id":"i2","at":2,"body":{"kind":"person","text":"","handoff":{"name":"Timber Elk"}}}],
     "queued":[{"id":"q1","text":"","handoff":{"name":"Timber Elk","agent":"copilot"}}],
     "peers":[{"terminal":"t2","name":"Timber Elk","agent":"copilot","place":"site"}]}}
    """#)

    let said = runtime.chat.items.compactMap { item -> ChatSaid? in
        if case let .person(said, _) = item.body {
            return said
        }
        return nil
    }
    #expect(said.map(\.text) == ["Ask @Timber Elk for the schema.", ""])
    #expect(said.map { $0.mentions.map(\.agent) } == [["copilot"], []])
    #expect(said.map { $0.handoff?.name } == [nil, "Timber Elk"])
    #expect(runtime.chat.queued.first?.said.handoff?.agent == "copilot")
    #expect(runtime.chat.peers.map(\.place) == ["site"])
    try runtime.send(#"{"update":{"revision":2,"changes":[{"change":"peers","peers":[]}]}}"#)
    #expect(runtime.chat.peers.isEmpty)
}

@MainActor
@Test func `a message keeps its words and its id until the chat takes it, and says why when it did not go`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }
    try await runtime.open()
    try runtime.send(#"{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}"#)
    runtime.chat.draft = "Fix the login test"
    let unknown = "Kodosi does not know whether the message arrived. Look at the chat before you send it again."

    #expect(runtime.chat.submit())
    let lost = try await runtime.next("chat.send")
    #expect(lost["text"] as? String == "Fix the login test")
    #expect(runtime.chat.draft == "Fix the login test")
    try await runtime.answer(lost, failure: unknown)
    #expect(runtime.chat.draft == "Fix the login test")
    #expect(runtime.chat.refusal == .said(unknown))

    #expect(runtime.chat.submit())
    let again = try await runtime.next("chat.send")
    #expect(again["messageId"] as? String == lost["messageId"] as? String)
    try await runtime.answer(again, failure: unknown)

    runtime.chat.draft = "Fix the login test now"
    #expect(runtime.chat.submit())
    let edited = try await runtime.next("chat.send")
    #expect(edited["messageId"] as? String != lost["messageId"] as? String)
    try await runtime.answer(edited)
    #expect(runtime.chat.draft.isEmpty)
    #expect(runtime.chat.refusal == nil)

    runtime.chat.draft = "Fix the login test now"
    #expect(runtime.chat.submit())
    let next = try await runtime.next("chat.send")
    #expect(next["messageId"] as? String != edited["messageId"] as? String)
}

@MainActor
@Test func `a file goes with the message as it is, and a copy of one stays until the chat took the message`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }
    try await runtime.open()
    try runtime.send(#"{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}"#)
    let notes = FileManager.default.temporaryDirectory.appending(path: "notes-\(UUID().uuidString).txt")
    try Data("Fix the login test".utf8).write(to: notes)
    defer { try? FileManager.default.removeItem(at: notes) }

    runtime.chat.attach(file: { notes }, copied: false)
    runtime.chat.attach(file: { try await FileCopy.make(of: notes) }, copied: true)
    for _ in 0 ..< 500 where runtime.chat.preparing > 0 {
        try await Task.sleep(for: .milliseconds(2))
    }
    let copy = try #require(runtime.chat.files.last?.url)
    #expect(runtime.chat.files.map(\.name) == [notes.lastPathComponent, notes.lastPathComponent])

    #expect(runtime.chat.submit())
    let lost = try await runtime.next("chat.send")
    #expect(lost["files"] as? [String] == [notes.path, copy.path])
    #expect((lost["pictures"] as? [String])?.isEmpty == true)
    try await runtime.answer(lost, failure: "The chat did not take the message.")
    #expect(FileManager.default.fileExists(atPath: copy.path))

    #expect(runtime.chat.submit())
    let again = try await runtime.next("chat.send")
    #expect(again["files"] as? [String] == [notes.path, copy.path])
    try await runtime.answer(again)
    #expect(runtime.chat.files.isEmpty)
    #expect(!FileManager.default.fileExists(atPath: copy.path))
    #expect(FileManager.default.fileExists(atPath: notes.path))
}

@MainActor
private final class ChatRuntime {
    let chat: SessionChat
    private(set) var pipe: String?
    private let commands = CommandSink()
    private let store: CanvasStore
    private let log = ProjectCommandLog()
    private var sequence: UInt64 = 0

    init() {
        let log = log
        commands.transport = { data in
            RuntimeContract.verify(data)
            log.append(data)
            return Int32(KODOSI_FFI_OK)
        }
        commands.setAccount(userId: "user-1", epoch: 1)
        store = CanvasStore(commands: commands)
        chat = store.chat("terminal")
    }

    func open() async throws {
        let opening = try await log.next("document.open")
        #expect(opening["key"] as? String == "chat")
        try deliver("document.result", ["requestId": opening["requestId"] ?? "", "operation": "document.open"])
        pipe = try #require(opening["pipe"] as? String)
        try reopen()
    }

    func reopen() throws {
        sequence = 0
        try deliver("document.opened", ["pipe": pipe ?? ""])
    }

    func lose() throws {
        try deliver("document.lost", ["pipe": pipe ?? ""])
    }

    func closed() async throws -> String? {
        try await log.next("document.close")["pipe"] as? String
    }

    func next(_ type: String) async throws -> [String: Any] {
        try await log.next(type)
    }

    /// Answers `command` as the runtime does, and waits until the chat has heard the answer.
    func answer(_ command: [String: Any], failure: String? = nil) async throws {
        var fields: [String: Any] = ["requestId": command["requestId"] ?? "", "operation": command["type"] ?? ""]
        fields["message"] = failure
        try deliver(failure == nil ? "chat.result" : "chat.error", fields)
        for _ in 0 ..< 500 where chat.sending {
            try await Task.sleep(for: .milliseconds(2))
        }
    }

    func send(_ frame: String) throws {
        let data = try JSONSerialization.data(withJSONObject: JSONSerialization.jsonObject(with: Data(frame.utf8)))
        try deliver("document.frame", ["pipe": pipe ?? "", "sequence": sequence, "more": false, "data": data.base64EncodedString()])
        sequence += 1
    }

    private func deliver(_ type: String, _ fields: [String: Any]) throws {
        var payload = fields
        payload["type"] = type
        payload["accountUserId"] = "user-1"
        payload["accountEpoch"] = 1
        let event = try JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: payload))
        commands.receive(event)
        store.receive(event)
    }
}
