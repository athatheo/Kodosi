import AppKit
import Foundation
import KodosiBridge
@testable import KodosiDesktopCore
@testable import KodosiTerminalSessions
import Testing

private func testApp(prefix: String) throws -> AppDependencies {
    let defaults = try #require(EphemeralUserDefaults(prefix: prefix))
    let bootstrap = RuntimeStorageBootstrap(dataRoot: URL.temporaryDirectory.appending(path: prefix), defaultWorkingDirectory: nil, defaults: defaults)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    app.canvas.viewStep = { _, _ in nil }
    app.sessions.live.style = { _ in .ofTests }
    app.workbench.stage.decide = { before, action in
        let empty: [String: Any] = ["staged": [], "waiting": [], "layout": "single", "unreads": [], "pins": []]
        var state = empty.merging((try? JSONSerialization.jsonObject(with: before) as? [String: Any]) ?? [:]) { _, kept in kept }
        guard let asked = try? JSONSerialization.jsonObject(with: action) as? [String: Any],
              let type = asked["type"] as? String
        else { return nil }
        switch type {
        case "show":
            if let id = asked["id"] as? String {
                state["staged"] = [id]
                state["selected"] = id
                state["focused"] = id
            }
        case "account":
            state = empty
        default:
            break
        }
        let saved: [String: Any] = ["terminals": [], "origins": [:], "canvasOpen": false, "pins": []]
        return try? JSONSerialization.data(withJSONObject: ["stage": state, "effects": [], "saved": saved])
    }
    return app
}

