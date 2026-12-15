import KodosiBridge

public struct NotesTarget: Equatable, Encodable, Sendable {
    public static let dosi = "dosi"

    let id: String
    let name: String
    let subtitle: String?
    let kind: String
    let state: String
    let draftOnly: Bool

    public static func list(_ sessions: [RuntimeSession], dosiLine: String?, dosiWorking: Bool, startedChat: String? = nil) -> [Self] {
        var targets: [Self] = []
        if let dosiLine {
            targets.append(Self(id: dosi, name: "Dosi", subtitle: dosiLine, kind: dosi, state: dosiWorking ? "working" : "idle", draftOnly: false))
        }
        for session in sessions {
            guard let id = chatID(session, startedChat: startedChat) else { continue }
            let parts = [session.agent.label, session.hostLabel].filter { !$0.isEmpty }
            let subtitle = parts.isEmpty ? session.workingDir : parts.joined(separator: " · ")
            let state = if session.working {
                "working"
            } else if session.needsUser {
                "waiting"
            } else if session.waiting == .done {
                "done"
            } else {
                "idle"
            }
            let target = Self(id: id, name: session.name, subtitle: subtitle, kind: "session", state: state, draftOnly: !session.canControl)
            targets.insert(target, at: session.id == startedChat ? 0 : targets.endIndex)
        }
        return targets
    }

    public static func session(for id: String, in sessions: [RuntimeSession], startedChat: String? = nil) -> RuntimeSession? {
        sessions.first { chatID($0, startedChat: startedChat) == id }
    }

    private static func chatID(_ session: RuntimeSession, startedChat: String?) -> String? {
        guard session.isOwner, !session.hidden, !session.isDosi, session.agent.isAgent else { return nil }
        #if os(iOS)
            guard session.canOpen, session.status == .running else { return nil }
        #else
            guard session.canControl else { return nil }
        #endif
        let fresh = session.id == startedChat && !session.isConnected && session.face == nil
        guard fresh || (session.face != nil && session.shownFace == .chat) else { return nil }
        return "chat:\(session.id):\(session.incarnationId):\(session.agent.rawValue)"
    }
}
