import Foundation

public struct ChatQuestion: Decodable, Equatable, Sendable {
    public let question: String
    public let header: String
    public let options: [ChatOption]
    public let multiple: Bool
    public let optional: Bool

    private enum Key: String, CodingKey {
        case question, header, options, multiple, optional
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        question = try fields.decode(String.self, forKey: .question)
        header = try fields.decodeIfPresent(String.self, forKey: .header) ?? ""
        options = try fields.decode([ChatOption].self, forKey: .options)
        multiple = try fields.decodeIfPresent(Bool.self, forKey: .multiple) ?? false
        optional = try fields.decodeIfPresent(Bool.self, forKey: .optional) ?? false
    }
}

public struct ChatOption: Decodable, Equatable, Sendable {
    public let label: String
    public let description: String

    private enum Key: String, CodingKey {
        case label, description
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        label = try fields.decode(String.self, forKey: .label)
        description = try fields.decodeIfPresent(String.self, forKey: .description) ?? ""
    }
}

public struct ChatAsk: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let body: AskBody
}

public enum AskBody: Decodable, Equatable, Sendable {
    case terminal
    case permission(ChatTool, always: AskAlways?, helper: String)
    case question([ChatQuestion])
    case plan(String, choices: [PlanChoice])

    private enum Key: String, CodingKey {
        case kind, tool, always, helper, questions, text, choices
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "terminal": self = .terminal
        case "permission":
            self = try .permission(fields.decode(ChatTool.self, forKey: .tool), always: fields.decodeIfPresent(AskAlways.self, forKey: .always),
                                   helper: fields.decodeIfPresent(String.self, forKey: .helper) ?? "")
        case "question": self = try .question(fields.decode([ChatQuestion].self, forKey: .questions))
        case "plan": self = try .plan(fields.decode(String.self, forKey: .text),
                                      choices: fields.decode([PlanChoice].self, forKey: .choices))
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown question \(kind)")
        }
    }
}

public enum PlanChoice: String, Decodable, Sendable {
    case go
    case ask
    case edits
    case auto
    case alone
    case helpers
    case leave
}

public struct AskAlways: Decodable, Equatable, Sendable {
    public enum Target: Equatable, Sendable {
        case rule(String)
        case mode(ChatMode)
    }

    public let target: Target
    public let session: Bool

    private enum Key: String, CodingKey {
        case kind, text, mode, session
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        session = try fields.decode(Bool.self, forKey: .session)
        switch try fields.decode(String.self, forKey: .kind) {
        case "rule": target = try .rule(fields.decode(String.self, forKey: .text))
        case "mode": target = try .mode(fields.decode(ChatMode.self, forKey: .mode))
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown offer \(kind)")
        }
    }
}

public enum ChatMode: String, Decodable, Sendable {
    case ask
    case edits
    case plan
    case auto
    case rules
    case unrestricted
}

public enum ChatRequest: Equatable, Sendable {
    case handOff(terminal: String)
    case unqueue(String)
    case answer(ask: String, ChatAnswer)
    case stop
    case settings
    case set(key: String, value: String)

    func json(destination: String, revision: UInt64) -> JSONValue {
        switch self {
        case let .handOff(terminal):
            .object(["do": .string("handOff"), "destination": .string(destination), "terminal": .string(terminal)])
        case let .unqueue(id): .object(["do": .string("unqueue"), "id": .string(id)])
        case let .answer(ask, answer): .object(["do": .string("answer"), "ask": .string(ask), "answer": answer.json])
        case .stop: .object(["do": .string("stop"), "destination": .string(destination), "revision": .uint(revision)])
        case .settings: .object(["do": .string("settings"), "destination": .string(destination)])
        case let .set(key, value):
            .object(["do": .string("set"), "destination": .string(destination), "key": .string(key), "value": .string(value)])
        }
    }
}

public enum ChatAnswer: Equatable, Sendable {
    case allow
    case always
    case deny(String?)
    case answers([[String]])
    case plan(PlanChoice)

    var json: JSONValue {
        switch self {
        case .allow: .object(["kind": .string("allow")])
        case .always: .object(["kind": .string("always")])
        case let .deny(text?): .object(["kind": .string("deny"), "text": .string(text)])
        case .deny(nil): .object(["kind": .string("deny")])
        case let .answers(answers): .object(["kind": .string("answers"), "answers": .array(answers.map { .array($0.map(JSONValue.string)) })])
        case let .plan(choice): .object(["kind": .string("plan"), "choice": .string(choice.rawValue)])
        }
    }
}
