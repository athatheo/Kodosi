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
        @ObservationIgnored fileprivate var checked = false
        fileprivate var waitingOnDisk = false
        @ObservationIgnored fileprivate var pendingSave: Task<Void, Never>?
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
            next.checked = checked
            next.waitingOnDisk = waitingOnDisk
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
            let code = codeSessions[session]
            return code?.draft != nil || code?.waitingOnDisk == true
        }

        /// One request for the entire desktop, with no text or paths.
        func findCodeDrafts(_ sessions: [RuntimeSession]) {
            guard codeEnabled, !sessions.isEmpty else { return }
            let account = commands.account
            commands.request("codeDraft.list") { [weak self] result in
                guard let self, commands.account == account,
                      let ids: [String] = try? result.get().value("ids") else { return }
                for session in sessions where ids.contains(session.id) && offersCode(session) {
                    let code = codeSession(session)
                    if !code.checked { code.waitingOnDisk = true }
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
            let code = codeSessions[session.id]?.continuing(session, account: commands.account)
                ?? CanvasCodeSession(session: session, account: commands.account)
            codeSessions[session.id] = code
            return code
        }

        /// Finish the private read before mounting the editor. A late reply cannot
        /// replace an edit, a discard, or a draft on a different account.
        func restoreCode(_ code: CanvasCodeSession) async throws {
            guard !code.checked else { return }
            let answer = try await commands.request("codeDraft.read", [
                "sessionId": .string(code.sessionID), "incarnationId": .string(code.incarnation),
            ])
            guard codeSessions[code.sessionID] === code, commands.account == code.viewer,
                  !code.checked, !Task.isCancelled else { return }
            code.draft = try answer.value("draft", as: [String: String]?.self)
            code.checked = true
            code.waitingOnDisk = false
        }

        /// A name is enough for the offer. Only a deliberate Open transfers
        /// the saved copy from the closed session into this one.
        func recoverCode(_ code: CanvasCodeSession, root: String, claim: String?, discard: Bool) async throws -> [String: String]? {
            guard commands.account == code.viewer, codeSessions[code.sessionID] === code, code.draft == nil else { throw RuntimeError.accountChanged }
            let answer = try await commands.request("codeDraft.recover", [
                "sessionId": .string(code.sessionID), "incarnationId": .string(code.incarnation),
                "folder": .string(root), "claim": claim.map(JSONValue.string) ?? .null, "discard": .bool(discard),
            ])
            guard commands.account == code.viewer, codeSessions[code.sessionID] === code, code.draft == nil else { throw RuntimeError.accountChanged }
            if claim != nil {
                code.draft = try answer.value("draft", as: [String: String]?.self)
                return code.draft
            }
            guard let id = answer.string("id"), let path = answer.string("path") else { return nil }
            return ["id": id, "path": path]
        }

        func keepCode(_ draft: [String: String]?, in code: CanvasCodeSession) {
            guard codeSessions[code.sessionID] === code, commands.account == code.viewer else { return }
            let first = code.draft == nil
            code.checked = true
            code.draft = draft
            // Retain every keystroke in memory, but serialize at most one copy
            // each quarter second. Send first edits and removals immediately.
            if first || draft == nil {
                persist(code)
            } else if code.pendingSave == nil {
                code.pendingSave = Task { [weak self, weak code] in
                    try? await Task.sleep(for: .milliseconds(250))
                    guard let code, !Task.isCancelled else { return }
                    self?.persist(code)
                }
            }
        }

        func flushCodeDrafts() {
            for code in codeSessions.values where code.pendingSave != nil {
                persist(code)
            }
        }

        private func persist(_ code: CanvasCodeSession) {
            code.pendingSave?.cancel()
            code.pendingSave = nil
            guard codeSessions[code.sessionID] === code, commands.account == code.viewer else { return }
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
