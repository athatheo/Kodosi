import Foundation
import KodosiBridge
@testable import KodosiDesktop
import Testing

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

@Test func `the pinned sessions keep the order that the person put them in`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "PinOrder"))
    let ids = (0 ..< 2).map { "01992e43-53db-7040-8e02-f6ebf4149d1\($0)" }
    let first = WorkbenchState(defaults: defaults)
    first.switchAccount("ana")
    ids.forEach(first.togglePin)
    first.arrangePins([ids[1], ids[0]])
    let reopened = WorkbenchState(defaults: defaults)
    reopened.switchAccount("ana")
    #expect(reopened.pinnedSessionIds == [ids[1], ids[0]])
}
