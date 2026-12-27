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
        private let owner: String?
        private let host: String?
        private let incarnation: String
        private let viewer: CommandSink.Account

        @ObservationIgnored private var handled: UInt64?
        public private(set) var pending = false
        public private(set) var requests = 0
        @ObservationIgnored public var draft: [String: String]?
        /// Only the last worktree and navigation target. Private to this viewer like the draft.
        @ObservationIgnored public var routeJSON: String?

        init(session: RuntimeSession, account: CommandSink.Account) {
            owner = session.ownerUserId
            host = session.hostDeviceId
            incarnation = session.incarnationId
            viewer = account
        }

        func belongs(to session: RuntimeSession, account: CommandSink.Account) -> Bool {
            account == viewer && session.ownerUserId == owner && session.hostDeviceId == host && session.incarnationId == incarnation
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
            codeSessions[session]?.draft != nil
        }

        func offersCode(_ session: RuntimeSession) -> Bool {
            codeEnabled && !session.isDosi
        }

        func hasCode(_ session: RuntimeSession) -> Bool {
            guard offersCode(session) else { return false }
            let saved = codeSessions[session.id]
            return session.canvas?.code != nil || current(session) == .code || saved?.draft != nil || saved?.routeJSON != nil
        }

        func waitingForCode(_ session: RuntimeSession) -> Bool {
            offersCode(session) && (isNew(.code, in: session.id) || codeSessions[session.id]?.pending == true)
        }

        func codeSession(_ session: RuntimeSession) -> CanvasCodeSession {
            if let code = codeSessions[session.id], code.belongs(to: session, account: commands.account) {
                return code
            }
            let code = CanvasCodeSession(session: session, account: commands.account)
            codeSessions[session.id] = code
            return code
        }

        func codeLink(_ session: String) -> PipeLink {
            links.link(to: CanvasShown.codeKey, of: session)
        }
    }
#endif
