import KodosiBridge

public struct NotesTarget: Equatable, Encodable, Sendable {
    public static let dosi = "dosi"

    let id: String
    let name: String
    let subtitle: String?
    let kind: String
    let state: String

    public static func list(_ sessions: [RuntimeSession], dosiLine: String?, dosiWorking: Bool) -> [Self] {
        var targets: [Self] = []
        if let dosiLine {
            targets.append(Self(id: dosi, name: "Dosi", subtitle: dosiLine, kind: dosi, state: dosiWorking ? "working" : "idle"))
        }
        for session in sessions {
            guard let id = chatID(session) else { continue }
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
            targets.append(Self(id: id, name: session.name, subtitle: subtitle, kind: "session", state: state))
        }
        return targets
    }

    public static func session(for id: String, in sessions: [RuntimeSession]) -> RuntimeSession? {
        sessions.first { chatID($0) == id }
    }

    private static func chatID(_ session: RuntimeSession) -> String? {
        guard session.isOwner, !session.hidden, !session.isDosi,
              session.agent.isAgent, session.face != nil, session.shownFace == .chat else { return nil }
        #if os(iOS)
            guard session.canOpen, session.status != .offline else { return nil }
        #else
            guard session.canControl else { return nil }
        #endif
        return "chat:\(session.id):\(session.incarnationId):\(session.agent.rawValue)"
    }
}
