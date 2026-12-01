import AppKit
import Foundation
import KodosiBridge
@testable import KodosiDesktop
import SwiftUI
import Testing

private func launcherApp(_ prefix: String) throws -> (AppDependencies, () -> [[String: JSONValue]]) {
    let defaults = try #require(EphemeralUserDefaults(prefix: prefix))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    var sent: [[String: JSONValue]] = []
    app.commandSink.transport { data in
        if let fields = try? JSONDecoder().decode([String: JSONValue].self, from: data) {
            sent.append(fields)
        }
        return 0
    }
    try app.receive(runtimeReady(epoch: 0, userId: nil))
    return (app, { sent })
}

private let choice: JSONValue = .object([
    "agent": .string("claude"),
    "picks": .array([
        .object(["agent": .string("claude"), "account": .string("work"), "model": .null, "effort": .string("high"), "context": .null,
                 "fast": .bool(true), "chat": .bool(false)]),
    ]),
    "viewChosen": .bool(false),
])

private let catalog: JSONValue = .object([
    "kodosi": .null,
    "choice": choice,
    "agents": .array([
        .object([
            "agent": .string("claude"), "program": .string("claude"), "installed": .bool(true), "install": .string(""),
            "addsAccounts": .bool(true), "reportsUsage": .bool(true),
            "permissions": .array(["ask", "auto", "unrestricted"].map(JSONValue.string)),
            "outputs": .array(["quiet", "standard", "detailed"].map(JSONValue.string)),
            "defaultPermissions": .string("unrestricted"), "defaultOutput": .string("quiet"), "fast": .bool(true), "chat": .bool(true),
            "ownChat": .bool(false), "dosi": .bool(true), "accounts": .array([
                .object(["name": .string("default"), "command": .string("claude"), "identity": .string("ada@example.com"),
                         "folder": .string("~/.claude")]),
                .object(["name": .string("work"), "command": .string("env CLAUDE_CONFIG_DIR=/Users/ada/.claude-work claude"),
                         "identity": .null, "folder": .string("~/.claude-work")]),
            ]),
        ]),
        .object([
            "agent": .string("codex"), "program": .string("codex"), "installed": .bool(false),
            "install": .string("curl -fsSL https://chatgpt.com/codex/install.sh | sh"), "addsAccounts": .bool(true),
            "reportsUsage": .bool(true), "permissions": .array(["ask", "auto", "unrestricted"].map(JSONValue.string)),
            "outputs": .array(["quiet", "standard", "detailed"].map(JSONValue.string)),
            "defaultPermissions": .string("unrestricted"), "defaultOutput": .string("quiet"), "fast": .bool(true), "chat": .bool(true),
            "ownChat": .bool(false), "dosi": .bool(true), "accounts": .array([]),
        ]),
        .object([
            "agent": .string("copilot"), "program": .string("copilot"), "installed": .bool(true), "install": .string(""),
            "addsAccounts": .bool(true), "reportsUsage": .bool(true), "permissions": .array(["ask", "unrestricted"].map(JSONValue.string)),
            "outputs": .array(["quiet", "standard"].map(JSONValue.string)), "defaultPermissions": .string("unrestricted"),
            "defaultOutput": .string("quiet"), "fast": .bool(false), "chat": .bool(true), "ownChat": .bool(false), "dosi": .bool(true),
            "accounts": .array([.object(["name": .string("default"), "command": .string("copilot"), "identity": .null, "folder": .null])]),
        ]),
        .object([
            "agent": .string("antigravity"), "program": .string("agy"), "installed": .bool(false), "install": .string(""),
            "addsAccounts": .bool(false), "reportsUsage": .bool(true),
            "permissions": .array(["ask", "auto", "unrestricted"].map(JSONValue.string)),
            "outputs": .array(["quiet", "standard", "detailed"].map(JSONValue.string)),
            "defaultPermissions": .string("auto"), "defaultOutput": .string("quiet"), "fast": .bool(false), "chat": .bool(true),
            "ownChat": .bool(true), "dosi": .bool(false), "accounts": .array([]),
        ]),
    ]),
])

private let models: JSONValue = .object([
    "models": .array([
        .object([
            "id": .string("gpt-6.1-sol"), "label": .string("GPT-6.1 Sol"), "argument": .string("--model gpt-6.1-sol"),
            "efforts": .array([.string("high")]),
            "contexts": .array([
                .object(["id": .string("default"), "label": .string("272K"), "costsMore": .bool(false)]),
                .object(["id": .string("long_context"), "label": .string("922K"), "costsMore": .bool(true)]),
            ]),
        ]),
        .object([
            "id": .string("claude-haiku-4.5"), "label": .string("Claude Haiku 4.5"), "argument": .string("--model claude-haiku-4.5"),
            "efforts": .array([.string("high")]), "contexts": .array([]),
        ]),
    ]),
    "efforts": .array([.object(["id": .string("high"), "argument": .string("--reasoning-effort high")])]),
    "choice": choice,
])

