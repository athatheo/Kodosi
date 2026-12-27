import Foundation
import Observation

@MainActor
@Observable
public final class ProjectStore {
    private struct Listed: Decodable {
        let projects: [ProjectEntry]
        let invitations: [ProjectInvitationEntry]
    }

    public private(set) var entries: [ProjectEntry] = []
    public private(set) var invitations: [ProjectInvitationEntry] = []
    public private(set) var listed = false
    public private(set) var userId: String?
    public private(set) var snapshots: [String: ProjectSnapshot] = [:]
    public private(set) var departed: Set<String> = []
    /// The project whose conversation shows down to its end.
    public private(set) var reading: String?

    /// Tells of projects that the person is no longer in.
    @ObservationIgnored public var onDeparture: (Set<String>) -> Void = { _ in }
    @ObservationIgnored public let commands: CommandSink
    @ObservationIgnored private var views: [String: ProjectViewState] = [:]
    /// Rejoining the same project starts a new membership. Earlier reads belong to the old one.
    private final class Membership {
        /// A history reset can move the first message while an earlier page is in flight.
        var readingBefore: UInt64?
    }

    @ObservationIgnored private var memberships: [String: Membership] = [:]

    public init(commands: CommandSink) {
        self.commands = commands
    }

    public func reset(userId: String?) {
        self.userId = userId
        entries = []
        invitations = []
        listed = false
        snapshots = [:]
        departed = []
        reading = nil
        views = [:]
        memberships = [:]
    }

    public func view(_ projectId: String) -> ProjectViewState {
        if let state = views[projectId] {
            return state
        }
        let state = ProjectViewState(commands: commands)
        state.unsent.open(.project(projectId))
        state.readingChanged = { [weak self] in self?.follow(projectId, reading: $0) }
        views[projectId] = state
        return state
    }

    public func project(_ projectId: String) -> ProjectEntry? {
        entries.first { $0.id == projectId }
    }

    public func newMessages(in projectId: String) -> Int {
        project(projectId)?.newMessages ?? 0
    }

    public func isOwner(of projectId: String) -> Bool {
        guard let userId, let project = project(projectId) else { return false }
        return project.ownerUserId == userId
    }

    public func isOwn(_ message: ProjectMessage) -> Bool {
        message.isWritten(by: userId)
    }

    public func canDelete(_ message: ProjectMessage) -> Bool {
        !message.deleted && message.authorId == userId
    }

    public func members(of projectId: String) -> [ProjectMemberEntry] {
        project(projectId)?.members ?? []
    }

    public func member(_ userId: String, in projectId: String) -> ProjectMemberEntry? {
        project(projectId)?.members.first { $0.userId == userId }
    }

    public func member(_ userId: String) -> ProjectMemberEntry? {
        entries.lazy.flatMap(\.members).first { $0.userId == userId }
    }

    public func friendOnly(in projectId: String) -> [ProjectMemberEntry] {
        members(of: projectId).filter { $0.friendOnlyTerminals > 0 }
    }

    public func otherAuthor(of message: ProjectMessage, in projectId: String) -> ProjectMemberEntry? {
        message.authorId == userId ? nil : member(message.authorId, in: projectId)
    }

    public func invitable(_ friends: [FriendEntry], to projectId: String) -> [FriendEntry] {
        let members = Set(members(of: projectId).map(\.userId))
        return friends.filter { !members.contains($0.userId) }
    }

    private func membership(_ id: String) -> Membership? {
        if let current = memberships[id] { return current }
        guard !departed.contains(id) else { return nil }
        let current = Membership()
        memberships[id] = current
        return current
    }

    private func follow(_ projectId: String, reading reads: Bool) {
        if reads {
            reading = projectId
        } else if reading == projectId {
            reading = nil
        }
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "projects.snapshot":
            try receiveList(event)
        case "projects.news":
            let news: [ProjectNews] = try event.value("news")
            for change in news {
                guard let index = entries.firstIndex(where: { $0.id == change.id }) else { continue }
                entries[index].unread = change.unread
                entries[index].newMessages = change.newMessages
            }
        case "project.snapshot":
            try take(event.value("content"))
        case "project.earlier":
            let earlier: ProjectSnapshot = try event.value("content")
            guard let before = memberships[earlier.projectId]?.readingBefore,
                  before == snapshots[earlier.projectId]?.messages.first?.position else { return }
            take(earlier)
        default:
            throw UntakenEvent()
        }
    }

    public func refresh() async {
        _ = try? await commands.request("project.list")
    }

    /// Shows the project. What is here already stays as it is, and what changes later comes by itself. So only a page
    /// with nothing on it says why.
    public func open(_ projectId: String) async {
        let member = membership(projectId)
        let state = view(projectId)
        state.failure = nil
        do {
            try await read(projectId)
        } catch is CancellationError {
            return
        } catch {
            guard snapshots[projectId] == nil, memberships[projectId] === member else { return }
            state.failure = error.localizedDescription
        }
    }

    public func read(_ projectId: String, before: UInt64? = nil) async throws {
        guard let member = membership(projectId) else { return }
        let state = view(projectId)
        guard !state.loading else { return }
        state.loading = true
        member.readingBefore = before
        defer {
            member.readingBefore = nil
            if memberships[projectId] === member { state.loading = false }
        }
        try await act(projectId, ProjectAction.read(before: before))
        if snapshots[projectId] == nil { throw RuntimeError.unavailable }
    }

    @discardableResult
    func act(_ projectId: String, _ action: JSONValue) async throws -> RuntimeEvent {
        guard let member = membership(projectId) else { throw RuntimeError.unavailable }
        let reply = try await commands.request("project.act", ["projectId": .string(projectId), "action": action])
        guard memberships[projectId] === member else { throw CancellationError() }
        return reply
    }

    private func receiveList(_ event: RuntimeEvent) throws {
        let list = try event.decoded(as: Listed.self)
        let present = Set(list.projects.map(\.id))
        entries = list.projects
        invitations = list.invitations
        listed = true
        departed.subtract(present)
        forget(Set(memberships.keys).subtracting(present))
        for id in present where memberships[id] == nil {
            memberships[id] = Membership()
        }
    }

    func forget(_ projects: Set<String>) {
        guard !projects.isEmpty else { return }
        departed.formUnion(projects)
        for project in projects {
            snapshots[project] = nil
            memberships[project] = nil
            if let state = views[project] {
                state.loading = false
                state.failure = nil
                state.readingMessage = nil
                state.repositoryFilter = nil
                state.issues = [:]
                if state.message.isEmpty, state.notes.isEmpty, state.pendingPost == nil {
                    views[project] = nil
                }
            }
        }
        onDeparture(projects)
    }

    private func take(_ news: ProjectSnapshot) {
        let projectId = news.projectId
        guard membership(projectId) != nil else { return }
        let state = view(projectId)
        if let post = state.pendingPost, news.messages.contains(where: { $0.id == post.id && isOwn($0) }) {
            state.confirmPost(post.id)
        }
        guard let previous = snapshots[projectId] else {
            snapshots[projectId] = news
            state.failure = nil
            return
        }
        snapshots[projectId] = previous.with(news)
        if previous.repositories.map(\.id) != news.repositories.map(\.id) {
            let current = Set(news.repositories.map(\.id))
            state.issues = state.issues.filter { current.contains($0.key) }
            if let filter = state.repositoryFilter, !current.contains(filter) { state.repositoryFilter = nil }
        }
    }
}
