import Foundation
import KodosiBridge
import KodosiDesign

enum SessionCatalog {
    static func needsYou(_ sessions: [RuntimeSession]) -> [RuntimeSession] {
        sessions.filter { $0.needsUser && $0.canCall }
    }

    /// Matches the APNs badge count: only owned, waiting terminals with unseen attention.
    static func unseenWaits(_ sessions: [RuntimeSession]) -> Int {
        sessions.count { $0.isOwner && $0.needsUser && $0.attention }
    }

    static func newTerminal(on computer: SessionComputerGroup, online: [String]) -> NewSessionRequest? {
        guard computer.owner == nil, let id = computer.computerId, online.contains(id) else { return nil }
        return NewSessionRequest(computer: id)
    }

    static func newTerminal(in folder: SessionFolderGroup, online: [String]) -> NewSessionRequest? {
        guard folder.canStartTerminal, let id = folder.computerId, online.contains(id) else { return nil }
        return NewSessionRequest(computer: id, folder: folder.directory)
    }

    static func matching(_ sessions: [RuntimeSession], query: String) -> [RuntimeSession] {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else { return sessions }
        return sessions.filter { session in
            [session.name, session.activity, session.hostLabel, session.ownerName, session.projectName, session.folderName, session.agent.label]
                .compactMap(\.self)
                .contains { $0.localizedStandardContains(query) }
        }
    }
}
