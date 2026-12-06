import Foundation
import KodosiBridge
import KodosiDesign

extension AppDependencies {
    func copyInvite() {
        inviteRequested = .now
        people.requestInvite()
    }

    func personName(_ id: String) -> String {
        people.name(of: id, account: account, projects: projects) ?? String(localized: "Guest")
    }

    func viewers(of session: RuntimeSession) -> [AvatarStack.Person] {
        (session.connectedUsers ?? []).filter { $0 != account.userId }.map { AvatarStack.Person(id: $0, name: personName($0)) }
    }

    func activity(of session: RuntimeSession) -> AgentMark.Activity {
        session.mark(rested: session.isConnected && workbench.stagedSessionIds.contains(session.id) ? .awake : .asleep)
    }

    func changeAgent(_ change: AgentSettings, in session: RuntimeSession) {
        Task {
            do {
                try await mutateSession("session.agent", session: session, fields: ["change": change.json])
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func sign(of session: RuntimeSession) -> StatusSign.Form? {
        session.sign(unseen: session.unseen)
    }

    func rename(_ session: RuntimeSession, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard ProductInput.validName(name), name != session.name else { return }
        Task {
            do {
                try await mutateSession("session.rename", session: session, fields: ["name": .string(name)])
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func close(_ session: RuntimeSession) async {
        workbench.noteClosing(session.id)
        do {
            try await mutateSession("session.close", session: session)
        } catch {
            workbench.cancelClosing(session.id)
            errorMessage = error.localizedDescription
        }
    }

    func close(_ sessions: [RuntimeSession]) {
        for session in sessions {
            Task { await close(session) }
        }
    }

    func hide(_ sessions: [RuntimeSession]) {
        for session in sessions {
            Task {
                do {
                    try await mutateSession("session.hide", session: session)
                } catch { errorMessage = error.localizedDescription }
            }
        }
    }
}

extension AppDependencies {
    func respond(to invitation: ProjectInvitationEntry, accept: Bool) {
        projects.run { [weak self] in
            try await self?.projects.respond(to: invitation, accept: accept)
            if accept {
                self?.openProject(id: invitation.projectId)
            }
        }
    }
}