@Test func `every event of the runtime reaches somebody`() throws {
    let app = try testApp(prefix: "Events")
    defer { app.shutdown() }
    app.commands.transport { _ in 0 }
    try app.receive(runtimeEvent("account.state", fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    let contract = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "../../../protocol/desktop-runtime.json")
    let shapes = try JSONSerialization.jsonObject(with: Data(contentsOf: contract)) as? [String: Any]
    let kinds = try #require((shapes?["events"] as? [String: Any])?["by type"] as? [String: Any]).keys
    // Who takes an event shows also without what it says, so only those that are read on the way in say something.
    let fields: [String: JSONValue] = [
        "sessions": [], "computers": [], "complete": false, "frame": "",
        "item": ["id": "", "turn": "", "at": .uint(0), "body": ["kind": "person", "text": ""]],
    ]
    let untaken = try kinds.filter { kind in
        let event = try runtimeEvent(kind, fields: fields)
        do { try app.receive(event) } catch is UntakenEvent { return true } catch {}
        return false
    }
    // The first two are a phone's. The C interface keeps the last for itself.
    #expect(Set(untaken) == ["talk.state", "talk.finish", "sharing.waiting"])
}

@Test func `a new session keeps its words for their computer, and a late answer takes only what was sent`() async throws {
    let app = try testApp(prefix: "LaunchTarget")
    defer { app.shutdown() }
    let (stream, commands) = AsyncStream<[String: JSONValue]>.makeStream()
    var sent = stream.makeAsyncIterator()
    app.commands.transport { data in
        if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data), command["type"] == "session.create" {
            commands.yield(command)
        }
        return 0
    }
    func answer(_ command: [String: JSONValue]) throws {
        try app.receive(runtimeEvent("command.result", fields: [
            "requestId": #require(command["requestId"]), "operation": "session.create", "sessionId": "made",
        ]))
    }
    try app.receive(runtimeEvent("account.state", fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    let new = app.newSession
    new.choose(.computer("studio"))
    new.choose(folder: "/work", on: app.launcher(for: "studio"))
    new.prompt = "Work on Studio"
    new.command = "make"
    new.settle()
    let away = await new.start()
    #expect(away == nil && new.place == .computer("studio"))

    try app.receive(runtimeEvent("devices.list", fields: [
        "devices": [["deviceId": "studio", "label": "Studio", "certIssuedAtMs": .uint(1), "recoveryKey": false, "removal": ""]],
    ]))
    try app.receive(runtimeEvent("power.state", fields: ["computers": [[
        "deviceId": "studio", "label": "Studio", "here": false, "online": true, "canStart": true, "canSleep": false,
        "canWake": false, "canTest": false,
    ]]]))
    let late = Task { await new.start() }
    var command = try #require(await sent.next())
    #expect(command["computer"] == "studio" && command["workingDir"] == "/work" && command["command"] == "make" && command["prompt"] == nil)
    new.command = "make test"
    try answer(command)
    let shown = await late.value
    #expect(shown == nil && new.command == "make test")

    let next = Task { await new.start() }
    command = try #require(await sent.next())
    try answer(command)
    let made = await next.value
    #expect(made == "made" && new.command.isEmpty && new.prompt == "Work on Studio" && new.place == .computer("studio"))
}

private enum RemoteChoice: CaseIterable {
    case listed, pickedWhileOpening, settings, firstArrivesFirst, lastArrivesFirst, reselectFirst
}

@Test(.timeLimit(.minutes(1)), arguments: RemoteChoice.allCases)
private func `a late remote open cannot take the stage back from a newer choice`(choice: RemoteChoice) async throws {
    let app = try testApp(prefix: "OpenedOffStage")
    defer { app.shutdown() }
    let (stream, commands) = AsyncStream<[String: JSONValue]>.makeStream()
    var sent = stream.makeAsyncIterator()
    app.commands.transport { data in
        if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data),
           command["type"] == "session.openRemote" || command["type"] == "session.disconnect"
        {
            commands.yield(command)
        }
        return 0
    }
    try app.receive(runtimeEvent("account.state", fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    let first = UUIDv7.generate()
    let last = UUIDv7.generate()
    let catalog = try sessionsSnapshot(first, last, connection: "connected")
    if choice == .listed { try app.receive(catalog) }
    app.asked = .link(first)
    let firstRequest = try #require(await sent.next())
    var results = [(first, firstRequest)]
    let selected: String?
    switch choice {
    case .listed, .pickedWhileOpening:
        #expect(app.workbench.stage.selected == (choice == .listed ? first : nil))
        app.workbench.showSession(last)
        selected = last
    case .settings:
        app.workbench.section = .settings
        selected = nil
    case .firstArrivesFirst, .lastArrivesFirst, .reselectFirst:
        app.asked = .link(last)
        let lastRequest = try #require(await sent.next())
        results.append((last, lastRequest))
        if choice != .firstArrivesFirst { results.reverse() }
        if choice == .reselectFirst { app.asked = .link(first) }
        selected = choice == .reselectFirst ? first : last
    }
    if choice != .listed { try app.receive(catalog) }
    for (id, command) in results {
        // A session that left the stage opens no further.
        let opening = app.opener.opening[id]
        #expect((opening == nil) == (choice == .listed))
        try #require(command["type"] == "session.openRemote")
        try app.receive(runtimeEvent("command.done", fields: [
            "requestId": #require(command["requestId"]), "operation": "session.openRemote",
        ]))
        await opening?.value
        if id != selected { #expect(app.workbench.stage.selected != id) }
    }
    commands.finish()
    let disconnect = await sent.next()
    #expect(disconnect?["type"] == "session.disconnect")
    #expect(disconnect?["sessionId"] == .string(selected == first ? last : first))
    #expect(app.workbench.stage.selected == selected)
}

@Test func `changed account drops old catalog and directory state`() throws {
    let app = try testApp(prefix: "AccountFence")
    app.commands.transport = { _ in 0 }
    let step = app.workbench.stage.decide
    var stageEmptied = false
    app.workbench.stage.decide = { before, action in
        stageEmptied = stageEmptied || String(decoding: action, as: UTF8.self).contains(#""sessions":[]"#)
        return step(before, action)
    }
    try app.receive(runtimeEvent("account.state", fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    try app.receive(sessionsSnapshot("01992e43-53db-7040-8e02-f6ebf4149b28"))
    #expect(app.sessions.entries.count == 1)
    try app.receive(runtimeEvent("account.state", epoch: 2, userId: nil, fields: ["step": "signedOut", "done": .uint(0)]))
    #expect(app.sessions.entries.isEmpty)
    #expect(app.account.selfDeviceId == nil)
    try app.receive(runtimeEvent("friends.snapshot", fields: [
        "friends": .array([.object([
            "userId": "other", "handle": "other", "displayName": "Other",
            "verified": false, "identityState": "changed", "inviteNeeded": false,
        ])]),
        "incoming": [], "outgoing": [], "blocked": [],
    ]))
    #expect(app.people.friends.isEmpty)
    app.shutdown()
    #expect(!stageEmptied, "The stage of an account is saved, so an app that only stops must not empty it")
}

@Test func `a sign-in that ended by itself says why, although the account changes with it`() throws {
    let app = try testApp(prefix: "EndedSignIn")
    defer { app.shutdown() }
    app.commands.transport = { _ in 0 }
    try app.receive(runtimeEvent("account.state", fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    let why = "Your sign-in has ended. Sign in again."
    try app.receive(runtimeEvent("account.state", epoch: 2, userId: nil, fields: ["step": "signedOut", "done": .uint(0), "message": .string(why)]))
    #expect(app.notice?.message == why)
}

@Test func `each account restores its sessions once, and a late answer of the last one shows nothing`() throws {
    let app = try testApp(prefix: "RestoreAccountFence")
    defer { app.shutdown() }
    var sent: [JSONValue] = []
    app.commands.transport { data in
        if let command = try? JSONDecoder().decode(JSONValue.self, from: data) {
            sent.append(command)
        }
        return 0
    }
    var restores: [JSONValue] {
        sent.filter { $0["type"] == "session.restore" }
    }
    app.finishStart(.started)
    #expect(app.phase == .launching && sent.isEmpty)
    try app.receive(runtimeReady(epoch: 100, userId: nil))
    try app.receive(runtimeEvent("account.state", epoch: 100, userId: nil, fields: ["step": "signedOut", "done": .uint(0)]))
    #expect(app.phase == .ready)
    let first = try #require(restores.first?["requestId"])
    try app.receive(runtimeEvent("account.state", epoch: 101, fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    try app.receive(runtimeEvent("command.error", epoch: 101, fields: [
        "operation": "session.restore", "requestId": first, "message": "The session or the account changed. Try again.",
    ]))
    #expect(app.notice == nil)
    try app.receive(runtimeReady(epoch: 101))
    try app.receive(runtimeEvent("account.state", epoch: 101, fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    try app.receive(runtimeReady(epoch: 500, userId: nil))
    try app.receive(runtimeEvent("account.state", epoch: 500, userId: nil, fields: ["step": "signedOut", "done": .uint(0)]))
    #expect(restores.map { $0["accountEpoch"] } == [.int(100), .int(101), .int(500)])
}

@Test func `keys wait after a pick until the session has the keyboard, but not after a click in a tile that is there`() throws {
    let app = try testApp(prefix: "PickedKeys")
    defer { app.shutdown() }
    app.commands.transport = { _ in 0 }
    try app.receive(runtimeEvent("account.state", fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    let id = "01992e43-53db-7040-8e02-f6ebf4149f01"
    try app.receive(sessionsSnapshot(id))
    app.sessions.live.terminal(of: id).state = .rendered
    app.workbench.showSession(id)
    #expect(app.keys.typeAhead.session == id)
    app.keys.typeAhead.drop()
    app.workbench.stage.select(id, inTile: true)
    #expect(app.keys.typeAhead.session == nil)
}

@Test func `keys in the notes window close it or go to the workbench, and never act on a session behind it`() throws {
    let app = try testApp(prefix: "NotesWindowKeys")
    defer { app.shutdown() }
    app.commands.transport = { _ in 0 }
    var shown = (main: 0, notes: 0)
    var closedNotes = 0
    app.windows.openMain = { shown.main += 1 }
    app.windows.bringToFront = {}
    app.windows.openNotes = { shown.notes += 1 }
    app.windows.closeNotes = { closedNotes += 1 }
    try app.receive(runtimeEvent("account.state", fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    try app.receive(runtimeEvent("devices.list", fields: [
        "devices": [],
    ]))
    try app.receive(runtimeEvent("notes.state", fields: ["notebook": .uint(1)]))
    let id = "01992e43-53db-7040-8e02-f6ebf4149f01"
    try app.receive(sessionsSnapshot(id))
    app.workbench.showSession(id)
    #expect(app.canPerform(.minimize))

    app.perform(.notes)
    #expect(shown.notes == 1)
    app.windows.notesFront = true
    for action in [AppShortcut.minimize, .zoom, .details, .previousTerminal, .sidebar, .fullScreen] {
        #expect(!app.canPerform(action))
    }
    app.perform(.close)
    #expect(closedNotes == 1)
    #expect(app.workbench.request == nil)
    app.perform(.settings)
    #expect(shown.main == 1)
    #expect(app.workbench.section == .settings)
    app.perform(.notes)
    #expect(closedNotes == 2)
}

@Test func `Dosi actions keep the invoking account and a stale choice cannot answer a new chat`() throws {
    let app = try testApp(prefix: "DosiActions")
    defer { app.shutdown() }
    var sent: [[String: JSONValue]] = []
    app.commands.transport { data in
        if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data),
           command["type"] == "dosi.new" || command["type"] == "dosi.answer"
        {
            sent.append(command)
        }
        return 0
    }
    try app.receive(runtimeEvent("account.state", fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    try app.receive(runtimeEvent("dosi.item", fields: ["item": .object([
        "id": "choice", "turn": "turn", "at": .int(1),
        "body": .object(["kind": "question", "question": "Proceed?",
                         "options": .array(["Yes"]), "multiple": false]),
    ])]))
    let question = try #require(app.dosi.openQuestions.first)
    app.dosi.answer(question, choices: ["Yes"])
    app.dosi.renew()
    try app.receive(runtimeEvent("account.state", epoch: 2, userId: "next", fields: ["step": "ready", "done": .uint(3), "deviceId": "this"]))
    app.dosi.answer(question, choices: ["Yes"])
    #expect(sent.compactMap { $0["type"] } == ["dosi.answer", "dosi.new"])
    #expect(sent.allSatisfy { $0["accountUserId"] == "owner" })
}

@Test func `quitting asks first whenever it would stop work on this Mac`() {
    func asks(stopsHost: Bool, sessions: Int = 0, dosi: Bool = false, recording: Bool = false, codeDrafts: Bool = false, restarting: Bool = false) -> Bool {
        AppDelegate.quitWarning(
            restarting: restarting, stopsHost: stopsHost, restartStops: 0, localSessions: sessions, dosiWorkingHere: dosi, recording: recording, codeDrafts: codeDrafts,
        ) != nil
    }
    #expect(asks(stopsHost: true, sessions: 2) && asks(stopsHost: true, dosi: true) && asks(stopsHost: false, recording: true))
    #expect(!asks(stopsHost: true) && !asks(stopsHost: false, sessions: 2, dosi: true))
    #expect(asks(stopsHost: false, codeDrafts: true))
    #expect(asks(stopsHost: true, codeDrafts: true, restarting: true))
}
