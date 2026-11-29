import Foundation
import KodosiBridge
@testable import KodosiDesktop
import Testing

private func onMini(_ id: String, restoredFrom: String? = nil, owner: String = "ana") throws -> RuntimeSession {
    try runtimeSession(id, connection: "connected", restoredFrom: restoredFrom, ownerUserId: owner, hostDeviceId: "mini")
}

@Test func `stage restoration is account scoped and survives delayed catalog`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "StageRestoration"))
    let session = try runtimeSession()
    let first = WorkbenchState(defaults: defaults)
    first.switchAccount("owner")
    first.showSession(session.id)
    first.sidebarCollapsed = true
    first.projectsCollapsed = true
    #expect(first.stagedSessionIds == [session.id])
    let restored = WorkbenchState(defaults: defaults)
    #expect(restored.sidebarCollapsed)
    #expect(restored.projectsCollapsed)
    restored.switchAccount("owner")
    #expect(restored.reconcile([]).isEmpty)
    let restarted = WorkbenchState(defaults: defaults)
    restarted.switchAccount("owner")
    #expect(restarted.reconcile([session]) == [session.id])
    #expect(restarted.stagedSessionIds == [session.id])
    restarted.switchAccount("another-user")
    #expect(restarted.stagedSessionIds.isEmpty)
    #expect(restarted.reconcile([session]).isEmpty)
    restarted.switchAccount("owner")
    #expect(restarted.reconcile([session]) == [session.id])
    restarted.dismissSession(session.id)
    #expect(restarted.reconcile([session]).isEmpty)
}

@Test func `a terminal that the host started again takes the place of the one before`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "StageRestarted"))
    let before = try runtimeSession(kind: "local", connection: "local")
    let first = WorkbenchState(defaults: defaults)
    first.switchAccount(nil)
    first.showSession(before.id)
    let again = try runtimeSession("01992e43-53db-7040-8e02-f6ebf4149b30", kind: "local", connection: "local",
                                   restoredFrom: before.id)
    let restarted = WorkbenchState(defaults: defaults)
    restarted.switchAccount(nil)
    #expect(restarted.reconcile([again]) == [again.id])
    #expect(restarted.stagedSessionIds == [again.id])
}

@Test func `a terminal that another computer started again takes the place and focus of the one that ended`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "StageFollow"))
    let ids = (0 ..< 3).map { "01992e43-53db-7040-8e02-f6ebf4149b5\($0)" }
    let (ended, other) = try (onMini(ids[0]), onMini(ids[1]))
    let workbench = WorkbenchState(defaults: defaults)
    workbench.switchAccount("ana")
    _ = workbench.reconcile([ended, other])
    workbench.showSession(ended.id)
    workbench.showSession(other.id)
    workbench.toggleFocus(ended.id)
    #expect(workbench.reconcile([other]).isEmpty)
    #expect(workbench.stagedSessionIds == [other.id])
    #expect(workbench.selectedSessionId == other.id)
    #expect(workbench.focusedSessionId == other.id)
    let again = try onMini(ids[2], restoredFrom: ended.id)
    #expect(workbench.reconcile([other, again]) == [again.id])
    #expect(workbench.stagedSessionIds == [again.id, other.id])
    #expect(workbench.selectedSessionId == again.id)
    #expect(workbench.focusedSessionId == again.id)
}

