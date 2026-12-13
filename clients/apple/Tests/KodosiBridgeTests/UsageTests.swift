import Foundation
@testable import KodosiBridge
import Testing

@Test func `usage keeps different periods for the same scope`() throws {
    let data = Data(#"""
    [
        {"scope":"Fast","minutes":15,"level":"near","used":99,"resetsAtMs":1},
        {"scope":"Fast","minutes":10080,"level":"normal","used":25}
    ]
    """#.utf8)
    let limits = try JSONDecoder().decode([UsageLimit].self, from: data)
    #expect(Set(limits.map(\.id)).count == 2)
    #expect(limits[0].window.contains("15"))
    #expect(limits[0].spoken.contains("15"))
    #expect(limits[1].window != limits[0].window)
    #expect(UsageLimit.nearest(of: limits) == limits[1])
}

@MainActor
@Test func `a replacement sign-in cannot inherit usage under the same account name`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let launcher = LauncherState(commands: commands)
    func reply(_ request: [String: Any], _ result: [String: Any]) throws {
        let event: [String: Any] = try [
            "type": "provider.result", "operation": #require(request["type"]), "requestId": #require(request["requestId"]),
            "accountUserId": NSNull(), "accountEpoch": 0, "result": result,
        ]
        let data = try JSONSerialization.data(withJSONObject: event)
        #expect(try commands.receive(JSONDecoder().decode(RuntimeEvent.self, from: data)) == .caller)
    }
    func signIn(_ identity: String) async throws {
        let refresh = Task { await launcher.refresh(force: true) }
        let info: [String: Any] = [
            "agent": "codex", "program": "codex", "installed": true, "install": "",
            "accounts": [
                ["name": "default", "identity": identity, "command": "codex"],
                ["name": "work", "identity": "office", "command": "codex-work"],
            ],
            "addsAccounts": true, "reportsUsage": true, "permissions": [], "outputs": [],
            "defaultPermissions": "ask", "defaultOutput": "standard", "fast": true, "chat": true, "ownChat": false, "dosi": true,
        ]
        try await reply(log.next("provider.agents"), ["agents": [info], "choice": ["picks": [], "viewChosen": false]])
        await refresh.value
        #expect(launcher.catalog?.agents.first?.accounts.first?.identity == identity)
    }
    func answer(_ request: [String: Any], used: Int) throws {
        let account: [String: Any] = [
            "agent": "codex", "account": "default", "readAtMs": 1,
            "limits": [["level": "normal", "used": used, "minutes": 300]],
        ]
        var work = account
        work["account"] = "work"
        try reply(request, ["accounts": [account, work]])
    }

    #expect(launcher.usageSourceID == nil)
    try await signIn("one")
    let source = try #require(launcher.usageSourceID)
    let initial = Task { await launcher.refreshUsage() }
    try await answer(log.next("provider.usage"), used: 75)
    await initial.value
    #expect(launcher.usage(of: "codex", account: "default")?.limits.first?.used == 75)

    try await signIn("one")
    #expect(launcher.usageSourceID == source)
    let pending = Task { await launcher.refreshUsage() }
    let stale = try await log.next("provider.usage")
    try await signIn("two")
    #expect(launcher.usageSourceID != source)
    #expect(launcher.usage(of: "codex", account: "default") == nil)
    #expect(launcher.usage(of: "codex", account: "work")?.limits.first?.used == 75)
    let current = Task { await launcher.refreshUsage() }
    let fresh = try await log.next("provider.usage")
    try answer(stale, used: 79)
    await pending.value
    #expect(launcher.usage(of: "codex", account: "default") == nil)
    #expect(launcher.usage(of: "codex", account: "work")?.limits.first?.used == 75)

    #expect(launcher.loadingUsage)
    try answer(fresh, used: 2)
    await current.value
    #expect(launcher.usage(of: "codex", account: "default")?.limits.first?.used == 2)
}
