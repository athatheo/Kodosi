import AppKit
import Foundation
import KodosiBridge
import KodosiDesign
@testable import KodosiDesktopCore
import Testing

private func testApp(prefix: String) throws -> AppDependencies {
    let defaults = try #require(EphemeralUserDefaults(prefix: prefix))
    let bootstrap = RuntimeStorageBootstrap(dataRoot: URL.temporaryDirectory.appending(path: prefix), defaultWorkingDirectory: nil, defaults: defaults)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    app.workbench.stageStep = { before, action in
        var state = (try? JSONSerialization.jsonObject(with: before) as? [String: Any]) ?? [:]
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
            state = ["staged": [], "layout": "single"]
        default:
            break
        }
        return try? JSONSerialization.data(withJSONObject: ["stage": state, "effects": []])
    }
    return app
}

@Test func `a launch cannot turn a remote prompt into a local command or clear a newer draft`() throws {
    let app = try testApp(prefix: "LaunchTarget")
    defer { app.shutdownProcess() }
    let bench = app.workbench
    bench.launcherDraft.select("studio")
    bench.launcherDraft.remoteFolders["studio"] = "/work"
    bench.launcherDraft.prompt = "Work on Studio"
    let revision = bench.launcherRevision
    #expect(bench.launcherDraft.computer(preferred: nil, online: []) == "studio")
    bench.launcherDraft.command = "pwd"
    bench.finishLaunch(revision: revision, on: "studio", agent: true)
    #expect(bench.launcherDraft.prompt == "Work on Studio" && bench.launcherDraft.command == "pwd")
    bench.finishLaunch(revision: bench.launcherRevision, on: "studio", agent: false)
    bench.launcherDraft.releaseEmptyTarget()
    #expect(bench.launcherDraft.prompt == "Work on Studio" && bench.launcherDraft.command.isEmpty)
    #expect(bench.launcherDraft.computer(preferred: nil, online: []) == "studio")
    #expect(bench.launcherDraft.remoteFolders["studio"] == "/work")
    bench.finishLaunch(revision: bench.launcherRevision, on: "studio", agent: true)
    bench.launcherDraft.select("studio")
    bench.launcherDraft.releaseEmptyTarget()
    #expect(bench.launcherDraft.computer(preferred: "studio", online: []) == nil)
}

@Test func `a remote terminal that is not on the stage when it opens is disconnected`() async throws {
    let app = try testApp(prefix: "OpenedOffStage")
    defer { app.shutdownProcess() }
    var sent: [[String: JSONValue]] = []
    app.commandSink.transport { data in
        if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data) {
            sent.append(command)
        }
        return 0
    }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    let id = "01992e43-53db-7040-8e02-f6ebf4149b28"
    app.activateSession(id)
    for _ in 0 ..< 100 where !sent.contains(where: { $0["type"] == .string("session.openRemote") }) {
        await Task.yield()
    }
    let open = try #require(sent.first { $0["type"] == .string("session.openRemote") })
    app.workbench.section = .settings
    try app.receive(runtimeEvent("sessions.snapshot", fields: ["sessions": .array([.object([
        "id": .string(id), "incarnationId": .string("01992e43-53db-7040-8e02-f6ebf4149b29"),
        "kind": .string("remote"), "name": .string("Remote terminal"), "isOwner": .bool(true),
        "status": .string("running"), "attention": .bool(false), "hidden": .bool(false), "working": .bool(false),
        "connectionState": .string("connected"), "sharedWith": .array([]), "shownFace": .string("terminal"),
    ])])]))
    try app.receive(runtimeEvent("session.result", fields: [
        "requestId": #require(open["requestId"]), "operation": .string("session.openRemote"), "sessionId": .string(id),
    ]))
    for _ in 0 ..< 100 where !sent.contains(where: { $0["type"] == .string("session.disconnect") }) {
        await Task.yield()
    }
    #expect(sent.last?["type"] == .string("session.disconnect"))
    #expect(sent.last?["sessionId"] == .string(id))
    #expect(app.workbench.stagedSessionIds.isEmpty)
}

