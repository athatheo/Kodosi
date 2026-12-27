import Foundation
@testable import KodosiBridge
@testable import KodosiDesign
import SwiftUI
import Testing

private func canvasEvent(_ type: String, fields: JSONValue = [:]) throws -> RuntimeEvent {
    var value = fields
    value["type"] = .string(type)
    value["accountEpoch"] = .uint(1)
    value["accountUserId"] = "owner"
    return try RuntimeEvent(JSONEncoder().encode(value))
}

/// A canvas store for these tests, which run without the runtime: its canvas views draw nothing.
@MainActor
func canvasStore(commands: CommandSink, videoPipes: VideoPipes = VideoPipes()) -> CanvasStore {
    let store = CanvasStore(commands: commands, links: PipeLinks(commands: commands, videoPipes: videoPipes))
    store.viewStep = { _, _ in nil }
    return store
}

@MainActor
func chatStore(commands: CommandSink = CommandSink()) -> ChatStore {
    UnsentWords.rule = draftRule
    return ChatStore(commands: commands, links: PipeLinks(commands: commands))
}

func canvasTerminal(canvas: JSONValue?, remote: Bool = false, overrides: [String: JSONValue] = [:]) throws -> RuntimeSession {
    var fields: JSONValue = [
        "id": "01992e43-53db-7040-8e02-f6ebf4149b28", "incarnationId": "01992e43-53db-7040-8e02-f6ebf4149b29",
        "kind": remote ? "remote" : "local", "name": "checkout", "program": "claude",
        "isOwner": true, "status": "running", "attention": false, "needsYou": false, "hidden": false, "working": false,
        "connectionState": remote ? "connected" : "local", "sharedWith": [], "shownFace": "terminal", "canvas": canvas,
        // What the engine says of a running session that this device reaches.
        "isConnected": true, "canOpen": true, "canControl": true, "canClose": true, "canLeave": false, "canAsk": true, "canMention": true, "offersContinue": false,
        "canSwitchFace": false, "showsChat": false, "showsChatProgress": false, "waitsForConnection": false,
        "hostOffline": false, "unreachable": false, "isTroubled": false, "hasPrivateDesktop": true,
        "hostLabel": "Studio", "statusLabel": "Running",
    ]
    for (key, value) in overrides {
        fields[key] = value
    }
    return try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode(fields))
}

#if os(macOS)
    @MainActor
    @Test func `a reconnect retains a remote draft but isolates late edits and changes of host or owner`() throws {
        let rig = CanvasRig()
        let store = rig.store
        func remote(_ run: String, host: String = "computer", owner: String = "owner") throws -> RuntimeSession {
            try canvasTerminal(canvas: nil, remote: true, overrides: [
                "incarnationId": .string(run), "hostDeviceId": .string(host), "ownerUserId": .string(owner),
            ])
        }
        let first = try remote("first")
        store.observe([first])
        let old = store.codeSession(first)
        var draft = ["root": "/repo", "path": "main.swift", "version": "original", "text": "first"]
        store.keepCode(draft, in: old)
        #expect(rig.log.take("codeDraft.save")?["incarnationId"] as? String == first.incarnationId)
        draft["text"] = "unsaved"
        store.keepCode(draft, in: old)
        #expect(rig.log.take("codeDraft.save")?["draft"] as? [String: String] == draft)
        let again = try remote("again")
        store.observe([again])
        store.keepCode(nil, in: old)
        #expect(rig.log.take("codeDraft.save") == nil)
        #expect(store.codeSession(again).draft == draft)
        let moved = try remote("again", host: "elsewhere")
        store.observe([moved])
        #expect(!store.hasCodeDrafts)
        store.codeSession(moved).draft = ["text": "private"]
        try store.observe([remote("again", host: "elsewhere", owner: "another owner")])
        #expect(!store.hasCodeDrafts)
    }

    @MainActor
    @Test func `turning Code off discards every draft and tells the runtime`() throws {
        let rig = CanvasRig()
        let store = rig.store
        store.codeEnabled = true
        let session = try canvasTerminal(canvas: nil)
        store.observe([session])
        store.keepCode(["root": "/repo", "path": "main.swift", "version": "original", "text": "typed"], in: store.codeSession(session))
        #expect(store.hasCodeDrafts)
        store.codeEnabled = false
        store.tellCode()
        #expect(rig.log.take("code.show")?["enabled"] as? Bool == false)
        #expect(!store.hasCodeDrafts)
        #expect(!store.hasCodeDraft(in: session.id))
    }

    @MainActor
    @Test func `an unsaved code draft survives reopening but cannot follow a new session or account`() throws {
        let commands = CommandSink()
        let store = canvasStore(commands: commands)
        let session = try canvasTerminal(canvas: [
            "code": ["at": .uint(3), "root": "/checkout", "kind": "file", "path": "main.swift", "staged": false],
        ])
        store.observe([session])
        let target = try #require(session.canvas?.code)
        let code = store.codeSession(session)
        code.routeJSON = #"{"root":"/checkout","kind":"file","path":"main.swift"}"#
        code.pointed(target, waiting: true)
        #expect(code.opening(target) == target)
        code.pointed(target, waiting: false)
        #expect(code.opening(target) == nil)
        code.draft = ["text": "first draft"]
        store.closeCanvas(session.id)
        #expect(store.hasCodeDrafts)
        #expect(store.hasCodeDraft(in: session.id))
        #expect(!store.hasCodeDraft(in: "other"))
        #expect(store.codeSession(session).draft?["text"] == "first draft")
        let replacement = try canvasTerminal(canvas: nil, overrides: ["incarnationId": "01992e43-53db-7040-8e02-f6ebf4149b30"])
        store.observe([replacement])
        #expect(store.codeSession(replacement).draft == nil)
        #expect(!store.hasCodeDrafts)
        #expect(store.codeSession(replacement).routeJSON == nil)
        store.codeSession(replacement).draft = ["text": "second draft"]
        commands.setAccount(userId: "another viewer", epoch: 1)
        #expect(store.codeSession(replacement).draft == nil)
        store.codeSession(replacement).draft = ["text": "third draft"]
        store.observe([])
        #expect(store.codeSession(replacement).draft == nil)
    }
