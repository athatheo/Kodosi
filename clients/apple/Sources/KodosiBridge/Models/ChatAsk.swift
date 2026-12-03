import Foundation

public struct ChatQuestion: Decodable, Equatable, Sendable {
    public let question: String
    public let header: String
    public let options: [ChatOption]
    public let multiple: Bool

    private enum Key: String, CodingKey {
        case question, header, options, multiple
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        question = try fields.decode(String.self, forKey: .question)
        header = try fields.decodeIfPresent(String.self, forKey: .header) ?? ""
        options = try fields.decode([ChatOption].self, forKey: .options)
        multiple = try fields.decodeIfPresent(Bool.self, forKey: .multiple) ?? false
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
    case permission(ChatTool, always: AskAlways?, helper: String)
    case question([ChatQuestion])
    case plan(String, choices: [PlanChoice])

    private enum Key: String, CodingKey {
        case kind, tool, always, helper, questions, text, choices
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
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

public enum AskAlways: Decodable, Equatable, Sendable {
    case rule(tool: String, text: String)
    case mode(ChatMode)
    case folder(String)

    private enum Key: String, CodingKey {
        case kind, tool, text, mode, name
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "rule": self = try .rule(tool: fields.decode(String.self, forKey: .tool), text: fields.decode(String.self, forKey: .text))
        case "mode": self = try .mode(fields.decode(ChatMode.self, forKey: .mode))
        case "folder": self = try .folder(fields.decode(String.self, forKey: .name))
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

    var json: JSONValue {
        switch self {
        case let .handOff(terminal): .object(["do": .string("handOff"), "terminal": .string(terminal)])
        case let .unqueue(id): .object(["do": .string("unqueue"), "id": .string(id)])
        case let .answer(ask, answer): .object(["do": .string("answer"), "ask": .string(ask), "answer": answer.json])
        case .stop: .object(["do": .string("stop")])
        case .settings: .object(["do": .string("settings")])
        case let .set(key, value): .object(["do": .string("set"), "key": .string(key), "value": .string(value)])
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
