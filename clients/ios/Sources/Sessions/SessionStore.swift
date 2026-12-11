import Foundation
import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions
import Observation
import UIKit

@Observable
final class SessionStore {
    private(set) var entries: [RuntimeSession] = []
    private(set) var userId: String?
    private(set) var loaded = false
    private(set) var listed = false
    @ObservationIgnored private(set) var fresh = false
    @ObservationIgnored private var listing: String?
    @ObservationIgnored private var dosiCanvases: [RuntimeSession] = []
    private(set) var revision = 0
    var watchingSessionId: String? {
        didSet {
            guard watchingSessionId != oldValue else { return }
            reportVisible()
        }
    }

    @ObservationIgnored let commands: CommandSink
    @ObservationIgnored let notices: NoticeCenter
    let canvas: CanvasStore
    @ObservationIgnored let documentPages = CanvasDocumentPages()
    @ObservationIgnored let focus: TerminalProcessFocusCoordinator
    @ObservationIgnored let live: TerminalSessionManager
    @ObservationIgnored private var left: (id: String, closing: Task<Void, Never>)?
    @ObservationIgnored private var shown: [String: Set<UUID>] = [:]
    @ObservationIgnored private var memoryWarning: any NSObjectProtocol?
    private static let leftOpenFor: Duration = .seconds(60)

