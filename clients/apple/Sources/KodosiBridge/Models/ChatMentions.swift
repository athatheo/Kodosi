import Foundation

public struct ChatRelay: Decodable, Equatable, Sendable {
    public let person: String
    public let agent: String
    public let agentLabel: String
    public let session: String
    public let project: String
    public let count: Int

    private enum Key: String, CodingKey {
        case person, agent, agentLabel, session, project, count
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        person = try fields.decodeIfPresent(String.self, forKey: .person) ?? ""
        agent = try fields.decodeIfPresent(String.self, forKey: .agent) ?? ""
        agentLabel = try fields.decodeIfPresent(String.self, forKey: .agentLabel) ?? ""
        session = try fields.decodeIfPresent(String.self, forKey: .session) ?? ""
        project = try fields.decodeIfPresent(String.self, forKey: .project) ?? ""
        count = try fields.decodeIfPresent(Int.self, forKey: .count) ?? 0
    }
}

public struct ChatSaid: Decodable, Equatable, Sendable {
    public let text: String
    public let relay: ChatRelay?
    public let mentions: [ChatMention]
    public let handoff: ChatMention?
    public let pictures: [ChatPicture]
    public let files: [ChatFile]

    private enum Key: String, CodingKey {
        case text, relay, mentions, handoff, pictures, files
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        text = try fields.decode(String.self, forKey: .text)
        relay = try fields.decodeIfPresent(ChatRelay.self, forKey: .relay)
        mentions = try fields.decodeIfPresent([ChatMention].self, forKey: .mentions) ?? []
        handoff = try fields.decodeIfPresent(ChatMention.self, forKey: .handoff)
        pictures = try fields.decodeIfPresent([ChatPicture].self, forKey: .pictures) ?? []
        files = try fields.decodeIfPresent([ChatFile].self, forKey: .files) ?? []
    }
}

public struct ChatFile: Decodable, Equatable, Sendable {
    public let name: String
}

public struct ChatPicture: Decodable, Equatable, Sendable {
    public let name: String
    public let width: Int
    public let height: Int

    private enum Key: String, CodingKey {
        case name, width, height
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        name = try fields.decodeIfPresent(String.self, forKey: .name) ?? ""
        width = try fields.decodeIfPresent(Int.self, forKey: .width) ?? 0
        height = try fields.decodeIfPresent(Int.self, forKey: .height) ?? 0
    }
}

public struct ChatMention: Decodable, Equatable, Sendable {
    public let name: String
    public let agent: String

    private enum Key: String, CodingKey {
        case name, agent
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        name = try fields.decode(String.self, forKey: .name)
        agent = try fields.decodeIfPresent(String.self, forKey: .agent) ?? ""
    }
}

public struct ChatPeer: Decodable, Equatable, Identifiable, Sendable {
    public let terminal: String
    public let name: String
    public let agent: String
    public let place: String

    public var id: String {
        terminal
    }

    private enum Key: String, CodingKey {
        case terminal, name, agent, place
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        terminal = try fields.decode(String.self, forKey: .terminal)
        name = try fields.decode(String.self, forKey: .name)
        agent = try fields.decode(String.self, forKey: .agent)
        place = try fields.decodeIfPresent(String.self, forKey: .place) ?? ""
    }
}
