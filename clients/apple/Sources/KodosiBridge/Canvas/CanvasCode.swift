#if os(macOS)
    import Foundation
    import Observation

    /// An agent may point to a revision and a range. It cannot change a draft.
    public struct CanvasCodeTarget: Codable, Equatable, Sendable {
        public let at: UInt64
        public let root: String
        public let kind: String
        public let path: String?
        public let commit: String?
        public let from: UInt32?
        public let to: UInt32?
        public let startColumn: UInt32?
        public let endColumn: UInt32?
        public let side: String?
        public let staged: Bool
        public let agent: String?
        public let version: String?

        public var name: String {
            path?.split(separator: "/").last.map(String.init) ?? commit.map { String($0.prefix(8)) } ?? ""
        }
    }

    /// Lives on the viewing device. The page may be replaced or closed without losing the last draft it sent.
    @MainActor
    @Observable
    public final class CanvasCodeSession {
        fileprivate let sessionID: String
        private let remote: Bool
        private let owner: String?
        private let host: String?
        fileprivate let incarnation: String
        fileprivate let viewer: CommandSink.Account

        @ObservationIgnored private var handled: UInt64?
        public private(set) var pending = false
        public private(set) var requests = 0
        @ObservationIgnored public var draft: [String: String]?
        fileprivate enum Recovery { case unknown, waiting, loaded }
        fileprivate var recovery = Recovery.unknown
        @ObservationIgnored fileprivate var dirty = false
        /// Only the last worktree and navigation target. Private to this viewer like the draft.
        @ObservationIgnored public var routeJSON: String?

        init(session: RuntimeSession, account: CommandSink.Account) {
            sessionID = session.id
            remote = session.kind == .remote
            owner = session.ownerUserId
            host = session.hostDeviceId
            incarnation = session.incarnationId
            viewer = account
        }

        /// A remote connection can get a new incarnation. Keep its private copy but retire
        /// the old page and pipe, so a late reply cannot write into the next connection.
        func continuing(_ session: RuntimeSession, account: CommandSink.Account) -> CanvasCodeSession? {
            guard account == viewer, session.id == sessionID, session.ownerUserId == owner, session.hostDeviceId == host,
                  remote == (session.kind == .remote), !session.isDosi, session.connectionState != .blocked else { return nil }
            if session.incarnationId == incarnation { return self }
            guard remote, host?.isEmpty == false, owner?.isEmpty == false else { return nil }
            let next = CanvasCodeSession(session: session, account: account)
            next.draft = draft
            next.recovery = recovery
            next.dirty = dirty
            next.routeJSON = routeJSON
            next.handled = handled
            next.pending = pending
            return next
        }

        /// A recovered draft or route takes precedence over an agent location already seen here.
        public func opening(_ target: CanvasCodeTarget?) -> CanvasCodeTarget? {
            if !pending, target?.at == handled, draft != nil || routeJSON != nil { return nil }
            return target
        }

        public func pointed(_ target: CanvasCodeTarget?, waiting: Bool) {
            pending = waiting
            if !waiting { handled = target?.at }
        }

        public func accept() {
            guard pending else { return }
            pending = false
            requests += 1
        }
    }

    public extension CanvasStore {
        /// Check even while the pane is hidden or the setting has since been turned off.
        var hasCodeDrafts: Bool {
            codeSessions.values.contains { $0.draft != nil }
        }

        func hasCodeDraft(in session: String) -> Bool {
            access(keyPath: \.codeSessions)
            let code = codeSessions[session]
            return code?.draft != nil || code?.recovery == .waiting
        }

        /// One request for the entire desktop, with no text or paths.
        func findCodeDrafts(_ session: @escaping (String) -> RuntimeSession?) {
            guard codeEnabled else { return }
            let account = commands.account
            commands.request("codeDraft.list") { [weak self] result in
                guard let self, commands.account == account,
                      let ids: [String] = try? result.get().value("ids"), !ids.isEmpty else { return }
                // A closed canvas has no editor to observe yet. Refresh the
                // switch for the initial list without tracking each keystroke.
                withMutation(keyPath: \.codeSessions) {
                    for id in ids {
                        guard let current = session(id), offersCode(current) else { continue }
                        let code = codeSession(current)
                        if code.recovery == .unknown { code.recovery = .waiting }
                    }
                }
            }
        }

        func offersCode(_ session: RuntimeSession) -> Bool {
            codeEnabled && !session.isDosi && session.connectionState != .blocked
        }

        func hasCode(_ session: RuntimeSession) -> Bool {
            guard offersCode(session) else { return false }
            let saved = codeSessions[session.id]
            return session.canvas?.code != nil || current(session) == .code || hasCodeDraft(in: session.id) || saved?.routeJSON != nil
        }

        func waitingForCode(_ session: RuntimeSession) -> Bool {
            offersCode(session) && (isNew(.code, in: session.id) || codeSessions[session.id]?.pending == true)
        }

        func codeSession(_ session: RuntimeSession) -> CanvasCodeSession {
            let previous = codeSessions[session.id]
            let code = previous?.continuing(session, account: commands.account)
                ?? CanvasCodeSession(session: session, account: commands.account)
            if code !== previous { codeSessions[session.id] = code }
            return code
        }

        private func owns(_ code: CanvasCodeSession) -> Bool {
            codeSessions[code.sessionID] === code && commands.account == code.viewer
        }

        /// Finish the private read before mounting the editor. A late reply cannot
        /// replace an edit, a discard, or a draft on a different account.
        func restoreCode(_ code: CanvasCodeSession) async throws {
            guard code.recovery != .loaded else { return }
            let answer = try await commands.request("codeDraft.read", [
                "sessionId": .string(code.sessionID), "incarnationId": .string(code.incarnation),
            ])
            guard owns(code), code.recovery != .loaded, !Task.isCancelled else { return }
            code.draft = try answer.value("draft", as: [String: String]?.self)
            code.recovery = .loaded
        }

        func keepCode(_ draft: [String: String]?, in code: CanvasCodeSession) {
            guard owns(code) else { return }
            let first = code.draft == nil
            if code.recovery != .loaded { code.recovery = .loaded }
            code.draft = draft
            // Retain every keystroke in memory, but serialize at most one copy
            // each quarter second. Send first edits and removals immediately.
            if first || draft == nil {
                persist(code)
            } else {
                code.dirty = true
                guard pendingCodeSave == nil else { return }
                pendingCodeSave = Task { [weak self] in
                    try? await Task.sleep(for: .milliseconds(250))
                    if !Task.isCancelled { self?.flushCodeDrafts() }
                }
            }
        }

        func flushCodeDrafts() {
            pendingCodeSave?.cancel()
            pendingCodeSave = nil
            for code in codeSessions.values where code.dirty {
                persist(code)
            }
        }

        private func persist(_ code: CanvasCodeSession) {
            guard owns(code) else { return }
            code.dirty = false
            commands.request("codeDraft.save", [
                "sessionId": .string(code.sessionID), "incarnationId": .string(code.incarnation),
                "draft": code.draft.map { .object($0.mapValues(JSONValue.string)) } ?? .null,
            ]) { [weak self] result in
                if case let .failure(error) = result { self?.commands.report(error) }
            }
        }

        func codeLink(_ session: String) -> PipeLink {
            links.link(to: CanvasShown.codeKey, of: session)
        }
    }
#endif
