#if os(macOS)
    import Foundation
    import Observation

    /// Where an agent points: a revision and a range.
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

    /// Lives on the viewing device. The page may be replaced or closed without losing where its viewer was.
    @MainActor
    @Observable
    public final class CanvasCodeSession {
        private let sessionID: String
        private let remote: Bool
        private let owner: String?
        private let host: String?
        private let incarnation: String
        private let viewer: CommandSink.Account

        @ObservationIgnored private var handled: UInt64?
        public private(set) var pending = false
        public private(set) var requests = 0
        /// Only the last worktree and navigation target. Private to this viewer.
        @ObservationIgnored public var routeJSON: String?

        init(session: RuntimeSession, account: CommandSink.Account) {
            sessionID = session.id
            remote = session.kind == .remote
            owner = session.ownerUserId
            host = session.hostDeviceId
            incarnation = session.incarnationId
            viewer = account
        }

        /// A remote connection can get a new incarnation. Where its viewer was stays, but the old
        /// page and pipe retire, so a late reply cannot write into the next connection.
        func continuing(_ session: RuntimeSession, account: CommandSink.Account) -> CanvasCodeSession? {
            guard account == viewer, session.id == sessionID, session.ownerUserId == owner, session.hostDeviceId == host,
                  remote == (session.kind == .remote), !session.isDosi, session.connectionState != .blocked else { return nil }
            if session.incarnationId == incarnation { return self }
            guard remote, host?.isEmpty == false, owner?.isEmpty == false else { return nil }
            let next = CanvasCodeSession(session: session, account: account)
            next.routeJSON = routeJSON
            next.handled = handled
            next.pending = pending
            return next
        }

        /// Where the viewer was takes precedence over an agent location already seen here.
        public func opening(_ target: CanvasCodeTarget?) -> CanvasCodeTarget? {
            if !pending, target?.at == handled, routeJSON != nil { return nil }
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
        /// Off is off: nothing of Code stays in this app, and the runtime takes the IDE manual
        /// from the agents.
        func tellCode() {
            if !codeEnabled, !codeSessions.isEmpty {
                withMutation(keyPath: \.codeSessions) { codeSessions = [:] }
            }
            commands.request("code.show", ["enabled": .bool(codeEnabled)]) { [weak self] result in
                if case let .failure(error) = result { self?.commands.report(error) }
            }
        }

        func offersCode(_ session: RuntimeSession) -> Bool {
            codeEnabled && !session.isDosi && session.connectionState != .blocked
        }

        func hasCode(_ session: RuntimeSession) -> Bool {
            guard offersCode(session) else { return false }
            let saved = codeSessions[session.id]
            return session.canvas?.code != nil || current(session) == .code || saved?.routeJSON != nil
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

        func codeLink(_ session: String) -> PipeLink {
            links.link(to: CanvasShown.codeKey, of: session)
        }
    }
#endif