    init(commands: CommandSink, notices: NoticeCenter, runtime: RuntimeHandle) {
        self.commands = commands
        self.notices = notices
        canvas = CanvasStore(commands: commands, videoPipes: runtime.videoPipes)
        let focus = TerminalProcessFocusCoordinator(commands: commands)
        self.focus = focus
        live = TerminalSessionManager(
            runtimeHandle: runtime,
            commandSink: commands,
            style: { TerminalAppearance.style(look: $0) },
            onFocusResult: { sessionId, incarnation, requestId, accepted in
                focus.applyResult(sessionId: sessionId, runtimeIncarnationId: incarnation, requestId: requestId, accepted: accepted)
            },
        )
        memoryWarning = NotificationCenter.default.addObserver(
            forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main,
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.closeLeft()
                self?.documentPages.trimUnused()
            }
        }
    }

    var needsYou: [RuntimeSession] {
        SessionCatalog.needsYou(entries)
    }

    func reset(userId: String?) {
        releaseLive()
        documentPages.closeAll()
        self.userId = userId
        entries = []
        dosiCanvases = []
        canvas.observe([])
        loaded = false
        listed = false
        fresh = false
        listing = nil
        watchingSessionId = nil
    }

    func stale() {
        fresh = false
    }

    func reportVisible() {
        let visible = watchingSessionId.map { [JSONValue.string($0)] } ?? []
        commands.perform("session.visible", [
            "sessionIds": .array(visible), "watching": .bool(watchingSessionId != nil), "onScreen": .bool(true),
        ])
    }

    func releaseAll() {
        releaseLive()
        documentPages.closeAll()
        watchingSessionId = nil
    }

    func session(_ id: String) -> RuntimeSession? {
        entries.first { $0.id == id }
    }

    func replacement(of session: RuntimeSession) -> RuntimeSession? {
        guard let owner = session.ownerUserId, let host = session.hostDeviceId else { return nil }
        return entries.restart(of: session.id, owner: owner, host: host)
    }

    func pick(_ face: SessionFace, of id: String) {
        commands.perform("session.face", ["sessionId": .string(id), "face": .string(face.rawValue)])
    }

    func sign(of session: RuntimeSession) -> StatusSign.Form? {
        session.sign(unseen: session.unseen)
    }

    func watch(_ sessionId: String, _ watching: Bool) {
        if watching {
            if watchingSessionId != sessionId {
                watchingSessionId = sessionId
            }
        } else if watchingSessionId == sessionId {
            watchingSessionId = nil
        }
    }

    func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "sessions.snapshot":
            try receiveSnapshot(event)
        case "session.result":
            settleList(event, fresh: true)
        case "document.opened", "document.lost", "document.frame", "document.closed":
            canvas.receive(event)
        case "session.file":
            live.receiveFile(event)
        default:
            break
        }
    }

    private func receiveSnapshot(_ event: RuntimeEvent) throws {
        let received: [RuntimeSession] = try event.value("sessions")
        guard Set(received.map(\.id)).count == received.count else {
            throw RuntimeError.invalidResponse(String(localized: "Kodosi got a session list it cannot read."))
        }
        revision += 1
        guard !loaded || received != entries else { return }
        let before = Dictionary(uniqueKeysWithValues: entries.map { ($0.id, $0) })
        let ids = Set(received.map(\.id))
        entries = received
        canvas.observe(received + dosiCanvases)
        loaded = true
        for value in received {
            if let old = before[value.id], old.incarnationId != value.incarnationId {
                focus.releaseSession(sessionId: value.id)
            }
        }
        for id in Set(before.keys).subtracting(ids) {
            focus.releaseSession(sessionId: id)
        }
        live.reconcile(with: received)
        if let left, session(left.id)?.isConnected != true {
            closeLeft()
        }
    }

    func observe(dosiCanvases canvases: [RuntimeSession]) {
        dosiCanvases = canvases
        canvas.observe(entries + canvases)
    }

    func list() {
        let request = UUIDv7.generate()
        listing = request
        commands.perform("session.list", ["requestId": .string(request)])
    }

    func absorb(error event: RuntimeEvent) {
        settleList(event, fresh: false)
    }

    private func settleList(_ event: RuntimeEvent, fresh: Bool) {
        guard let listing, event.string("requestId") == listing else { return }
        self.listing = nil
        listed = true
        self.fresh = self.fresh || fresh
    }

    func refresh() async {
        let before = revision
        commands.perform("session.list")
        await RefreshWait.until { revision != before }
    }

    func notificationTarget(_ id: String) async -> RuntimeSession? {
        if let known = entries.notificationTarget(id) {
            return known
        }
        _ = try? await commands.request("session.list")
        return entries.notificationTarget(id)
    }

    func start(_ session: SessionStart) async throws -> String? {
        try await commands.request("session.create", session.fields).string("sessionId")
    }

    func open(_ sessionId: String) async throws {
        _ = try await commands.request("session.openRemote", ["sessionId": .string(sessionId)])
    }

    func disconnect(_ sessionId: String) {
        commands.perform("session.disconnect", ["sessionId": .string(sessionId)])
    }

    func show(_ sessionId: String, on surface: UUID) {
        shown[sessionId, default: []].insert(surface)
        guard let left, left.id == sessionId else { return }
        self.left = nil
        left.closing.cancel()
    }

    func leave(_ sessionId: String, from surface: UUID) {
        guard hide(sessionId, from: surface) else { return }
        closeLeft()
        let closing = Task { [weak self] in
            try? await Task.sleep(for: Self.leftOpenFor)
            guard !Task.isCancelled else { return }
            self?.closeLeft()
        }
        left = (sessionId, closing)
    }

    func forget(_ sessionId: String, from surface: UUID) {
        if hide(sessionId, from: surface) {
            release(sessionId)
        }
    }

    /// Returns `true` when no other surface shows the session.
    private func hide(_ sessionId: String, from surface: UUID) -> Bool {
        shown[sessionId]?.remove(surface)
        guard shown[sessionId]?.isEmpty != false else { return false }
        shown[sessionId] = nil
        return true
    }

    func closeLeft() {
        guard let left else { return }
        self.left = nil
        left.closing.cancel()
        release(left.id)
    }

    private func release(_ sessionId: String) {
        live.releaseSession(for: sessionId)
        disconnect(sessionId)
    }

    func mutate(_ operation: String, session target: RuntimeSession, fields: [String: JSONValue] = [:]) async throws {
        try await commands.mutate(operation, session: target, current: session(target.id), fields: fields)
    }

    func rename(_ session: RuntimeSession, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard ProductInput.validName(name), name != session.name else { return }
        act("session.rename", on: session, fields: ["name": .string(name)])
    }

    func close(_ session: RuntimeSession) {
        act("session.close", on: session)
    }

    func hide(_ session: RuntimeSession) {
        act("session.hide", on: session)
    }

    func interrupt(_ session: RuntimeSession) {
        act("session.interrupt", on: session)
    }

    func markUnread(_ session: RuntimeSession, _ unread: Bool) {
        Task {
            do {
                _ = try await commands.request("session.unread", ["sessionId": .string(session.id), "unread": .bool(unread)])
            } catch {
                notices.show(error)
            }
        }
    }

    func continueTask(_ session: RuntimeSession) {
        act("session.continue", on: session)
    }

    func showChanges(_ session: RuntimeSession) {
        act("session.changes", on: session)
    }

    func changeAgent(_ change: AgentSettings, in session: RuntimeSession) {
        act("session.agent", on: session, fields: ["change": change.json])
    }

    func leave(_ session: RuntimeSession) {
        act("session.leave", on: session)
    }

    func share(_ session: RuntimeSession, inProject projectId: String?) async throws {
        try await mutate("session.attachProject", session: session, fields: ["projectId": projectId.map(JSONValue.string) ?? .null])
    }

    func share(_ session: RuntimeSession, with people: Set<String>, expected: Set<String>) async throws {
        try await mutate("session.share", session: session, fields: [
            "userIds": .array(people.sorted().map(JSONValue.string)),
            "expectedUserIds": .array(expected.sorted().map(JSONValue.string)),
        ])
    }

    private func act(_ operation: String, on session: RuntimeSession, fields: [String: JSONValue] = [:]) {
        Task {
            do {
                try await mutate(operation, session: session, fields: fields)
            } catch {
                notices.show(error)
            }
        }
    }

    private func releaseLive() {
        left?.closing.cancel()
        left = nil
        for session in entries {
            focus.releaseSession(sessionId: session.id)
        }
        live.reconcileSessions(liveSessionIds: [])
    }
}
