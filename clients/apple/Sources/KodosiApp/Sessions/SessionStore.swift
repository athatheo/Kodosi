import Foundation
import KodosiBridge
import KodosiDesign
import KodosiTerminal
import KodosiTerminalSessions
import Observation

/// The sessions of the account with their terminals, chats and canvases, and what a person can ask of a session.
@MainActor
@Observable
public final class SessionStore {
    @Observable
    fileprivate final class Entry {
        var session: RuntimeSession

        init(_ session: RuntimeSession) {
            self.session = session
        }
    }

    /// All sessions, in the order of the list. The hidden and the closing ones come last. They change with each step of an agent, so
    /// a view reads `session` for the ones that it shows, and `ids`, `ofProject` or `ofPerson` for the rest.
    public private(set) var entries: [RuntimeSession] = [] {
        didSet {
            index()
            changed(oldValue)
        }
    }

    private var known: [String: Entry] = [:]
    /// The sessions that are not about to end, by their project.
    public private(set) var ofProject: [String: [String]] = [:]
    /// The sessions in the list, by their owner.
    private var ofPerson: [String: [String]] = [:]
    /// How many sessions wait for the person.
    public private(set) var calls = 0
    /// The session of this computer whose agent uses an app now.
    public private(set) var usingApp: RuntimeSession?
    /// The list as a person sees it.
    public private(set) var computers: [SessionComputer] = []
    /// No session is missing now.
    public private(set) var complete = false
    /// None was missing once, so an empty list means that there is none.
    public private(set) var listed = false
    @ObservationIgnored private var dosiCanvases: [RuntimeSession] = []
    /// The order that the person chose, until the runtime has it.
    @ObservationIgnored private var arrangement: [String]?

    @ObservationIgnored public let commands: CommandSink
    public let canvas: CanvasStore
    public let chats: ChatStore
    @ObservationIgnored public let links: PipeLinks
    @ObservationIgnored public let documentPages = CanvasDocumentPages()
    @ObservationIgnored public let marksPages = CanvasMarksPages()
    @ObservationIgnored public let live: LiveTerminals
    /// Runs for every change of the list, also when it empties, before anything else reads it.
    @ObservationIgnored public var changed: (_ before: [RuntimeSession]) -> Void = { _ in }
    /// Runs for a new list of the runtime, once the canvases, chats and terminals follow it.
    @ObservationIgnored public var settled: (_ before: [RuntimeSession]) -> Void = { _ in }
    /// Runs for each list in which no session is missing.
    @ObservationIgnored public var completed: (_ sessions: [RuntimeSession]) -> Void = { _ in }

    public init(commands: CommandSink, runtime: RuntimeHandle, style: @escaping @MainActor (TerminalLook) -> TerminalStyle) {
        self.commands = commands
        links = PipeLinks(commands: commands, videoPipes: runtime.videoPipes)
        canvas = CanvasStore(commands: commands, links: links)
        chats = ChatStore(commands: commands, links: links)
        live = LiveTerminals(runtime: runtime, commands: commands, style: style)
    }

    public func reset() {
        live.reconcile(with: [])
        entries = []
        computers = []
        dosiCanvases = []
        arrangement = nil
        complete = false
        listed = false
        documentPages.closeAll()
        marksPages.closeAll()
        observe()
    }

    /// The sessions in the list, from its first to its last.
    public var ids: [String] {
        computers.flatMap(\.sessionIds)
    }

    public var shown: [RuntimeSession] {
        sessions(ids)
    }

    /// Who reads one session here hears of the changes to this one only.
    public func session(_ id: String) -> RuntimeSession? {
        known[id]?.session
    }

    public func sessions(_ ids: [String]) -> [RuntimeSession] {
        ids.compactMap(session)
    }

    public func inProject(_ id: String) -> [RuntimeSession] {
        sessions(ofProject[id] ?? [])
    }

    public func sharedBy(_ friend: String) -> [RuntimeSession] {
        sessions(ofPerson[friend] ?? [])
    }

    private func index() {
        let ids = Set(entries.map(\.id))
        var next = known.filter { ids.contains($0.key) }
        for session in entries {
            if let entry = next[session.id] {
                if entry.session != session { entry.session = session }
            } else {
                next[session.id] = Entry(session)
            }
        }
        if next.count != known.count || next.keys != known.keys { known = next }
        let running = entries.filter { $0.status != .closing }
        keep(\.ofProject, running.ids(by: \.projectId))
        keep(\.ofPerson, running.filter { !$0.hidden }.ids(by: \.ownerUserId))
        keep(\.calls, entries.count(where: \.needsYou))
    }

