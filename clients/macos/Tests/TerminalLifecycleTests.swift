import CoreGraphics
import Foundation
import KodosiBridge
@testable import KodosiDesktopCore
import KodosiTerminal
import KodosiTerminalSessions
import Testing

@Test func `releasing renderer cancels its connection without closing the session`() throws {
    let defaults = try #require(EphemeralUserDefaults(prefix: "RendererRelease"))
    let runtime = RuntimeHandle(inbox: RuntimeEventInbox())
    let commands = CommandSink { _ in Issue.record("Renderer release must not send session.close"); return 0 }
    var disconnected: [String] = []
    let manager = TerminalSessionManager(runtimeHandle: runtime, commandSink: commands,
                                         settings: DesktopSettings(defaults: defaults),
                                         disconnectTerminal: { id, _, _ in disconnected.append(id) })
    let id = UUIDv7.generate()
    let incarnation = UUIDv7.generate()
    manager.reconcileSessions(liveSessionIds: [id], runtimeIncarnations: [id: incarnation], resizeAuthority: [id: true])
    let first = manager.session(for: id)
    manager.releaseSession(for: id)
    #expect(!first.token.isActive)
    #expect(disconnected == [id])
    let reopened = manager.session(for: id)
    #expect(reopened !== first)
    #expect(reopened.runtimeIncarnationId == incarnation)
    #expect(reopened.token.subscriptionGeneration > first.token.subscriptionGeneration)
    manager.releaseSession(for: id)
}
