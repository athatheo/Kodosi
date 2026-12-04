import AppKit
import Foundation
import KodosiBridge
import KodosiDesign
@testable import KodosiDesktop
import Testing

@Test func `signed out startup and refresh only list local sessions`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "SignedOutRefresh"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    var sent: [String] = []
    app.commandSink.transport { data in
        if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data), let type = command["type"]?.stringValue {
            sent.append(type)
        }
        return 0
    }
    try app.receive(runtimeReady(epoch: 0, userId: nil))
    #expect(sent == ["app.presence", "app.look", "session.list", "session.visible"])
    try app.receive(runtimeEvent("auth.finalizing", epoch: 0, userId: nil))
    app.refresh()
    #expect(sent == ["app.presence", "app.look", "session.list", "session.visible", "session.list"])
    try app.receive(runtimeEvent("auth.required", epoch: 0, userId: nil, fields: ["reason": .string("signedOut")]))
    app.refresh()
    #expect(sent.filter { $0 != "session.list" } == ["app.presence", "app.look", "session.visible", "session.restore"])
    #expect(app.errorMessage == nil)
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    sent.removeAll()
    app.refresh()
    #expect(Set(sent) == ["session.list", "auth.refresh", "friends.refresh", "devices.refresh", "project.list"])
    app.shutdownProcess()
}

@Test func `a saved sign-in that restores says so and starts no new sign-in`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "RestoringSignIn"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    defer { app.shutdownProcess() }
    app.commandSink.transport = { _ in 0 }
    try app.receive(runtimeReady(epoch: 0, userId: nil))
    try app.receive(runtimeEvent("auth.finalizing", epoch: 0, userId: nil))
    try app.receive(runtimeEvent("auth.restoring", epoch: 0, userId: nil, fields: ["reason": .string("offline")]))
    #expect(app.account.signingIn)
    #expect(app.signInPrompt == String(localized: "Signing in…"))
    try app.receive(runtimeEvent("auth.required", epoch: 0, userId: nil, fields: ["reason": .string("signedOut")]))
    #expect(!app.account.signingIn)
    #expect(app.signInPrompt == String(localized: "Sign in"))
}

@Test func `a session that an agent shows takes the focus only from the person at the workbench`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "AskedShow"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    defer { app.shutdownProcess() }
    app.commandSink.transport = { _ in 0 }
    var brought = 0
    var asked = 0
    app.bringToFront = { brought += 1 }
    app.askAttention = { asked += 1 }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    let id = "01992e43-53db-7040-8e02-f6ebf4149b28"
    app.sessions = try [runtimeSession(id, kind: "local", connection: "local")]
    app.workbench.section = .settings
    app.isFront = { false }
    try app.receive(runtimeEvent("session.show", fields: ["sessionId": .string(id)]))
    #expect(brought == 0)
    #expect(asked == 1)
    #expect(app.workbench.section == .sessions)
    #expect(app.workbench.selectedSessionId == id)
    app.isFront = { true }
    try app.receive(runtimeEvent("session.show", fields: ["sessionId": .string(id)]))
    #expect(brought == 1)
    #expect(asked == 1)
    app.notesFront = true
    try app.receive(runtimeEvent("session.show", fields: ["sessionId": .string(id)]))
    #expect(brought == 1)
    #expect(asked == 2)
}

@Test func `a remote terminal that is not on the stage when it opens is disconnected`() async throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "OpenedOffStage"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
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

@Test func `the host hears which terminals are in the window and whether the person is in the app`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "VisibleReport"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    defer { app.shutdownProcess() }
    var reports: [[String: JSONValue]] = []
    app.commandSink.transport { data in
        if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data), command["type"] == .string("session.visible") {
            reports.append(command)
        }
        return 0
    }
    var onScreen = true
    app.windowShown = { onScreen }
    app.isFront = { false }
    let ids = ["01992e43-53db-7040-8e02-f6ebf4149b21", "01992e43-53db-7040-8e02-f6ebf4149b22"]
    app.sessions = try ids.map { try runtimeSession($0) }
    ids.forEach { app.workbench.showSession($0) }
    app.reportVisible()
    #expect(reports.last?["sessionIds"] == .array([.string(ids[1])]))
    #expect(reports.last?["watching"] == .bool(false))
    #expect(reports.last?["onScreen"] == .bool(true), "a window behind another app is still on the screen")
    app.workbench.toggleFocus(ids[1])
    app.isFront = { true }
    app.reportVisible()
    #expect(reports.last?["sessionIds"] == .array(ids.map(JSONValue.string)))
    #expect(reports.last?["watching"] == .bool(true))
    app.workbench.toggleFocus(ids[0])
    app.reportVisible()
    #expect(reports.last?["sessionIds"] == .array([.string(ids[0])]))
    onScreen = false
    app.reportVisible()
    #expect(reports.last?["sessionIds"] == .array([]))
    #expect(reports.last?["onScreen"] == .bool(false))
    let sent = reports.count
    app.reportVisible()
    #expect(reports.count == sent)
}

@Test func `changed account drops old catalog and directory state`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "AccountFence"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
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