private func answerAgentRequests(_ app: AppDependencies, sent: () -> [[String: JSONValue]]) async throws {
    try await answer("provider.agents", with: catalog, app: app, sent: sent) { app.launcher.catalog != nil }
}

private func answer(
    _ operation: String, with result: JSONValue, app: AppDependencies, sent: () -> [[String: JSONValue]], until done: () -> Bool,
) async throws {
    var answered = Set<String>()
    for _ in 0 ..< 500 where !done() {
        await Task.yield()
        let requests = sent().filter { $0["type"] == .string(operation) }.compactMap { $0["requestId"]?.stringValue }
        for request in requests where answered.insert(request).inserted {
            try app.receive(runtimeEvent("provider.result", epoch: 0, userId: nil, fields: [
                "requestId": .string(request), "operation": .string(operation), "result": result,
            ]))
        }
    }
}

@Test func `a quick terminal is a plain terminal and skips the launcher`() async throws {
    let (app, sent) = try launcherApp("QuickPlain")
    defer { app.shutdownProcess() }
    app.workbench.launcher = LauncherRequest()
    app.openQuickTerminal()
    app.openQuickTerminal()
    var creates: [[String: JSONValue]] = []
    for _ in 0 ..< 200 where creates.isEmpty {
        await Task.yield()
        creates = sent().filter { $0["type"] == .string("session.create") }
    }
    let fields = try #require(creates.first)
    #expect(creates.count == 1)
    #expect(fields["agent"] == nil)
    #expect(fields["command"] == nil)
    #expect(fields["computer"] == nil)
    #expect(app.workbench.launcher == nil)
    #expect(app.typeAhead.isHolding)
    let created = UUIDv7.generate()
    try app.receive(runtimeEvent("session.result", epoch: 0, userId: nil, fields: [
        "requestId": .string(#require(fields["requestId"]?.stringValue)), "sessionId": .string(created),
        "operation": .string("session.create"),
    ]))
    for _ in 0 ..< 200 where !app.freshTerminals.contains(created) {
        await Task.yield()
    }
    app.typeAhead.deliver(to: UUIDv7.generate())
    #expect(app.typeAhead.isHolding)
    app.typeAhead.deliver(to: created)
    #expect(!app.typeAhead.isHolding)
}

@Test func `the launcher starts the agent as it shows it`() async throws {
    let (app, sent) = try launcherApp("LauncherPlan")
    defer { app.shutdownProcess() }
    try await answerAgentRequests(app, sent: sent)
    #expect(app.launcher.installed.map(\.agent) == ["claude", "copilot"])
    #expect(LaunchPlan(launcher: app.launcher).start == AgentStart(
        agent: "claude", account: "work", model: "", effort: "high", context: "", permissions: .unrestricted, output: .quiet, fast: true,
        chat: false,
    ))
    #expect(LaunchPlan(launcher: app.launcher, agent: "codex").start == nil)
    app.launcher.choose(.pick(AgentPick(agent: "claude", account: "gone", permissions: .ask, output: .standard)))
    let plan = LaunchPlan(launcher: app.launcher)
    #expect(plan.account?.name == "default")
    #expect(plan.start?.permissions == .ask && plan.start?.output == .standard && plan.start?.fast == false)
    #expect(plan.shown?.permissions == .ask)
}

@Test func `the launcher starts the context window that the model lists`() async throws {
    let (app, sent) = try launcherApp("LauncherContext")
    defer { app.shutdownProcess() }
    try await answerAgentRequests(app, sent: sent)
    let loading = Task { await app.launcher.loadModels("copilot") }
    try await answer("provider.agentModels", with: models, app: app, sent: sent) { app.launcher.models["copilot"] != nil }
    await loading.value

    app.launcher.choose(.pick(AgentPick(agent: "copilot", model: "gpt-6.1-sol", context: "long_context")))
    var plan = LaunchPlan(launcher: app.launcher, agent: "copilot")
    #expect(plan.context?.label == "922K")
    #expect(try plan.start?.json.decode(as: [String: JSONValue].self)["context"] == .string("long_context"))
    app.launcher.choose(.pick(AgentPick(agent: "copilot", model: "gpt-6.1-sol")))
    #expect(LaunchPlan(launcher: app.launcher, agent: "copilot").start?.context == "")
    app.launcher.choose(.pick(AgentPick(agent: "copilot", model: "claude-haiku-4.5", context: "long_context")))
    plan = LaunchPlan(launcher: app.launcher, agent: "copilot")
    #expect(plan.contexts.isEmpty && plan.contextId == nil && plan.start?.context == "")
}

@Test func `verbosity is a choice only while the agent's own app runs`() async throws {
    let (app, sent) = try launcherApp("LauncherOutputs")
    defer { app.shutdownProcess() }
    try await answerAgentRequests(app, sent: sent)
    let outputs: [AgentOutput] = [.quiet, .standard, .detailed]
    app.launcher.choose(.pick(AgentPick(agent: "claude", account: "work", chat: true)))
    #expect(LaunchPlan(launcher: app.launcher).outputs == outputs)
    app.launcher.choose(.pick(AgentPick(agent: "antigravity", chat: true)))
    #expect(LaunchPlan(launcher: app.launcher, agent: "antigravity").outputs.isEmpty)
    app.launcher.choose(.pick(AgentPick(agent: "antigravity", chat: false)))
    #expect(LaunchPlan(launcher: app.launcher, agent: "antigravity").outputs == outputs)
}

