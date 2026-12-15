import Foundation
import KodosiBridge
import Testing

@MainActor
@Test func `a project post never becomes part of the next draft while awaiting confirmation`() throws {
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
    state.message = "First\nmessage"
    projects.post(in: project)
    let command = try #require(log.take("project.act"))
    let id = try #require(command["requestId"] as? String)
    #expect(state.pendingPost?.id == id)
    #expect(state.pendingPost?.text == "First\nmessage")
    #expect(state.message.isEmpty)
    state.message += "Second message"
    let snapshot: [String: Any] = [
        "type": "project.snapshot", "accountUserId": "owner", "accountEpoch": 1,
        "content": [
            "projectId": project, "replacements": [], "clearedPosition": 0, "hasOlder": false,
            "historyTrimmed": false, "tasks": [], "repositories": [],
            "messages": [["id": id, "authorId": "owner", "authorName": "Alex", "position": 1, "text": "First\nmessage",
                          "createdAt": "2026-12-14T10:00:00Z", "deleted": false]],
        ] as [String: Any],
    ]
    try projects.receive(JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: snapshot)))
    let confirmed = try #require(projects.snapshots[project])
    #expect(state.displayedMessages(confirmed.messages).map(\.id) == [id])
    #expect(state.message == "Second message")
    projects.post(in: project)
    let second = try #require(log.take("project.act")?["requestId"] as? String)
    let answer: [String: Any] = [
        "type": "project.result", "operation": "project.act", "requestId": id, "itemId": id,
        "accountUserId": "owner", "accountEpoch": 1, "projectId": project,
    ]
    let event = try JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: answer))
    #expect(commands.receive(event) == .caller)
    #expect(state.pendingPost?.id == second)
    #expect(state.displayedMessages(confirmed.messages).map(\.text) == ["First\nmessage", "Second message"])
}

@MainActor
@Test(arguments: ["", "New words"])
func `a refused project post keeps both the original and any newer draft`(_ next: String) throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    commands.setAccount(userId: "owner", epoch: 1)
    let projects = ProjectStore(commands: commands)
    projects.reset(userId: "owner")
    let project = UUIDv7.generate()
    let state = projects.view(project)
    let original = "  First\nmessage\n"
    state.message = original
    projects.post(in: project)
    let id = try #require(log.take("project.act")?["requestId"] as? String)
    state.message = next
    let answer: [String: Any] = [
        "type": "project.error", "operation": "project.act", "requestId": id, "message": "Offline",
        "accountUserId": "owner", "accountEpoch": 1, "projectId": project,
    ]
    let event = try JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: answer))
    #expect(commands.receive(event) == .caller)
    #expect(!state.sending)
    #expect(state.message == (next.isEmpty ? original : next))
    #expect(state.returnedPost?.text == (next.isEmpty ? nil : original))
    #expect((state.returnedPost?.reason ?? state.failure) == "Offline")
}

@MainActor
@Test func `dosi composer retains refused files and never attaches them to standalone messages`() async throws {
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
        var payload: [String: Any] = try [
            "type": error == nil ? "dosi.result" : "dosi.error", "operation": "dosi.send",
            "requestId": #require(request["requestId"]), "accountUserId": NSNull(), "accountEpoch": 0,
        ]
        payload["message"] = error
        let event = try JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: payload))
        #expect(commands.receive(event) == .caller)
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
@Test func `account change cancels pending mutation`() async throws {
    var sent = false
    let commands = CommandSink()
    commands.transport = { _ in
        MainActor.assumeIsolated { sent = true }
        return 0
    }
    commands.setAccount(userId: "owner", epoch: 1)
    let request = Task { try await commands.request("session.rename", ["requestId": .string("mine")]) }
    for _ in 0 ..< 100 where !sent {
        await Task.yield()
    }
    commands.setAccount(userId: nil, epoch: 2)
    await #expect(throws: RuntimeError.accountChanged) { try await request.value }
    let message = "The session or the account changed. Try again."
    func delivery(_ operation: String, _ id: String) throws -> CommandSink.Delivery {
        let fields: [String: JSONValue] = [
            "type": .string("session.error"), "operation": .string(operation), "requestId": .string(id),
            "accountEpoch": .uint(2), "accountUserId": .null, "message": .string(message),
        ]
        return try commands.receive(JSONDecoder().decode(RuntimeEvent.self, from: JSONEncoder().encode(fields)))
    }
    #expect(try delivery("session.close", "mine") == .app)
    #expect(try delivery("session.rename", "other") == .app)
    #expect(try delivery("session.rename", "mine") == .caller)

    var current: Result<RuntimeEvent, any Error>?
    commands.request("session.rename", ["requestId": .string("current")]) { current = $0 }
    #expect(try delivery("session.rename", "current") == .caller)
    let result = try #require(current)
    #expect(throws: RuntimeError.operation(message)) { try result.get() }
}