@Test func `friend snapshot carries identity state and only a requested invite is copied`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "FriendIdentity"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    defer { app.shutdownProcess() }
    app.commandSink.transport = { _ in 0 }
    var copied: [String] = []
    app.copyText = { copied.append($0) }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    try app.receive(runtimeEvent("friends.snapshot", fields: [
        "friends": .array([
            .object([
                "userId": .string("a"), "handle": .string("ann"), "displayName": .string("Ann"),
                "verified": .bool(true), "identityState": .string("fixed"), "inviteNeeded": .bool(false),
            ]),
            .object([
                "userId": .string("b"), "handle": .string("ben"), "displayName": .string("Ben"),
                "verified": .bool(false), "identityState": .string("changed"), "inviteNeeded": .bool(false),
            ]),
        ]),
        "incoming": .array([]), "outgoing": .array([]), "blocked": .array([]),
    ]))
    #expect(app.people.friends.map(\.verified) == [true, false])
    #expect(app.people.friends.map(\.identityChanged) == [false, true])
    let invite: [String: JSONValue] = ["operation": .string("friends.invite"), "requestId": .string(UUIDv7.generate()), "text": .string("kodosi:owner:abcd")]
    try app.receive(runtimeEvent("friends.result", fields: invite))
    #expect(copied.isEmpty)
    app.copyInvite()
    try app.receive(runtimeEvent("friends.result", fields: invite))
    try app.receive(runtimeEvent("friends.result", fields: invite))
    #expect(copied == ["kodosi:owner:abcd"])
    #expect(app.inviteCopies == 1)
    #expect(app.people.friends.count == 2)
}

@Test func `a change that the owner refused ends without an error, and a failure still shows one`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "RefusedChange"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    defer { app.shutdownProcess() }
    app.commandSink.transport = { _ in 0 }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    let ann = try JSONDecoder().decode(FriendRequestEntry.self, from: Data(#"{"userId":"a","handle":"ann","displayName":"Ann"}"#.utf8))
    app.people.accept(ann)
    #expect(app.people.isBusy("ann"))
    var refusal: [String: JSONValue] = [
        "requestId": .string(UUIDv7.generate()), "operation": .string("friends.request.accept"),
        "message": .string("You did not allow this in Kodosi."), "refused": .bool(true),
    ]
    try app.receive(runtimeEvent("friends.error", fields: refusal))
    #expect(!app.people.isBusy("ann"))
    #expect(app.errorMessage == nil)
    refusal["refused"] = nil
    refusal["message"] = .string("Ann cannot be reached.")
    try app.receive(runtimeEvent("friends.error", fields: refusal))
    #expect(app.errorMessage == "Ann cannot be reached.")
}

@Test func `a list keeps the order of a drop until the runtime answers, also through a list that it sent before`() async throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "ArrangeList"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    defer { app.shutdownProcess() }
    var sent: [[String: JSONValue]] = []
    app.commandSink.transport { data in
        if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data), command["type"] == .string("session.arrange") {
            sent.append(command)
        }
        return 0
    }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    let ids = (0 ..< 5).map { "01992e43-53db-7040-8e02-f6ebf4149d2\($0)" }
    let listing = { (order: [String]) throws -> RuntimeEvent in
        try runtimeEvent("sessions.snapshot", fields: ["sessions": .array(order.map { id in .object([
            "id": .string(id), "incarnationId": .string("01992e43-53db-7040-8e02-f6ebf4149b29"),
            "kind": .string("local"), "name": .string("Terminal"), "workingDir": .string(id == ids[2] ? "/other" : "/repo"),
            "isOwner": .bool(true), "status": .string("running"), "attention": .bool(false), "hidden": .bool(false),
            "working": .bool(false), "connectionState": .string("local"), "sharedWith": .array([]), "shownFace": .string("terminal"),
        ]) })])
    }
    let answer = { (type: String, request: JSONValue) throws -> RuntimeEvent in
        try runtimeEvent(type, fields: [
            "requestId": request, "operation": .string("session.arrange"), "message": .string("The runtime is busy."),
        ])
    }
    try app.receive(listing(ids))
    let arranged = [ids[4], ids[0], ids[3], ids[1]]
    let shown = [ids[4], ids[0], ids[2], ids[3], ids[1]]
    app.arrange(arranged)
    #expect(app.listedSessions.map(\.id) == shown)
    for _ in 0 ..< 100 where sent.isEmpty {
        await Task.yield()
    }
    let arrange = try #require(sent.last)
    #expect(arrange["sessionIds"] == .array(arranged.map(JSONValue.string)))
    try app.receive(listing(ids))
    #expect(app.listedSessions.map(\.id) == shown)
    try app.receive(listing(shown))
    try app.receive(answer("session.result", #require(arrange["requestId"])))
    for _ in 0 ..< 100 where app.arrangement != nil {
        await Task.yield()
    }
    try app.receive(listing(ids))
    #expect(app.listedSessions.map(\.id) == ids)
    app.arrange(arranged)
    for _ in 0 ..< 100 where sent.count < 2 {
        await Task.yield()
    }
    try app.receive(answer("session.error", #require(sent.last?["requestId"])))
    for _ in 0 ..< 100 where app.arrangement != nil {
        await Task.yield()
    }
    #expect(app.listedSessions.map(\.id) == ids, "a drop that the runtime refused goes back")
}

@Test func `keys in the notes window close it or go to the workbench, and never act on a session behind it`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "NotesWindowKeys"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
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
    let defaults = try #require(EphemeralUserDefaults(prefix: "NotesWindowAccount"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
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
