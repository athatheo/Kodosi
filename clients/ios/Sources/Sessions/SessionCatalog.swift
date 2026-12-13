import Foundation
import KodosiBridge
import KodosiDesign

enum SessionCatalog {
    static func needsYou(_ sessions: [RuntimeSession]) -> [RuntimeSession] {
        sessions.filter { $0.needsUser && $0.canCall }
    }

    static func unseenWaits(_ sessions: [RuntimeSession]) -> Int {
        sessions.count { $0.isOwner && $0.needsUser && $0.attention }
    }

    static func newSession(on computer: SessionComputerGroup, online: Set<String>) -> NewSessionRequest? {
        guard computer.owner == nil, let id = computer.computerId, online.contains(id) else { return nil }
        return NewSessionRequest(computer: id)
    }

    static func newSession(in folder: SessionFolderGroup, online: Set<String>) -> NewSessionRequest? {
        guard folder.canStartTerminal, let id = folder.computerId, online.contains(id) else { return nil }
        return NewSessionRequest(computer: id, folder: folder.directory)
    }

    static func matching(_ sessions: [RuntimeSession], query: String) -> [RuntimeSession] {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return sessions.filter { session in
            guard !session.hidden else { return false }
            return query.isEmpty
                || session.name.localizedStandardContains(query)
                || session.activity?.localizedStandardContains(query) == true
                || session.hostLabel.localizedStandardContains(query)
                || session.ownerName?.localizedStandardContains(query) == true
                || session.projectName?.localizedStandardContains(query) == true
                || session.folderName?.localizedStandardContains(query) == true
                || session.repositoryName?.localizedStandardContains(query) == true
                || session.agent.label.localizedStandardContains(query)
        }
    }
}