#endif

func canvasFile(_ name: String) throws -> CanvasItem {
    let fields: JSONValue = [
        "key": .string(name), "name": .string(name), "kind": "document", "view": "text",
        "revision": .uint(1), "bytes": .uint(4), "changed": .uint(1),
    ]
    return try JSONDecoder().decode(CanvasItem.self, from: JSONEncoder().encode(fields))
}

@Test func `editing an agent mention preserves the rest of the draft`() throws {
    let draft = "Ask 🧭 @Ma about @Other and café."
    let caret = try #require(draft.range(of: "@Ma")?.upperBound)
    let target = MentionTarget(id: "m", name: "Map Agent", kind: .terminal(.codex))
    let result = Mentions.completion(in: draft, at: caret, with: target)
    #expect(result.text == "Ask 🧭 @Map Agent about @Other and café.")
    #expect(String(result.text.dropFirst(result.offset)) == " about @Other and café.")
}

@Test func `a cursor from longer words never stops the app when the draft shrinks`() {
    func cocoa(_ words: String) -> String {
        let characters = Array(words.utf16)
        return NSString(characters: characters, length: characters.count) as String
    }
    let long = "🎉🎉🎉hello world this is a long native swift utf8 string"
    let longCocoa = cocoa("αβγδε🎉🎉hello world")
    let native = TextSelection(insertionPoint: long.index(long.startIndex, offsetBy: 20))
    let bridged = TextSelection(insertionPoint: longCocoa.utf16.index(longCocoa.utf16.startIndex, offsetBy: 6))
    #expect(MentionSearch.caret(in: cocoa("αβγδε"), selection: native) == nil)
    #expect(MentionSearch.caret(in: "", selection: native) == nil)
    #expect(MentionSearch.caret(in: "🎉🎉", selection: bridged) == nil)
}