@Test func `changed account drops old catalog and directory state`() throws {
    let app = try testApp(prefix: "AccountFence")
    app.commandSink.transport = { _ in 0 }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    app.sessions = try [runtimeSession()]
    try app.receive(runtimeEvent("devices.list", fields: [
        "selfDeviceId": .string("this"), "localDeviceEnrolled": .bool(false), "devices": .array([]),
    ]))
    try app.receive(runtimeEvent("auth.required", epoch: 2, userId: nil, fields: ["reason": .string("signedOut")]))
    #expect(app.sessions.isEmpty)
    #expect(app.account.selfDeviceId == nil)
    try app.receive(runtimeEvent("friends.snapshot", fields: [
        "friends": .array([.object([
            "userId": .string("other"), "handle": .string("other"), "displayName": .string("Other"),
            "verified": .bool(false), "identityState": .string("changed"), "inviteNeeded": .bool(false),
        ])]),
        "incoming": .array([]), "outgoing": .array([]), "blocked": .array([]),
    ]))
    #expect(app.people.friends.isEmpty)
    app.shutdownProcess()
}

@Test func `a late startup restore cannot put the previous account's error on the new workbench`() throws {
    let app = try testApp(prefix: "RestoreAccountFence")
    defer { app.shutdownProcess() }
    var sent: [[String: JSONValue]] = []
    app.commandSink.transport { data in
        if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data) {
            sent.append(command)
        }
        return 0
    }
    var restores: [[String: JSONValue]] {
        sent.filter { $0["type"] == .string("session.restore") }
    }
    app.finishStart(.started)
    app.reportVisible()
    app.reportLook()
    #expect(app.appState == .launching)
    #expect(!app.canPerform(.quickTerminal))
    #expect(sent.isEmpty)
    try app.receive(runtimeReady(epoch: 100, userId: nil))
    try app.receive(runtimeEvent("auth.required", epoch: 100, userId: nil, fields: ["reason": .string("signedOut")]))
    #expect(app.appState == .ready)
    #expect(sent.allSatisfy { $0["accountEpoch"]?.uint64Value == 100 })
    let first = try #require(restores.first?["requestId"])
    let message = "The session or the account changed. Try again."
    try app.receive(runtimeEvent("session.error", epoch: 100, userId: nil, fields: [
        "operation": .string("session.rename"), "requestId": .string("before"), "message": .string(message),
    ]))
    #expect(app.errorMessage == message)
    try app.receive(runtimeEvent("auth.ready", epoch: 101, fields: ["userId": .string("owner")]))
    #expect(app.errorMessage == nil)
    try app.receive(runtimeEvent("session.error", epoch: 101, fields: [
        "operation": .string("session.restore"), "requestId": first, "message": .string(message),
    ]))
    #expect(app.errorMessage == nil)
    let second = try #require(restores.dropFirst().first?["requestId"])
    #expect(restores.last?["accountEpoch"]?.uint64Value == 101)
    try app.receive(runtimeEvent("session.result", epoch: 101, fields: ["operation": .string("session.restore"), "requestId": second]))
    try app.receive(runtimeReady(epoch: 101))
    try app.receive(runtimeEvent("auth.ready", epoch: 101, fields: ["userId": .string("owner")]))
    try app.receive(runtimeEvent("auth.required", epoch: 102, userId: nil, fields: ["reason": .string("signedOut")]))
    #expect(restores.count == 2)
    try app.receive(runtimeEvent("session.error", epoch: 102, userId: nil, fields: [
        "operation": .string("session.rename"), "requestId": .string("after"), "message": .string(message),
    ]))
    #expect(app.errorMessage == message)
    try app.receive(runtimeReady(epoch: 500, userId: nil))
    try app.receive(runtimeEvent("auth.required", epoch: 500, userId: nil, fields: ["reason": .string("signedOut")]))
    #expect(restores.count == 3)
    #expect(restores.last?["accountEpoch"]?.uint64Value == 500)
}

@Test func `a sign-in request cannot borrow an enrolled device's identity when names and short IDs collide`() throws {
    let account = AccountStore(commands: CommandSink(), browser: "system")
    let ids = ["local", "device-a12345678", "device-b12345678"]
    try account.receiveDevices(runtimeEvent("devices.list", fields: [
        "selfDeviceId": .string(ids[0]), "localDeviceEnrolled": .bool(true),
        "devices": .array(ids.map { .object(["deviceId": .string($0), "label": .string("Studio"), "certIssuedAtMs": .uint(1), "recoveryKey": .bool(false)]) }),
    ]))
    try account.receiveDevices(runtimeEvent("devices.link.snapshot", fields: [
        "requests": .array(ids.dropFirst().map { .object(["requestId": .string($0), "deviceLabel": .string("Studio")]) }),
    ]))
    let labels = DeviceLabels(account: account, hosts: [])
    let enrolled = account.devices.map(labels.device)
    let pending = account.deviceRequests.map(labels.request)
    #expect(enrolled[0] == String(localized: "This Mac"))
    #expect(Set(enrolled + pending).count == 5)
    for (index, suffix) in ["a12345678", "b12345678"].enumerated() {
        #expect(enrolled[index + 1].contains(suffix))
        #expect(pending[index].contains(suffix))
    }
}

