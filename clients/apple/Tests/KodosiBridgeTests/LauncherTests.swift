import Foundation
import KodosiBridge
import Testing

@MainActor
@Test func `a delayed task reply cannot erase newer work and a restarted host can report its first job`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let launcher = LauncherState(commands: commands, computer: "desktop")
    let poll = "provider.agentTasks"
    func reply(_ request: [String: Any], revision: Int, running: String? = nil) throws {
        let tasks = running.map { [["agent": $0, "kind": "update", "status": "running"]] } ?? []
        let event: [String: Any] = try [
            "type": "provider.result", "operation": #require(request["type"]), "requestId": #require(request["requestId"]),
            "accountUserId": NSNull(), "accountEpoch": 0, "result": ["revision": revision, "tasks": tasks],
        ]
        let data = try JSONSerialization.data(withJSONObject: event)
        #expect(try commands.receive(JSONDecoder().decode(RuntimeEvent.self, from: data)) == .caller)
    }

    let watch = Task { await launcher.watchTasks() }
    defer { watch.cancel() }
    let initial = try await log.next(poll)
    let updating = Task { await launcher.updateAgent("codex") }
    try await reply(log.next("provider.updateAgent"), revision: 8, running: "codex")
    await updating.value
    try reply(initial, revision: 0)
    let next = try await log.next(poll)
    #expect(next["after"] as? Int == 8)
    #expect(launcher.tasks["codex"]?.status == .running)

    let installing = Task { await launcher.installAgent("copilot") }
    let late = try await log.next("provider.installAgent")
    try reply(next, revision: 1, running: "claude")
    let resumed = try await log.next(poll)
    #expect(resumed["after"] as? Int == 1)
    #expect(launcher.tasks["claude"]?.status == .running)
    #expect(launcher.tasks["codex"] == nil)

    try reply(late, revision: 9, running: "copilot")
    await installing.value
    #expect(launcher.tasks["claude"]?.status == .running)
    #expect(launcher.tasks["copilot"] == nil)
}