@MainActor
@Test func `copying sign-ins specifies one domain or an explicit choice of all sites`() async throws {
    let commands = CommandSink()
    var sent: [JSONValue] = []
    commands.transport = { data in
        MainActor.assumeIsolated {
            guard let command = try? JSONDecoder().decode([String: JSONValue].self, from: data),
                  let scope = command["scope"], let request = command["requestId"],
                  let answer = try? canvasEvent("command.result", fields: ["operation": "browser.copy", "requestId": request, "sites": .uint(1)])
            else { return -1 }
            sent.append(scope)
            commands.receive(answer)
            return 0
        }
    }
    _ = try await commands.copySignIns(from: "Firefox", scope: .site("example.com"))
    _ = try await commands.copySignIns(from: "Firefox", scope: .all)
    #expect(sent == [["site": "example.com"], "all"])
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `after the host is lost, an open pipe and a pipe whose answer went missing both start again`() async throws {
    let rig = CanvasRig()
    let (log, links) = (rig.log, rig.store.links)
    let open = try rig.store.document(canvasFile("notes.txt"), in: "01992e43-53db-7040-8e02-f6ebf4149b28")
    let waiting = try rig.store.document(canvasFile("notes.txt"), in: "01992e43-53db-7040-8e02-f6ebf4149b29")
    defer {
        open.close()
        waiting.close()
    }
    let opening = Task { try await open.open() }
    let first = try await rig.open()
    try await opening.value
    let registering = Task { try await waiting.open() }
    let unanswered = try await log.next("pipe.open")
    let second = try #require(unanswered["pipe"] as? String)

    rig.commands.endPending()
    links.renewAfterLoss()
    try links.receive(canvasEvent("pipe.opened", fields: ["pipe": .string(second)]))
    #expect(!waiting.send(Data([1])))
    _ = try await rig.open()
    _ = try await rig.open()
    let closed = [log.take("pipe.close"), log.take("pipe.close")].compactMap { $0?["pipe"] as? String }
    #expect(Set(closed) == [first, second])
    try await registering.value

    _ = try opened(unanswered, on: rig.commands, in: links)
    for old in [first, second] {
        try links.receive(canvasEvent("pipe.closed", fields: ["pipe": .string(old)]))
    }
    #expect(open.send(Data([2])) && waiting.send(Data([3])))
    #expect(log.take("frame")?["pipe"] as? String == open.pipe)
    #expect(log.take("frame")?["pipe"] as? String == waiting.pipe)
}

@MainActor
private struct DesktopRequests {
    let rig = CanvasRig()
    let run = "01992e43-53db-7040-8e02-f6ebf4149b30"

    func next(_ action: String, _ fields: JSONValue = [:]) async throws -> String {
        let request = try await rig.log.next("canvas.request")
        let body = try #require(request["request"] as? [String: Any])
        #expect(body["type"] as? String == "desktop")
        let data = try JSONSerialization.data(withJSONObject: #require(body["intent"]))
        var expected = fields
        expected["do"] = .string(action)
        #expect(try JSONDecoder().decode(JSONValue.self, from: data) == expected)
        return try #require(request["requestId"] as? String)
    }

    func window(_ phase: String, generation: UInt64 = 1, _ values: [String: JSONValue] = [:]) -> JSONValue {
        let mine = phase == "human" || phase == "live"
        var state: JSONValue = [
            "phase": .string(phase), "generation": .uint(generation), "mine": .bool(mine),
            "canResume": .bool(mine), "inputGeneration": .uint(phase == "human" ? generation : generation + 1),
            "watchable": true, "canWatch": .bool(phase != "idle"), "watching": [],
        ]
        if phase != "idle" {
            state["run"] = .string(run)
            state["revision"] = .uint(generation)
        }
        for (key, value) in values {
            state[key] = value
        }
        return state
    }

    /// The session says what its agent does with the window. The engine does that before it answers.
    func tell(_ window: JSONValue) throws {
        try rig.store.observe([canvasTerminal(canvas: nil, overrides: ["window": window])])
    }

    func answer(_ id: String, _ window: JSONValue) throws {
        try rig.commands.receive(canvasEvent("command.result", fields: [
            "operation": "canvas.request", "requestId": .string(id), "answer": ["state": window],
        ]))
    }

    /// The person asked Kodosi to work a window with them, and the runtime has not answered yet.
    func launch() async throws -> (control: DesktopControl, request: String) {
        let control = try rig.store.desktop(canvasTerminal(canvas: nil))
        let ready = Task { await control.checkDecisions() }
        try await answer(next("liveReady"), window("idle", ["decisions": true]))
        await ready.value
        control.startTakeover(.copilot, front: (42, 55))
        return try await (control, next("liveWindow", ["pid": .int(42), "window": .int(55)]))
    }
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `steering cancels a pending match and Stop keeps the command bar open`() async throws {
    let host = DesktopRequests()
    let (control, launch) = try await host.launch()
    let granted = host.window("live", ["localWindow": .int(55), "canResume": false])
    try host.tell(granted)
    try host.answer(launch, granted)
    try await waitForUpdate { !control.changing }
    let live = try #require(control.takeover)
    let turn: JSONValue = ["run": .string(host.run), "generation": .int(1)]
    live.submit("Start the video")
    var query = turn
    query["words"] = "Start the video"
    try await host.answer(host.next("liveRead", query), host.window("live", [
        "target": "start the video", "controls": [["reference": "old", "label": "Play", "kind": "button"]],
    ]))
    var match = turn
    match["basis"] = "old"
    let pending = try await host.next("liveChoose", match)
    live.editing()
    #expect(live.feedback == .ready)
    try host.answer(pending, host.window("live", ["choice": "old"]))
    live.submit("Stop")
    try await host.answer(host.next("liveRead", turn), host.window("live"))
    #expect(control.takeover === live && live.feedback == .ready)
    live.submit("Stop control")
    try await host.answer(host.next("stop", ["run": .string(host.run)]), host.window("idle"))
    #expect(control.takeover == nil && host.rig.log.take("canvas.request") == nil)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `a delayed launch cannot replace a newer window or turn on speech`() async throws {
    let host = DesktopRequests()
    let (control, launch) = try await host.launch()
    try host.tell(host.window("live", generation: 3))
    try host.answer(launch, host.window("live", ["localWindow": .int(55)]))
    try await waitForUpdate { !control.changing }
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
    let result = TalkResult(words: "Play", final: true, start: 3, end: 3.5)
    let began = turn.hear(result, at: now + 6)
    #expect(began && turn.tick(at: now + 6.5) == .commit("Play"))
    let replayed = turn.hear(result, at: now + 6.6)
    #expect(!replayed)
}