@Test func `keys in the notes window close it or go to the workbench, and never act on a session behind it`() throws {
    let app = try testApp(prefix: "NotesWindowKeys")
    defer { app.shutdownProcess() }
    app.commandSink.transport = { _ in 0 }
    var shown = (main: 0, notes: 0)
    var closedNotes = 0
    app.openMainWindow = { shown.main += 1 }
    app.bringToFront = {}
    app.showNotesWindow = { shown.notes += 1 }
    app.closeNotesWindow = { closedNotes += 1 }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    try app.receive(runtimeEvent("devices.list", fields: [
        "selfDeviceId": .string("this"), "localDeviceEnrolled": .bool(true), "devices": .array([]),
    ]))
    try app.receive(runtimeEvent("notes.state", fields: ["notebook": .uint(1)]))
    let id = "01992e43-53db-7040-8e02-f6ebf4149f01"
    app.sessions = try [runtimeSession(id)]
    app.workbench.showSession(id)
    #expect(app.canPerform(.minimize))

    app.perform(.notes)
    #expect(shown.notes == 1)
    app.notesFront = true
    for action in [AppShortcut.minimize, .zoom, .details, .previousTerminal, .sidebar, .fullScreen] {
        #expect(!app.canPerform(action))
    }
    app.perform(.close)
    #expect(closedNotes == 1)
    #expect(app.workbench.closeRequest == nil)
    app.perform(.settings)
    #expect(shown.main == 1)
    #expect(app.workbench.section == .settings)
    app.perform(.notes)
    #expect(closedNotes == 2)
}

@Test func `the notes window opens with no account, and stays open while the sign-in changes`() throws {
    let app = try testApp(prefix: "NotesWindowAccount")
    defer { app.shutdownProcess() }
    app.commandSink.transport = { _ in 0 }
    var shown = 0
    var closed = 0
    app.showNotesWindow = { shown += 1 }
    app.closeNotesWindow = { closed += 1 }
    try app.receive(runtimeReady(epoch: 0, userId: nil))
    app.openNotes()
    #expect(shown == 0, "the runtime has named no notebook yet")
    try app.receive(runtimeEvent("notes.state", epoch: 0, userId: nil, fields: ["notebook": .uint(1)]))
    app.openNotes()
    #expect(shown == 1)

    try app.receive(runtimeEvent("auth.finalizing"))
    try app.receive(runtimeEvent("notes.state", fields: ["notebook": .uint(2)]))
    #expect(app.notes.notebook == 2, "the notebook of the account is known before the sign-in is confirmed")
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    try app.receive(runtimeEvent("auth.required", epoch: 2, userId: nil, fields: ["reason": .string("signedOut")]))
    #expect(app.notes.notebook == 2)
    #expect(closed == 0)
    app.openNotes()
    #expect(shown == 2)
}

private func dosiSnapshot(state: String, workingHere: Bool, remote: String? = nil) throws -> RuntimeEvent {
    var dosi: [String: JSONValue] = [
        "state": .string(state),
        "workingHere": .bool(workingHere),
        "setup": .object(["picks": .array([])]),
        "agents": .array([]),
        "instructionsEdited": .bool(false),
        "memoryEdited": .bool(false),
        "folder": .string("/tmp/dosi"),
        "shared": .bool(true),
        "items": .array([]),
        "earlier": .bool(false),
        "queued": .array([]),
        "asks": .array([]),
    ]
    if let remote {
        dosi["remote"] = .object(["computer": .string(remote)])
    }
    return try runtimeEvent("dosi.snapshot", fields: ["dosi": .object(dosi)])
}