    /// Views that read the value draw again only when it is another one.
    private func keep<Value: Equatable>(_ value: ReferenceWritableKeyPath<SessionStore, Value>, _ next: Value) {
        if self[keyPath: value] != next { self[keyPath: value] = next }
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "sessions.snapshot":
            if case let .sessions(list) = event.frequent { try receive(list) }
        case "session.file":
            try live.receiveFile(event)
        case "pipe.opened", "pipe.lost", "pipe.closed":
            links.receive(event)
        default:
            throw UntakenEvent()
        }
    }

    private func receive(_ list: SessionList) throws {
        let (sessions, before) = (list.sessions, entries)
        if sessions != before { entries = sessions }
        keep(\.computers, arrangement.map(list.computers.arranged) ?? list.computers)
        keep(\.complete, list.complete)
        if complete, !listed {
            listed = true
            #if os(macOS)
                canvas.tellCode()
                canvas.findCodeDrafts { [weak self] in self?.session($0) }
            #endif
        }
        if sessions != before {
            observe()
            live.reconcile(with: sessions)
            settled(before)
        }
        if complete { completed(sessions) }
    }

    /// Dosi's canvases belong to sessions that are not in the list.
    public func observe(dosiCanvases canvases: [RuntimeSession]) {
        dosiCanvases = canvases
        observe()
    }

    #if os(macOS)
        public func showCode(_ enabled: Bool) {
            guard canvas.codeEnabled != enabled else { return }
            canvas.codeEnabled = enabled
            if listed { canvas.tellCode() }
            observe()
            if enabled, complete { canvas.findCodeDrafts { [weak self] in self?.session($0) } }
        }
    #endif

    private func observe() {
        let all = entries + dosiCanvases
        let ids = Set(all.map(\.id))
        canvas.observe(all)
        documentPages.keep(ids)
        marksPages.keep(ids)
        chats.keep(ids)
        keep(\.usingApp, all.first { $0.kind == .local && $0.window != nil })
    }

    public func refresh() async {
        _ = try? await commands.request("session.list")
    }

    public func start(_ session: SessionStart) async throws -> String? {
        try await commands.request("session.create", session.json).string("sessionId")
    }

    /// A name for the branch of a new session.
    public func suggestedBranch() async -> String? {
        try? await commands.request("session.suggestBranch").string("branch")
    }

    public func open(_ id: String) async throws {
        _ = try await commands.request("session.openRemote", ["sessionId": .string(id)])
    }

    public func disconnect(_ id: String) {
        commands.perform("session.disconnect", ["sessionId": .string(id)])
    }

    public func pick(_ face: SessionFace, of id: String) {
        commands.perform("session.face", ["sessionId": .string(id), "face": .string(face.rawValue)])
    }

    /// Puts the sessions of a folder in this order.
    public func arrange(_ ids: [String], in folder: SessionFolder) {
        arrange(ids, "session.arrange", ["folderId": .string(folder.id), "sessionIds": .strings(ids)])
    }

    /// Puts the folders of a computer in this order.
    public func arrange(folders ids: [String]) {
        arrange(ids, "session.arrangeFolders", ["folderIds": .strings(ids)])
    }

    private func arrange(_ ids: [String], _ operation: String, _ fields: JSONValue) {
        let before = computers
        arrangement = ids
        keep(\.computers, before.arranged(ids))
        commands.request(operation, fields) { [weak self] result in
            guard let self, arrangement == ids else { return }
            arrangement = nil
            if case let .failure(error) = result {
                keep(\.computers, before)
                commands.report(error)
            }
        }
    }

    public func markUnread(_ session: RuntimeSession, _ unread: Bool) {
        commands.perform("session.unread", ["sessionId": .string(session.id), "unread": .bool(unread)])
    }

    public func mutate(_ operation: String, session target: RuntimeSession, fields: JSONValue = [:]) async throws {
        try await commands.mutate(operation, session: target, current: session(target.id), fields: fields)
    }

    public func rename(_ session: RuntimeSession, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, name != session.name else { return }
        act("session.rename", on: session, fields: ["name": .string(name)])
    }

    public func close(_ session: RuntimeSession) {
        act("session.close", on: session)
    }

    public func hide(_ session: RuntimeSession) {
        act("session.hide", on: session)
    }

    public func interrupt(_ session: RuntimeSession) {
        act("session.interrupt", on: session)
    }

    public func continueTask(_ session: RuntimeSession) {
        act("session.continue", on: session)
    }

    public func showChanges(_ session: RuntimeSession) {
        act("session.changes", on: session)
    }

    public func changeAgent(_ change: AgentSettings, in session: RuntimeSession) {
        act("session.agent", on: session, fields: ["change": change.json])
    }

    public func leave(_ session: RuntimeSession) {
        act("session.leave", on: session)
    }

    private func act(_ operation: String, on session: RuntimeSession, fields: JSONValue = [:]) {
        commands.attempt { [weak self] in try await self?.mutate(operation, session: session, fields: fields) }
    }
}

private extension [RuntimeSession] {
    func ids(by key: (RuntimeSession) -> String?) -> [String: [String]] {
        reduce(into: [:]) { groups, session in key(session).map { groups[$0, default: []].append(session.id) } }
    }
}
