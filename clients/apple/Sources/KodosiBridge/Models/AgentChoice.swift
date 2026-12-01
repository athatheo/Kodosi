import Foundation

public struct AgentChoice: Decodable, Equatable, Sendable {
    public var agent: String?
    public var picks: [AgentPick]
    /// The person chose whether the agents that have a chat open in it or in their terminal.
    public var viewChosen: Bool

    public init(agent: String? = nil, picks: [AgentPick] = [], viewChosen: Bool = false) {
        self.agent = agent
        self.picks = picks
        self.viewChosen = viewChosen
    }

    public func pick(_ agent: String) -> AgentPick {
        picks.first { $0.agent == agent } ?? AgentPick(agent: agent)
    }

    public mutating func apply(_ change: AgentChoiceChange) {
        switch change {
        case let .tab(agent):
            self.agent = agent
        case let .pick(pick):
            if pick.chat != self.pick(pick.agent).chat {
                viewChosen = true
            }
            if let index = picks.firstIndex(where: { $0.agent == pick.agent }) {
                picks[index] = pick
            } else {
                picks.append(pick)
            }
        case let .view(chat):
            for index in picks.indices {
                picks[index].chat = chat
            }
            viewChosen = true
        }
    }
}

public struct AgentPick: Decodable, Equatable, Sendable {
    public var agent: String
    public var account: String?
    public var model: String?
    public var effort: String?
    public var context: String?
    public var permissions: AgentPermissions?
    public var output: AgentOutput?
    public var fast: Bool
    public var chat: Bool

    public init(
        agent: String, account: String? = nil, model: String? = nil, effort: String? = nil, context: String? = nil,
        permissions: AgentPermissions? = nil, output: AgentOutput? = nil, fast: Bool = false, chat: Bool = false,
    ) {
        self.agent = agent
        self.account = account
        self.model = model
        self.effort = effort
        self.context = context
        self.permissions = permissions
        self.output = output
        self.fast = fast
        self.chat = chat
    }
}

public enum AgentPermissions: String, CaseIterable, Decodable, Sendable {
    case ask, auto, unrestricted
}

public enum AgentOutput: String, CaseIterable, Decodable, Sendable {
    case quiet, standard, detailed
}

public enum AgentChoiceChange: Equatable, Sendable {
    case tab(String?)
    case pick(AgentPick)
    /// Every agent that has a chat opens in it, or in its terminal.
    case view(chat: Bool)

    public var json: JSONValue {
        switch self {
        case let .tab(agent):
            .object(["type": .string("tab"), "agent": agent.map(JSONValue.string) ?? .null])
        case let .pick(pick):
            .object([
                "type": .string("pick"), "agent": .string(pick.agent), "account": pick.account.map(JSONValue.string) ?? .null,
                "model": pick.model.map(JSONValue.string) ?? .null, "effort": pick.effort.map(JSONValue.string) ?? .null,
                "context": pick.context.map(JSONValue.string) ?? .null,
                "permissions": pick.permissions.map { .string($0.rawValue) } ?? .null,
                "output": pick.output.map { .string($0.rawValue) } ?? .null, "fast": .bool(pick.fast),
                "chat": .bool(pick.chat),
            ])
        case let .view(chat):
            .object(["type": .string("view"), "chat": .bool(chat)])
        }
    }
}
