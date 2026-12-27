import Foundation
@testable import KodosiBridge
import Testing

@Test func `an earlier page cannot put messages back after account deletion`() throws {
    func page(purge: UInt64, messages: [JSONValue], hasOlder: Bool) throws -> ProjectSnapshot {
        let page: JSONValue = [
            "projectId": "room", "lastMessagePurgeSequence": .uint(purge), "messages": .array(messages),
            "replacements": [], "clearedPosition": .uint(0), "hasOlder": .bool(hasOlder),
            "historyTrimmed": false, "tasks": [], "repositories": [],
        ]
        return try JSONDecoder().decode(ProjectSnapshot.self, from: JSONEncoder().encode(page))
    }
    let old = try page(purge: 0, messages: [[
        "id": "removed", "position": .uint(1), "authorId": "gone", "authorName": "Alex",
        "text": "No longer shared", "createdAt": "2026-12-14T10:00:00Z", "deleted": false,
    ]], hasOlder: true)
    let fresh = try page(purge: 2, messages: [], hasOlder: false)
    let result = old.with(fresh).with(old)
    #expect(result.messages.isEmpty)
    #expect(!result.hasOlder)
}

@MainActor
@Test func `an earlier page at a superseded position cannot skip surviving messages`() async throws {
    UnsentWords.rule = draftRule
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let project = UUIDv7.generate()
    let projects = ProjectStore(commands: commands)
    func page(_ type: String, _ position: Int, purge: Int, more: Bool) throws {
        let message: [String: Any] = [
            "position": position, "id": "m\(position)", "authorId": "owner", "authorName": "Jo",
            "text": "Kept", "createdAt": "2026-12-15T09:30:00Z", "deleted": false,
        ]
        let content: [String: Any] = [
            "projectId": project, "lastMessagePurgeSequence": purge, "messages": [message],
            "replacements": [], "clearedPosition": 0, "hasOlder": more, "historyTrimmed": false, "tasks": [], "repositories": [],
        ]
        try projects.receive(pipeEvent(type, ["content": content]))
    }
    try page("project.snapshot", 101, purge: 0, more: true)
    let read = Task { try await projects.read(project, before: 101) }
    let request = try await log.next("project.act")
    try page("project.snapshot", 201, purge: 301, more: true)
    try page("project.earlier", 1, purge: 301, more: false)
    try commands.receive(pipeEvent("command.done", ["requestId": #require(request["requestId"] as? String), "operation": "project.act"]))
    try await read.value
    let result = try #require(projects.snapshots[project])
    #expect(result.messages.map(\.position) == [201])
    #expect(result.hasOlder)
}

@MainActor
@Test func `a project post stays one message beside the draft that follows it, whether it arrives or is refused`() throws {
    UnsentWords.rule = draftRule
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        RuntimeContract.verify(data)
        log.append(data)
        return 0
    }
    commands.setAccount(userId: "owner", epoch: 1)
    let projects = ProjectStore(commands: commands)
    projects.reset(userId: "owner")
    let project = UUIDv7.generate()
    let state = projects.view(project)
    let read = try #require(log.take("draft.read")?["requestId"] as? String)
    func event(_ type: String, _ fields: JSONValue) throws -> RuntimeEvent {
        var fields = fields
        fields["type"] = .string(type)
        fields["accountUserId"] = "owner"
        fields["accountEpoch"] = .uint(1)
        return try RuntimeEvent(JSONEncoder().encode(fields))
    }
    func post(_ words: String, next: String) throws -> String {
        state.message = words
        projects.post(in: project)
        let id = try #require(log.take("project.act")?["requestId"] as? String)
        #expect(state.pendingPost?.id == id && state.message.isEmpty)
        state.message = next
        return id
    }
    func answer(_ type: String, _ id: String) throws {
        try commands.receive(event(type, [
            "operation": "project.act", "requestId": .string(id), "message": "Offline",
        ]))
    }

    func kept() -> String? {
        var last: String?
        while let saved = log.take("draft.save") { last = (saved["draft"] as? [String: Any])?["text"] as? String }
        return last
    }

    try commands.receive(event("command.result", ["operation": "draft.read", "requestId": .string(read), "draft": ["text": "Kept"]]))
    #expect(state.message == "Kept")
    let first = try post("First\nmessage", next: "Second message")
    #expect(kept() == "Second message", "the engine keeps the next words while the first are on their way")
    try projects.receive(event("project.snapshot", ["content": [
        "projectId": .string(project), "sequence": .uint(1), "replacements": [], "clearedPosition": .uint(0), "lastMessagePurgeSequence": .uint(0), "hasOlder": false,
        "historyTrimmed": false, "tasks": [], "repositories": [],
        "messages": [[
            "id": .string(first), "authorId": "owner", "authorName": "Alex", "position": .uint(1), "text": "First\nmessage",
            "createdAt": "2026-12-14T10:00:00Z", "deleted": false,
        ]],
    ]]))
    let confirmed = try #require(projects.snapshots[project]).messages
    #expect(state.displayedMessages(confirmed).map(\.id) == [first] && state.message == "Second message")
    let second = try post(state.message, next: "")
    try answer("command.done", first)
    #expect(state.pendingPost?.id == second)
    #expect(state.displayedMessages(confirmed).map(\.text) == ["First\nmessage", "Second message"])

    try answer("command.error", second)
    #expect(!state.sending && state.message == "Second message" && state.returned == "Offline")
    let third = try post("  Third\nmessage\n", next: "New words")
    try answer("command.error", third)
    #expect(state.message == pieces("  Third\nmessage\n", "New words") && state.returned == "Offline")
    #expect(kept() == state.message)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `dosi composer retains refused files and never attaches them to standalone messages`() async throws {
    UnsentWords.rule = draftRule
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        RuntimeContract.verify(data)
        log.append(data)
        return 0
    }
    let dosi = DosiStore(commands: commands)
    let computer = DosiComputer(device: UUID().uuidString, name: "Studio")
    let file = URL(filePath: #filePath)
    dosi.attachments.attach(file: { file }, copied: false)
    await dosi.attachments.prepared()
    let note = Task { try await dosi.send("A note", context: DosiContext(), to: computer) }
    let standalone = try await log.next("dosi.send")
    #expect(standalone["files"] == nil && standalone["pictures"] == nil)
    func reply(to request: [String: Any], error: String? = nil) throws {
        try commands.receive(pipeEvent(error == nil ? "command.done" : "command.error", [
            "operation": "dosi.send", "requestId": #require(request["requestId"]), "message": error ?? "",
        ]))
    }
    try reply(to: standalone)
    try await note.value
    let send = Task { try await dosi.submit(context: DosiContext(), to: computer) }
    let attempted = try await log.next("dosi.send")
    #expect(attempted["text"] as? String == "")
    #expect(attempted["device"] as? String == computer.device)
    #expect(attempted["files"] as? [String] == [file.path])
    #expect(dosi.sending && !dosi.attachments.isEmpty)
    try reply(to: attempted, error: "Offline")
    await #expect(throws: RuntimeError.operation("Offline")) { try await send.value }
    #expect(!dosi.sending && dosi.attachments.files.map(\.url) == [file])
    let retry = Task { try await dosi.submit(context: DosiContext(), to: computer) }
    let retried = try await log.next("dosi.send")
    dosi.draft = "My next message"
    try reply(to: retried)
    #expect(try await retry.value)
    #expect(dosi.attachments.isEmpty && dosi.draft == "My next message")
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `account change cancels pending mutation`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    commands.setAccount(userId: "owner", epoch: 1)
    let request = Task { try await commands.request("session.rename", ["requestId": "mine"]) }
    _ = try await log.next("session.rename")
    commands.setAccount(userId: nil, epoch: 2)
    await #expect(throws: RuntimeError.accountChanged) { try await request.value }
    var current: Result<RuntimeEvent, any Error>?
    commands.request("session.rename", ["requestId": "current"]) { current = $0 }
    for id in ["mine", "current"] {
        try commands.receive(pipeEvent("command.error", ["operation": "session.rename", "requestId": id, "message": id]))
    }
    let result = try #require(current)
    #expect(throws: RuntimeError.operation("current")) { try result.get() }
}