@Test func `single view gives the stage back to the terminal that the person chose, unless they used its stand-in`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "StageStandIn"))
    let ids = (0 ..< 5).map { "01992e43-53db-7040-8e02-f6ebf4149b7\($0)" }
    let (first, chosen) = try (onMini(ids[0]), onMini(ids[1]))
    let workbench = WorkbenchState(defaults: defaults)
    workbench.switchAccount("ana")
    _ = workbench.reconcile([first, chosen])
    workbench.showSession(first.id)
    workbench.showSession(chosen.id)

    _ = workbench.reconcile([first])
    #expect(workbench.focusedSessionId == first.id)
    _ = workbench.reconcile([])
    let (firstAgain, chosenAgain) = try (onMini(ids[2], restoredFrom: first.id), onMini(ids[3], restoredFrom: chosen.id))
    _ = workbench.reconcile([firstAgain, chosenAgain])
    #expect(workbench.stagedSessionIds == [firstAgain.id, chosenAgain.id])
    #expect(workbench.focusedSessionId == chosenAgain.id)

    _ = workbench.reconcile([firstAgain])
    #expect(workbench.focusedSessionId == firstAgain.id)
    workbench.keepShown()
    let late = try onMini(ids[4], restoredFrom: chosenAgain.id)
    _ = workbench.reconcile([firstAgain, late])
    #expect(workbench.stagedSessionIds == [firstAgain.id, late.id])
    #expect(workbench.selectedSessionId == firstAgain.id)
    #expect(workbench.focusedSessionId == firstAgain.id)
}

@Test func `a terminal follows no restart on another computer, of another person or after a close`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "StageFollowRefused"))
    let ids = (0 ..< 6).map { "01992e43-53db-7040-8e02-f6ebf4149b8\($0)" }
    let (ended, closed) = try (onMini(ids[0]), onMini(ids[1]))
    let workbench = WorkbenchState(defaults: defaults)
    workbench.switchAccount("ana")
    _ = workbench.reconcile([ended, closed])
    workbench.showSession(ended.id)
    workbench.showSession(closed.id)
    workbench.noteClosing(closed.id)
    _ = workbench.reconcile([ended])
    #expect(workbench.selectedSessionId == ended.id)
    _ = workbench.reconcile([])
    let elsewhere = try runtimeSession(ids[2], connection: "connected", restoredFrom: ended.id, ownerUserId: "ana", hostDeviceId: "air")
    let someone = try onMini(ids[3], restoredFrom: ended.id, owner: "bob")
    let reopened = try onMini(ids[4], restoredFrom: closed.id)
    #expect(workbench.reconcile([elsewhere, someone, reopened]).isEmpty)
    #expect(workbench.stagedSessionIds.isEmpty)
    let again = try onMini(ids[5], restoredFrom: ended.id)
    #expect(workbench.reconcile([elsewhere, someone, reopened, again]) == [again.id])
}

@Test func `closing the open project returns from projects to sessions`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "CloseProject"))
    let bootstrap = try RuntimeStorageBootstrap.resolve(environment: [:], installEnvironment: false)
    let app = AppDependencies(defaults: defaults, storageBootstrap: bootstrap)
    defer { app.shutdownProcess() }
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner")]))
    app.openProject(id: "project-1")
    #expect(app.workbench.section == .projects)
    #expect(app.workbench.selectedProjectId == "project-1")
    app.workbench.selectedProjectId = nil
    #expect(app.workbench.section == .sessions)
    app.openProject(id: "project-1")
    app.workbench.section = .settings
    app.workbench.selectedProjectId = nil
    #expect(app.workbench.section == .settings)
    app.openProject(id: "project-1")
    try app.receive(runtimeEvent("devices.list", fields: [
        "devices": .array([]), "selfDeviceId": .string("dev-1"), "localDeviceEnrolled": .bool(false),
    ]))
    #expect(app.workbench.selectedProjectId == nil)
    #expect(app.workbench.section == .sessions)
    app.openProject(id: "project-1")
    try app.receive(runtimeEvent("auth.ready", fields: ["userId": .string("owner"), "enrolled": .bool(false)]))
    #expect(app.workbench.selectedProjectId == nil)
    #expect(app.workbench.section == .sessions)
}

