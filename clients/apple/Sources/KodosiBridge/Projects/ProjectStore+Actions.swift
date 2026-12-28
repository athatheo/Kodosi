import Foundation

public extension ProjectStore {
    func post(in projectId: String) {
        let state = view(projectId)
        guard state.canPost, let userId else { return }
        let message = state.unsent.words
        let text = message.text.trimmingCharacters(in: .whitespacesAndNewlines)
        let id = UUIDv7.generate()
        state.beginPost(ProjectMessage(
            id: id, position: 0, authorId: userId, authorName: member(userId, in: projectId)?.personName ?? userId,
            agent: nil, terminalId: nil, text: text, deleted: false, createdAt: Date.now.ISO8601Format(),
        ))
        commands.request("project.act", [
            "requestId": .string(id), "projectId": .string(projectId), "action": ProjectAction.post(text),
        ]) { [weak state] result in
            switch result {
            case .success: state?.confirmPost(id)
            case let .failure(error): state?.returnPost(id, message, because: error.localizedDescription)
            }
        }
        // It shows in the chat now. The engine keeps it until it is in the project.
        state.unsent.sent(message)
    }

    func createTask(_ draft: ProjectTaskDraft, in projectId: String) async throws {
        guard draft.canCreate else { return }
        try await act(projectId, ProjectAction.createTask(draft))
    }

    func makeTask(from message: ProjectMessage, in projectId: String) async throws {
        try await act(projectId, ["type": "taskFromMessage", "position": .uint(message.position)])
    }

    func delete(_ message: ProjectMessage, in projectId: String) async throws {
        try await act(projectId, ["type": "deleteMessage", "messageId": .string(message.id)])
    }

    func clearConversation(_ projectId: String) async throws {
        try await act(projectId, ["type": "clearConversation"])
    }

    func update(_ task: ProjectTask, in projectId: String, change: ProjectTaskChange, note: String? = nil) async throws {
        let state = view(projectId)
        try await act(projectId, ProjectAction.updateTask(task.id, change: change, note: note))
        if let note, state.notes[task.id] == note {
            state.notes[task.id] = nil
        }
        if change == .close { state.finishedTasks += 1 }
    }

    func addRepository(_ address: String, to projectId: String) async throws {
        guard !address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        try await act(projectId, ["type": "addRepository", "url": .string(address.trimmingCharacters(in: .whitespacesAndNewlines))])
    }

    func loadIssues(_ repositoryId: String, in projectId: String) async {
        guard !Task.isCancelled, snapshots[projectId]?.repositories.contains(where: { $0.id == repositoryId }) == true else { return }
        let state = view(projectId)
        let request = UUID()
        var list = state.issues[repositoryId] ?? ProjectIssueList()
        list.failure = nil
        list.request = request
        state.issues[repositoryId] = list
        do {
            let reply = try await act(projectId, ["type": "issues", "repositoryId": .string(repositoryId)])
            list.entries = try reply.value("issues")
        } catch {
            if !(error is CancellationError) { list.failure = error.localizedDescription }
        }
        guard state.issues[repositoryId]?.request == request else { return }
        list.request = nil
        state.issues[repositoryId] = list
    }

    func importIssue(_ number: UInt64, from repositoryId: String, in projectId: String) async throws {
        try await act(projectId, ["type": "importIssue", "repositoryId": .string(repositoryId), "number": .uint(number)])
    }

    func create(
        name: String, inviting friends: [String], folder: (launcher: LauncherState, path: String)?,
        resuming created: (id: String, launcher: LauncherState)?, remember: (String, LauncherState) -> Void,
    ) async throws -> String {
        let projectId = created?.id ?? UUIDv7.generate()
        if created == nil {
            let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
            _ = try await commands.request("project.create", ["requestId": .string(projectId), "name": .string(name)])
        } else if let created, created.launcher !== folder?.launcher {
            try await created.launcher.setProjectFolder(projectId, path: nil)
        }
        if let folder {
            remember(projectId, folder.launcher)
            try await folder.launcher.setProjectFolder(projectId, path: folder.path)
        }
        var missed = 0
        for friend in friends {
            do {
                try await invite(friend, to: projectId)
            } catch RuntimeError.declined {
                continue
            } catch {
                missed += 1
            }
        }
        if missed > 0 {
            commands.onFailure(String(localized: "Some invitations did not go out. Invite them again from the project.", bundle: .module))
        }
        return projectId
    }

    func invite(_ userId: String, to projectId: String) async throws {
        _ = try await commands.request("project.invite", ["projectId": .string(projectId), "userId": .string(userId)])
    }

    func respond(to invitation: ProjectInvitationEntry, accept: Bool) async throws {
        let operation = accept ? "project.invitation.accept" : "project.invitation.reject"
        _ = try await commands.request(operation, ["invitationId": .string(invitation.id)])
    }

    func rename(_ projectId: String, to name: String) async throws {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, name != project(projectId)?.name else { return }
        _ = try await commands.request("project.rename", ["projectId": .string(projectId), "name": .string(name)])
    }

    func delete(_ projectId: String) async throws {
        _ = try await commands.request("project.delete", ["projectId": .string(projectId)])
        forget([projectId])
    }

    func leave(_ projectId: String) async throws {
        _ = try await commands.request("project.leave", ["projectId": .string(projectId)])
        forget([projectId])
    }

    func remove(_ member: ProjectMemberEntry, from projectId: String) async throws {
        _ = try await commands.request("project.removeMember", ["projectId": .string(projectId), "userId": .string(member.userId)])
    }

    func markUnread(_ projectId: String, _ unread: Bool) {
        commands.perform("project.unread", ["projectId": .string(projectId), "unread": .bool(unread)])
    }
}
