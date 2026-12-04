import Foundation
import KodosiBridge
import Testing

@MainActor
@Test func `account change cancels pending mutation`() async {
    var sent = false
    let commands = CommandSink()
    commands.transport = { _ in
        MainActor.assumeIsolated { sent = true }
        return 0
    }
    commands.setAccount(userId: "owner", epoch: 1)
    let request = Task { try await commands.request("session.rename") }
    for _ in 0 ..< 100 where !sent {
        await Task.yield()
    }
    commands.setAccount(userId: nil, epoch: 2)
    await #expect(throws: RuntimeError.accountChanged) { try await request.value }
}