@Test func `the stage layout and the selected terminal survive a restart`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "StageLayoutPersistence"))
    let first = try runtimeSession("01992e43-53db-7040-8e02-f6ebf4149c10", kind: "local", connection: "local")
    let second = try runtimeSession("01992e43-53db-7040-8e02-f6ebf4149c11", kind: "local", connection: "local")
    let workbench = WorkbenchState(defaults: defaults)
    workbench.switchAccount("owner")
    _ = workbench.reconcile([first, second])
    workbench.showSession(first.id)
    workbench.showSession(second.id)
    #expect(workbench.focusedSessionId == second.id)

    let reopenedSingle = WorkbenchState(defaults: defaults)
    reopenedSingle.switchAccount("owner")
    #expect(reopenedSingle.reconcile([]).isEmpty)
    let secondRestarted = try runtimeSession(
        "01992e43-53db-7040-8e02-f6ebf4149c12", kind: "local", connection: "local", restoredFrom: second.id,
    )
    _ = reopenedSingle.reconcile([first, secondRestarted])
    #expect(reopenedSingle.selectedSessionId == secondRestarted.id)
    #expect(reopenedSingle.focusedSessionId == secondRestarted.id)

    reopenedSingle.setStageLayout(.grid)
    #expect(reopenedSingle.focusedSessionId == nil)

    let reopenedGrid = WorkbenchState(defaults: defaults)
    #expect(reopenedGrid.stageLayout == .grid)
    reopenedGrid.switchAccount("owner")
    _ = reopenedGrid.reconcile([first, secondRestarted])
    #expect(reopenedGrid.stagedSessionIds == [first.id, secondRestarted.id])
    #expect(reopenedGrid.selectedSessionId == secondRestarted.id)
    #expect(reopenedGrid.focusedSessionId == nil)
}

@Test func `chat and terminal view choices survive restart and follow restarted terminals`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "FacePersistence"))
    let claudeId = "01992e43-53db-7040-8e02-f6ebf4149d10"
    let agyId = "01992e43-53db-7040-8e02-f6ebf4149d11"
    func terminal(_ id: String, face: TerminalFace?, restoredFrom: String? = nil) throws -> RuntimeSession {
        var fields: [String: JSONValue] = [
            "id": .string(id), "incarnationId": .string(UUIDv7.generate()), "kind": .string("local"),
            "name": .string("work"), "isOwner": .bool(true), "status": .string("running"),
            "attention": .bool(false), "hidden": .bool(false), "working": .bool(false),
            "connectionState": .string("local"), "sharedWith": .array([]),
        ]
        if let face {
            fields["face"] = .string(face.rawValue)
        }
        if let restoredFrom {
            fields["restoredFrom"] = .string(restoredFrom)
        }
        return try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode(fields))
    }

    let claude = try terminal(claudeId, face: .terminal)
    let agy = try terminal(agyId, face: .chat)
    let first = WorkbenchState(defaults: defaults)
    first.switchAccount("owner")
    _ = first.reconcile([claude, agy])
    first.pickFace(.chat, for: claude.id, over: claude.face)
    first.pickFace(.terminal, for: agy.id, over: agy.face)
    #expect(first.showsChat(claude))
    #expect(!first.showsChat(agy))

    let reopened = WorkbenchState(defaults: defaults)
    reopened.switchAccount("owner")
    #expect(reopened.reconcile([]).isEmpty)

    let claudeBooting = try terminal("01992e43-53db-7040-8e02-f6ebf4149d20", face: nil, restoredFrom: claudeId)
    let agyBooting = try terminal("01992e43-53db-7040-8e02-f6ebf4149d21", face: nil, restoredFrom: agyId)
    _ = reopened.reconcile([claudeBooting, agyBooting])
    #expect(reopened.showsChat(claudeBooting))
    #expect(!reopened.showsChat(agyBooting))

    let claudeLinked = try terminal(claudeBooting.id, face: .terminal, restoredFrom: claudeId)
    let agyLinked = try terminal(agyBooting.id, face: .chat, restoredFrom: agyId)
    _ = reopened.reconcile([claudeLinked, agyLinked])
    #expect(reopened.showsChat(claudeLinked))
    #expect(!reopened.showsChat(agyLinked))

    let agyAuth = try terminal(agyBooting.id, face: .terminal, restoredFrom: agyId)
    _ = reopened.reconcile([claudeLinked, agyAuth])
    #expect(reopened.faces[agyAuth.id] == nil)
}