@Test func `Dosi actions keep the invoking account and a stale choice cannot answer a new chat`() throws {
    let app = try testApp(prefix: "DosiActions")
    defer { app.shutdownProcess() }
    var sent: [[String: JSONValue]] = []
    app.commandSink.transport { data in
        if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data),
           command["type"] == .string("dosi.new") || command["type"] == .string("dosi.answer")
        {
            sent.append(command)
        }
        return 0
    }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    try app.receive(runtimeEvent("dosi.item", fields: ["item": .object([
        "id": .string("choice"), "turn": .string("turn"), "at": .int(1),
        "body": .object(["kind": .string("question"), "question": .string("Proceed?"),
                         "options": .array([.string("Yes")]), "multiple": .bool(false)]),
    ])]))
    let question = try #require(app.dosi.openQuestions.first)
    app.dosi.answer(question, choices: ["Yes"])
    app.dosi.renew()
    try app.receive(runtimeEvent("auth.ready", epoch: 2, userId: "next", fields: ["userId": .string("next")]))
    app.dosi.answer(question, choices: ["Yes"])
    #expect(sent.compactMap { $0["type"] } == [.string("dosi.answer"), .string("dosi.new")])
    #expect(sent.allSatisfy { $0["accountUserId"] == .string("owner") })
}

@Test func `a Mac keeps the draft until sync and still accepts a follow up while Dosi works`() throws {
    let app = try testApp(prefix: "DosiDraft")
    defer { app.shutdownProcess() }
    app.commandSink.transport = { _ in 0 }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    try app.receive(dosiSnapshot(state: "idle", workingHere: false))
    app.dosi.draft = "hi"
    for next in ["idle", "working", "stopping"] {
        try app.receive(dosiSnapshot(state: "connecting", workingHere: false))
        #expect(!app.canAskDosi)
        try app.receive(dosiSnapshot(state: next, workingHere: next != "idle"))
        #expect(app.canAskDosi)
        #expect(app.dosi.draft == "hi")
    }
}

@Test func `ordinary quit warns for local Dosi work and listening without false warnings for remote work or foreground hosts`() throws {
    let app = try testApp(prefix: "DosiQuitWarning")
    defer { app.shutdownProcess() }
    app.commandSink.transport = { _ in 0 }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))

    try app.receive(dosiSnapshot(state: "working", workingHere: false, remote: "Tower"))
    #expect(app.dosi.busy)
    #expect(!app.dosi.workingHere)
    #expect(AppDelegate.quitWarning(
        restarting: false, stopsHost: true, restartStops: 0, localSessions: 0,
        dosiWorkingHere: app.dosi.workingHere, recording: false,
    ) == nil)

    try app.receive(dosiSnapshot(state: "working", workingHere: true))
    #expect(app.dosi.workingHere)
    let localDosiOnly = try #require(AppDelegate.quitWarning(
        restarting: false, stopsHost: true, restartStops: 0, localSessions: 0,
        dosiWorkingHere: app.dosi.workingHere, recording: false,
    ))
    #expect(localDosiOnly.message == String(localized: "Dosi's work on this Mac stops."))

    let combined = try #require(AppDelegate.quitWarning(
        restarting: false, stopsHost: true, restartStops: 0, localSessions: 2,
        dosiWorkingHere: true, recording: false,
    ))
    #expect(combined.message.contains(String(localized: "Dosi's work on this Mac stops.")))
    #expect(combined.message.contains("2"))

    #expect(AppDelegate.quitWarning(
        restarting: false, stopsHost: false, restartStops: 0, localSessions: 2,
        dosiWorkingHere: true, recording: false,
    ) == nil)

    let listeningOnForegroundHost = try #require(AppDelegate.quitWarning(
        restarting: false, stopsHost: false, restartStops: 0, localSessions: 2,
        dosiWorkingHere: true, recording: true,
    ))
    #expect(listeningOnForegroundHost.message == String(localized: "Recording stops."))

    #expect(AppDelegate.quitWarning(
        restarting: true, stopsHost: true, restartStops: 0, localSessions: 0,
        dosiWorkingHere: false, recording: false,
    ) == nil)
    let restartingDosi = try #require(AppDelegate.quitWarning(
        restarting: true, stopsHost: true, restartStops: 0, localSessions: 0,
        dosiWorkingHere: true, recording: false,
    ))
    #expect(restartingDosi.message == localDosiOnly.message)
    #expect(restartingDosi.confirm == String(localized: "Restart"))
    let endingCall = try #require(AppDelegate.quitWarning(
        restarting: true, stopsHost: false, restartStops: 0, localSessions: 1,
        dosiWorkingHere: false, recording: true,
    ))
    #expect(endingCall.message == listeningOnForegroundHost.message)
    let updateWarning = try #require(AppDelegate.quitWarning(
        restarting: true, stopsHost: true, restartStops: 1, localSessions: 0,
        dosiWorkingHere: true, recording: true,
    ))
    #expect(updateWarning.title == String(localized: "Restart Kodosi to update?"))
    #expect(updateWarning.message.contains(listeningOnForegroundHost.message))
}
