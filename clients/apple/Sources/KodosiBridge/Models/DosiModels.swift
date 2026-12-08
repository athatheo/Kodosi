import Foundation

public struct DosiSnapshot: Decodable, Equatable, Sendable {
    public enum State: String, Decodable, Sendable {
        case idle, working, stopping, connecting, unavailable, off
    }

    public var state: State
    public var workingHere: Bool
    public var setup: AgentChoice
    public var agents: [DosiAgent]
    public var instructionsEdited: Bool
    public var userEdited: Bool
    public var folder: String
    public var shared: Bool
    public var remote: DosiRemote?
    public var conversation: DosiConversation?
    public var items: [DosiItem]
    public var earlier: Bool
    public var queued: [DosiQueued]
    public var asks: [DosiAsk]
    public var last: DosiComputer?
    public var memory: [DosiMemoryLine]
    public var listen: DosiListen?
}

/// A call that Dosi listens to on this computer. Its transcript grows in `file`.
public struct DosiListen: Decodable, Equatable, Sendable {
    public let call: String
    public let since: Int64
    public let source: String
    public let file: String
}

/// A word of a call, with its times in milliseconds from the start of the call.
public struct DosiHeardWord: Equatable, Sendable {
    public var text: String
    public var start: Int
    public var end: Int
    public var speaker: Int?

    public init(text: String, start: Int, end: Int, speaker: Int?) {
        self.text = text
        self.start = start
        self.end = end
        self.speaker = speaker
    }
}

public struct DosiMemoryLine: Decodable, Equatable, Sendable, Identifiable {
    public let id: String
    public let text: String
    public let limit: Bool
}

public struct DosiComputer: Decodable, Equatable, Hashable, Sendable, Identifiable {
    public let device: String
    public let name: String

    public init(device: String, name: String) {
        self.device = device
        self.name = name
    }

    public var id: String {
        device
    }
}

public struct DosiAsk: Decodable, Equatable, Sendable {
    public let item: String
    public let computer: DosiComputer
}

public struct DosiAgent: Decodable, Equatable, Sendable, Identifiable {
    public let agent: String
    public let installed: Bool

    public var id: String {
        agent
    }
}

public struct DosiRemote: Decodable, Equatable, Sendable {
    public let computer: String
}

public struct DosiConversation: Decodable, Equatable, Sendable {
    public let id: String
    public let startedAt: Int64

    public var started: Date {
        Date(timeIntervalSince1970: TimeInterval(startedAt) / 1000)
    }
}

public struct DosiQueued: Decodable, Equatable, Sendable, Identifiable {
    public let id: String
    public let text: String
    public let attachments: [ChatFile]?
}

public struct DosiItem: Decodable, Equatable, Sendable, Identifiable {
    public let id: String
    public let turn: String
    public let at: Int64
    public let body: DosiBody
    public let computer: String?

    public var date: Date {
        Date(timeIntervalSince1970: TimeInterval(at) / 1000)
    }
}

public enum DosiBody: Decodable, Equatable, Sendable {
    case person(String, attachments: [ChatFile])
    case text(String, live: Bool)
    case reasoning(String, live: Bool, seconds: Int?)
    case tool(DosiTool)
    case question(DosiQuestion)
    case notice(DosiNotice)

    private enum Key: String, CodingKey {
        case kind, text, attachments, live, seconds
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "person":
            self = try .person(fields.decode(String.self, forKey: .text), attachments: fields.decodeIfPresent([ChatFile].self, forKey: .attachments) ?? [])
        case "text": self = try .text(fields.decode(String.self, forKey: .text), live: fields.decode(Bool.self, forKey: .live))
        case "reasoning":
            self = try .reasoning(fields.decode(String.self, forKey: .text), live: fields.decode(Bool.self, forKey: .live),
                                  seconds: fields.decodeIfPresent(Int.self, forKey: .seconds))
        case "tool": self = try .tool(DosiTool(from: decoder))
        case "question": self = try .question(DosiQuestion(from: decoder))
        case "notice": self = try .notice(DosiNotice(from: decoder))
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown Dosi item \(kind)")
        }
    }

    public var live: Bool {
        switch self {
        case let .text(_, live), let .reasoning(_, live, _): live
        case let .tool(tool): tool.status == .running
        default: false
        }
    }
}

public struct DosiTool: Decodable, Equatable, Sendable {
    public enum Action: String, Decodable, Sendable, CaseIterable {
        case look, read, type, press, start, interrupt, close, show, wait, post, run, write, edit, search, fetch, plan, delegate, remember,
             forget, other
    }

    public enum Status: String, Decodable, Sendable {
        case running, done, failed
    }

    public let action: Action
    public let target: DosiTarget?
    public let text: String?
    public let status: Status
    public let output: String?
}

public struct DosiTarget: Decodable, Equatable, Hashable, Sendable {
    public enum Kind: String, Decodable, Sendable {
        case terminal, terminals, project, projects, agent, file, url, query, command, tool
    }

    public let kind: Kind
    public let value: String
}

public struct DosiQuestion: Decodable, Equatable, Sendable {
    public let question: String
    public let options: [String]
    public let multiple: Bool
    public let terminal: String?
    public let answer: [String]?

    public var open: Bool {
        answer == nil
    }
}

public struct DosiNotice: Decodable, Equatable, Sendable {
    public enum Tone: String, Decodable, Sendable {
        case stopped, failed, signIn, fresh
    }

    public let tone: Tone
    public let text: String?
}

public struct DosiInstructions: Decodable, Equatable, Sendable {
    public let text: String
    public let edited: Bool
}

public struct DosiPage: Decodable, Sendable {
    public let items: [DosiItem]
    public let earlier: Bool
}

public struct DosiContext: Equatable, Sendable {
    public var terminal: String?
    public var project: String?

    public init(terminal: String? = nil, project: String? = nil) {
        self.terminal = terminal
        self.project = project
    }

    var json: JSONValue? {
        guard terminal != nil || project != nil else { return nil }
        let value: (String?) -> JSONValue = { $0.map(JSONValue.string) ?? .null }
        return .object(["terminal": value(terminal), "project": value(project)])
    }
}