@Test func `a start asks where an agent opens until the person keeps an answer for every agent`() async throws {
    let (app, sent) = try launcherApp("LauncherView")
    defer { app.shutdownProcess() }
    try await answerAgentRequests(app, sent: sent)
    let plan = LaunchPlan(launcher: app.launcher)
    #expect(plan.asksView && !plan.chat)
    #expect(!LaunchPlan(launcher: app.launcher, agent: "codex").asksView)

    #expect(app.launcher.answerView(chat: true, always: false, for: plan)?.chat == true)
    #expect(LaunchPlan(launcher: app.launcher).asksView)
    #expect(app.launcher.answerView(chat: true, always: true, for: plan)?.chat == true)
    let chosen = LaunchPlan(launcher: app.launcher)
    #expect(!chosen.asksView && chosen.chat)

    let choices = { sent().filter { $0["type"] == .string("provider.choose") }.compactMap { $0["change"] } }
    for _ in 0 ..< 500 where choices().isEmpty {
        await Task.yield()
    }
    for _ in 0 ..< 10 {
        await Task.yield()
    }
    #expect(choices() == [.object(["type": .string("view"), "chat": .bool(true)])])
}

@Test func `the command link needs no question and keeps other files`() throws {
    let home = FileManager.default.temporaryDirectory.appending(path: "kodosi-link-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: home) }
    let own = try #require(Bundle.main.executableURL?.resolvingSymlinksInPath())
    let link = home.appending(path: ".local/bin/kodosi")

    #expect(CommandLineTool.keepLinked(home: home) == "~/.local/bin/kodosi")
    #expect(link.resolvingSymlinksInPath() == own)
    #expect(CommandLineTool.keepLinked(home: home) == "~/.local/bin/kodosi")

    try FileManager.default.removeItem(at: link)
    try FileManager.default.createSymbolicLink(
        atPath: link.path, withDestinationPath: "/Applications/KodosiDesktop.app/Contents/MacOS/KodosiDesktop",
    )
    #expect(CommandLineTool.keepLinked(home: home) == "~/.local/bin/kodosi")
    #expect(link.resolvingSymlinksInPath() == own)

    try FileManager.default.removeItem(at: link)
    try Data("#!/bin/sh\n".utf8).write(to: link)
    #expect(CommandLineTool.keepLinked(home: home) == nil)
    #expect(try String(contentsOf: link, encoding: .utf8) == "#!/bin/sh\n")
}

@Test func `a pasted block of lines becomes one line that Undo takes back`() throws {
    let draft = PromptDraft()
    let (window, view) = try prompt(draft)
    defer { window.close() }
    let board = NSPasteboard(name: NSPasteboard.Name("kodosi-tests-\(UUID().uuidString)"))
    defer { board.releaseGlobally() }
    board.declareTypes([.string], owner: nil)
    board.setString("fix\n\nthe\t\ttests\r\n", forType: .string)

    #expect(view.readSelection(from: board, type: .string))
    #expect(view.string == "fix the tests ")
    #expect(draft.text == "fix the tests ")
    view.undoManager?.undo()
    #expect(view.string.isEmpty)
    #expect(draft.text.isEmpty)
}

@Test func `the prompt keeps its Undo to itself and starts it over when its text changes from outside`() async throws {
    let draft = PromptDraft()
    let (window, view) = try prompt(draft)
    defer { window.close() }
    view.insertText("claude", replacementRange: NSRange(location: NSNotFound, length: 0))
    try await Task.sleep(for: .milliseconds(50))
    #expect(view.undoManager?.canUndo == true)
    #expect(window.undoManager?.canUndo != true)

    draft.text = ""
    for _ in 0 ..< 500 where !view.string.isEmpty {
        try await Task.sleep(for: .milliseconds(10))
    }
    #expect(view.string.isEmpty)
    #expect(view.undoManager?.canUndo == false)
}

@Observable
private final class PromptDraft {
    var text = ""
}

private struct PromptHost: View {
    @Bindable var draft: PromptDraft

    var body: some View {
        PromptField(text: $draft.text, hint: "", label: "Prompt", submit: {})
    }
}

private func prompt(_ draft: PromptDraft) throws -> (NSWindow, PromptTextView) {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 120), styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(rootView: PromptHost(draft: draft))
    window.contentView?.layoutSubtreeIfNeeded()
    return try (window, #require(promptView(in: window.contentView)))
}

private func promptView(in view: NSView?) -> PromptTextView? {
    guard let view else { return nil }
    return view as? PromptTextView ?? view.subviews.lazy.compactMap { promptView(in: $0) }.first
}
