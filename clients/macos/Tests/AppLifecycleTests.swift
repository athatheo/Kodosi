import AppKit
import Foundation
import KodosiBridge
import KodosiDesign
@testable import KodosiDesktopCore
import Testing

private func testApp(prefix: String) throws -> AppDependencies {
    let defaults = try #require(EphemeralUserDefaults(prefix: prefix))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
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
        case "switchAccount":
            state = ["staged": [], "layout": "single"]
        default:
            break
        }
        return try? JSONSerialization.data(withJSONObject: ["stage": state, "effects": []])
    }
    return app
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

@Test func `a late startup restore cannot put the previous account's error on the new workbench`() async throws {
    let app = try testApp(prefix: "RestoreAccountFence")
    defer { app.shutdownProcess() }
    var restores: [[String: JSONValue]] = []
    app.commandSink.transport { data in
        let command = try? JSONDecoder().decode([String: JSONValue].self, from: data)
        if let command, command["type"] == .string("session.restore") { restores.append(command) }
        return 0
    }
    #expect(!app.canPerform(.quickTerminal))
    try app.receive(runtimeReady(epoch: 0, userId: nil))
    try app.receive(runtimeEvent("auth.required", epoch: 0, userId: nil, fields: ["reason": .string("signedOut")]))
    for _ in 0 ..< 100 where restores.isEmpty { await Task.yield() }
    let first = try #require(restores.first?["requestId"])
    let message = "The session or the account changed. Try again."
    try app.receive(runtimeEvent("session.error", epoch: 0, userId: nil, fields: [
        "operation": .string("session.rename"), "requestId": .string("before"), "message": .string(message),
    ]))
    #expect(app.errorMessage == message)
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    #expect(app.errorMessage == nil)
    try app.receive(runtimeEvent("session.error", fields: [
        "operation": .string("session.restore"), "requestId": first, "message": .string(message),
    ]))
    #expect(app.errorMessage == nil)
    for _ in 0 ..< 100 where restores.count < 2 { await Task.yield() }
    let second = try #require(restores.dropFirst().first?["requestId"])
    #expect(restores.last?["accountEpoch"]?.uint64Value == 1)
    try app.receive(runtimeEvent("session.result", fields: ["operation": .string("session.restore"), "requestId": second]))
    try app.receive(runtimeReady())
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    try app.receive(runtimeEvent("auth.required", epoch: 2, userId: nil, fields: ["reason": .string("signedOut")]))
    await Task.yield()
    #expect(restores.count == 2)
    try app.receive(runtimeEvent("session.error", epoch: 2, userId: nil, fields: [
        "operation": .string("session.rename"), "requestId": .string("after"), "message": .string(message),
    ]))
    #expect(app.errorMessage == message)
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
