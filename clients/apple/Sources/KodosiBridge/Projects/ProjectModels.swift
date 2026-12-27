import Foundation

public struct ProjectEntry: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let ownerUserId: String
    public internal(set) var unread: Bool
    /// How many messages of others the person did not see.
    public internal(set) var newMessages: Int
    /// Everybody in it, by their user names.
    public let members: [ProjectMemberEntry]
}

struct ProjectNews: Decodable {
    let id: String
    let unread: Bool
    let newMessages: Int
}

public struct ProjectMemberEntry: Person, Decodable, Equatable, Sendable {
    public let userId: String
    public let handle: String
    public let displayName: String
    public let isOwner: Bool
    /// How many of their sessions in the project this person does not get, because the two are no friends.
    public let friendOnlyTerminals: Int

    public func listedName(you userId: String?) -> String {
        self.userId == userId ? String(localized: "\(personName) (you)", bundle: .module) : personName
    }
}

public struct ProjectInvitationEntry: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let projectId: String
    public let projectName: String
    public let inviterName: String
}

public struct ProjectSnapshot: Decodable {
    public let projectId: String
    public private(set) var messages: [ProjectMessage]
    /// Messages from before these that changed.
    private var replacements: [ProjectMessage]
    private let clearedPosition: UInt64
    private let lastMessagePurgeSequence: UInt64
    public let tasks: [ProjectTask]
    public let repositories: [ProjectRepository]
    public private(set) var hasOlder: Bool
    public private(set) var historyTrimmed: Bool
}

extension ProjectSnapshot {
    /// The project with this news in it. The runtime tells the news in their order, so what comes last is right.
    func with(_ news: ProjectSnapshot) -> ProjectSnapshot {
        if news.lastMessagePurgeSequence != lastMessagePurgeSequence {
            return news.lastMessagePurgeSequence > lastMessagePurgeSequence ? news : self
        }
        var next = news
        var messages = Dictionary((messages + news.messages).map { ($0.id, $0) }, uniquingKeysWith: { _, last in last })
        for message in news.replacements where messages[message.id] != nil {
            messages[message.id] = message
        }
        next.messages = messages.values.filter { $0.position > news.clearedPosition }.sorted { $0.position < $1.position }
        next.replacements = []
        next.hasOlder = hasOlder && news.hasOlder
        next.historyTrimmed = historyTrimmed || news.historyTrimmed
        return next
    }
}

public struct ProjectMessage: Decodable, Identifiable {
    public let id: String
    public let position: UInt64
    public let authorId: String
    public let authorName: String
    public let agent: String?
    public let terminalId: String?
    public let text: String
    public let deleted: Bool
    public let createdAt: String

    public func isWritten(by userId: String?) -> Bool {
        agent == nil && authorId == userId
    }
}

public struct ProjectTask: Decodable, Identifiable {
    public let id: String
    public let version: UInt64
    public let title: String
    public let description: String
    public let closed: Bool
    public let assignedTo: String?
    public let assignedName: String?
    public let terminalId: String?
    public let repositoryIds: [String]
    public let note: String?
    public let issue: ProjectIssue?
}

public struct ProjectTaskDraft: Equatable {
    public var title = ""
    public var description = ""
    public var repositoryIds: Set<String> = []
    public var issueRepositoryId: String?

    public init() {}

    public var canCreate: Bool {
        title.contains { !$0.isWhitespace }
    }
}

public struct ProjectTaskLanes {
    public let tasks: [ProjectTask]

    public init(_ tasks: [ProjectTask], repository: String?) {
        self.tasks = repository.map { id in tasks.filter { $0.repositoryIds.contains(id) } } ?? tasks
    }

    public var upForGrabs: [ProjectTask] {
        tasks.filter { !$0.closed && $0.assignedTo == nil }
    }

    public var inProgress: [ProjectTask] {
        tasks.filter { !$0.closed && $0.assignedTo != nil }
    }

    public var done: [ProjectTask] {
        tasks.filter(\.closed)
    }
}

public struct ProjectRepository: Decodable, Identifiable {
    public let id: String
    public let name: String
    public let url: String
    public let host: String
    public let owner: String
    public let repository: String
}

public struct ProjectIssue: Decodable, Identifiable {
    public var id: String {
        "\(repositoryId):\(number)"
    }

    public let repositoryId: String
    public let number: UInt64
    public let title: String
    public let url: String
    public let closed: Bool
    public let assignees: [String]

    public var address: URL? {
        guard let url = URL(string: url), ["https", "http"].contains(url.scheme?.lowercased() ?? "") else { return nil }
        return url
    }
}
