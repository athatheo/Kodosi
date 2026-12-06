import Foundation
import KodosiBridge
import Testing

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
