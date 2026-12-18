import Foundation

public enum ChatFrame: Decodable, Sendable {
    case snapshot(ChatSnapshot)
    case update(ChatUpdate)
    case answerRejected(String)

    private enum Key: String, CodingKey {
        case snapshot, update, answerRejected
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        if let snapshot = try fields.decodeIfPresent(ChatSnapshot.self, forKey: .snapshot) {
            self = .snapshot(snapshot)
        } else if let update = try fields.decodeIfPresent(ChatUpdate.self, forKey: .update) {
            self = .update(update)
        } else if let id = try fields.decodeIfPresent(String.self, forKey: .answerRejected) {
            self = .answerRejected(id)
        } else {
            throw DecodingError.dataCorrupted(DecodingError.Context(codingPath: decoder.codingPath, debugDescription: "Unknown chat frame"))
        }
    }
}

public struct ChatSnapshot: Decodable, Equatable, Sendable {
    public var destination: String
    public var revision: UInt64
    public var state: ChatState
    public var now: ChatNow?
    public var facts: ChatFacts
    public var items: [ChatItem]
    public var asks: [ChatAsk]
    public var queued: [ChatQueued]
    public var tasks: [ChatTask]
    public var helpers: [ChatHelper]
    public var commands: [ChatCommand]
    public var settings: [ChatSetting]
    public var peers: [ChatPeer]

    private enum Key: String, CodingKey {
        case destination, revision, state, now, facts, items, asks, queued, tasks, helpers, commands, settings, peers
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        destination = try fields.decode(String.self, forKey: .destination)
        revision = try fields.decode(UInt64.self, forKey: .revision)
        state = try fields.decode(ChatState.self, forKey: .state)
        now = try fields.decodeIfPresent(ChatNow.self, forKey: .now)
        facts = try fields.decode(ChatFacts.self, forKey: .facts)
        items = try fields.decode([ChatItem].self, forKey: .items)
        asks = try fields.decodeIfPresent([ChatAsk].self, forKey: .asks) ?? []
        queued = try fields.decodeIfPresent([ChatQueued].self, forKey: .queued) ?? []
        tasks = try fields.decodeIfPresent([ChatTask].self, forKey: .tasks) ?? []
        helpers = try fields.decodeIfPresent([ChatHelper].self, forKey: .helpers) ?? []
        commands = try fields.decodeIfPresent([ChatCommand].self, forKey: .commands) ?? []
        settings = try fields.decodeIfPresent([ChatSetting].self, forKey: .settings) ?? []
        peers = try fields.decodeIfPresent([ChatPeer].self, forKey: .peers) ?? []
    }
}

public struct ChatUpdate: Decodable, Equatable, Sendable {
    public let revision: UInt64
    public let changes: [ChatChange]
}

public struct ChatClip: Decodable, Equatable, Sendable {
    public let head: Int
    public let tail: Int
    public let separator: String
}

public enum ChatChange: Decodable, Equatable, Sendable {
    case insert(index: Int, items: [ChatItem])
    case item(ChatItem)
    case text(id: String, text: String)
    case toolText(id: String, text: String, clip: ChatClip?)
    case remove(id: String)
    case asks([ChatAsk])
    case queued([ChatQueued])
    case tasks([ChatTask])
    case helpers([ChatHelper])
    case commands([ChatCommand])
    case settings([ChatSetting])
    case peers([ChatPeer])
    case facts(ChatFacts)
    case state(ChatState, now: ChatNow?)
    case reset(destination: String)

    private enum Key: String, CodingKey {
        case change, destination, index, items, item, id, text, clip, asks, queued, tasks, helpers, commands, settings, peers, facts, state, now
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .change) {
        case "insert":
            self = try .insert(
                index: fields.decode(Int.self, forKey: .index),
                items: fields.decode([ChatItem].self, forKey: .items),
            )
        case "item": self = try .item(fields.decode(ChatItem.self, forKey: .item))
        case "text": self = try .text(id: fields.decode(String.self, forKey: .id), text: fields.decode(String.self, forKey: .text))
        case "toolText":
            self = try .toolText(
                id: fields.decode(String.self, forKey: .id),
                text: fields.decode(String.self, forKey: .text),
                clip: fields.decodeIfPresent(ChatClip.self, forKey: .clip),
            )
        case "remove": self = try .remove(id: fields.decode(String.self, forKey: .id))
        case "asks": self = try .asks(fields.decode([ChatAsk].self, forKey: .asks))
        case "queued": self = try .queued(fields.decode([ChatQueued].self, forKey: .queued))
        case "tasks": self = try .tasks(fields.decode([ChatTask].self, forKey: .tasks))
        case "helpers": self = try .helpers(fields.decode([ChatHelper].self, forKey: .helpers))
        case "commands": self = try .commands(fields.decode([ChatCommand].self, forKey: .commands))
        case "settings": self = try .settings(fields.decode([ChatSetting].self, forKey: .settings))
        case "peers": self = try .peers(fields.decode([ChatPeer].self, forKey: .peers))
        case "facts": self = try .facts(fields.decode(ChatFacts.self, forKey: .facts))
        case "state": self = try .state(fields.decode(ChatState.self, forKey: .state), now: fields.decodeIfPresent(ChatNow.self, forKey: .now))
        case "reset": self = try .reset(destination: fields.decode(String.self, forKey: .destination))
        case let change:
            throw DecodingError.dataCorruptedError(forKey: .change, in: fields, debugDescription: "Unknown chat change \(change)")
        }
    }
}

public struct ChatTask: Decodable, Equatable, Sendable {
    public let text: String
    public let state: TaskState
}

public enum TaskState: String, Decodable, Sendable {
    case pending, working, done
}

public enum ChatState: String, Decodable, Sendable {
    case away
    case idle
    case working
    case asking
}

public enum ChatNow: Decodable, Equatable, Sendable {
    case thinking
    case waiting
    case retrying
    case writing
    case tool(item: String)
    case compacting

    private enum Key: String, CodingKey {
        case kind, item
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "thinking": self = .thinking
        case "waiting": self = .waiting
        case "retrying": self = .retrying
        case "writing": self = .writing
        case "tool": self = try .tool(item: fields.decode(String.self, forKey: .item))
        case "compacting": self = .compacting
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown chat activity \(kind)")
        }
    }
}

public struct ChatItem: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let at: UInt64
    public var body: ChatBody
}

public enum ChatBody: Decodable, Equatable, Sendable {
    case person(ChatSaid, by: ChatPerson?)
    case text(String, live: Bool)
    case reasoning(String, live: Bool)
    case canvasFile(key: String, name: String)
    case sources([ChatSource])
    case tool(ChatTool)
    case pictures([ChatPicture], text: String)
    case turn(TurnEnd, ms: UInt64)
    case note(ChatNote)

    private enum Key: String, CodingKey {
        case kind, text, by, live, tool, pictures, end, ms, note, key, name, sources
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "person":
            self = try .person(ChatSaid(from: decoder), by: fields.decodeIfPresent(ChatPerson.self, forKey: .by))
        case "text": self = try .text(fields.decode(String.self, forKey: .text), live: fields.decodeIfPresent(Bool.self, forKey: .live) ?? false)
        case "reasoning": self = try .reasoning(fields.decode(String.self, forKey: .text), live: fields.decodeIfPresent(Bool.self, forKey: .live) ?? false)
        case "canvasFile": self = try .canvasFile(key: fields.decode(String.self, forKey: .key), name: fields.decode(String.self, forKey: .name))
        case "sources": self = try .sources(fields.decode([ChatSource].self, forKey: .sources))
        case "tool": self = try .tool(fields.decode(ChatTool.self, forKey: .tool))
        case "pictures":
            self = try .pictures(fields.decode([ChatPicture].self, forKey: .pictures), text: fields.decodeIfPresent(String.self, forKey: .text) ?? "")
        case "turn": self = try .turn(fields.decode(TurnEnd.self, forKey: .end), ms: fields.decodeIfPresent(UInt64.self, forKey: .ms) ?? 0)
        case "note": self = try .note(fields.decode(ChatNote.self, forKey: .note))
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown chat item \(kind)")
        }
    }
}

public enum TurnEnd: String, Decodable, Sendable {
    case done, stopped, failed, refused
}

public enum ChatNote: Decodable, Equatable, Sendable {
    case compacted
    case reverted
    case signedOut
    case recap(String)
    case failed(error: String, text: String)

    private enum Key: String, CodingKey {
        case kind, error, text
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "compacted": self = .compacted
        case "reverted": self = .reverted
        case "signedOut": self = .signedOut
        case "recap": self = try .recap(fields.decode(String.self, forKey: .text))
        case "failed":
            self = try .failed(error: fields.decode(String.self, forKey: .error), text: fields.decodeIfPresent(String.self, forKey: .text) ?? "")
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown chat note \(kind)")
        }
    }
}

public struct ChatTool: Decodable, Equatable, Sendable {
    public let name: String
    public let kind: ChatToolKind
    public let state: ChatToolState
    public let target: String
    public internal(set) var detail: ChatToolDetail?
    public let pictures: [ChatPicture]
    public let pictureTarget: String

    public var liveText: String? {
        guard state.isOpen else { return nil }
        switch detail {
        case let .command(_, output, _): return output
        case let .plan(text) where state != .asking: return text
        default: return nil
        }
    }

    private enum Key: String, CodingKey {
        case name, kind, state, target, detail, pictures, pictureTarget
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        name = try fields.decode(String.self, forKey: .name)
        kind = try fields.decode(ChatToolKind.self, forKey: .kind)
        state = try fields.decode(ChatToolState.self, forKey: .state)
        target = try fields.decodeIfPresent(String.self, forKey: .target) ?? ""
        detail = try fields.decodeIfPresent(ChatToolDetail.self, forKey: .detail)
        pictures = try fields.decodeIfPresent([ChatPicture].self, forKey: .pictures) ?? []
        pictureTarget = try fields.decodeIfPresent(String.self, forKey: .pictureTarget) ?? ""
    }
}

public enum ChatToolKind: String, Decodable, Sendable, CaseIterable {
    case command, read, edit, write, search, web
    case agent
    case skill, question, plan, other
}

public enum ChatToolState: String, Decodable, Sendable {
    case preparing
    case asking
    case running, done, failed, denied, stopped

    public var isOpen: Bool {
        self == .preparing || self == .asking || self == .running
    }
}

public struct ChatFileChange: Decodable, Equatable, Sendable {
    public let path: String
    public let added: Int
    public let removed: Int
    public let lines: [ChangeLine]
}

public enum ChatToolDetail: Decodable, Equatable, Sendable {
    case command(command: String, output: String, background: Bool)
    case change(path: String, added: Int, removed: Int, lines: [ChangeLine], files: [ChatFileChange] = [])
    case output(String)
    case mcp(ChatMCP)
    case question([ChatQuestion], answers: [String])
    case plan(String)
    case agent(name: String, steps: Int, doing: ChatStep?, said: String, children: [ChatChild])

    private enum Key: String, CodingKey {
        case kind, command, output, background, path, added, removed, lines, files, text, questions, answers, name, steps, doing, said, children
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        let text = { (key: Key) in try fields.decodeIfPresent(String.self, forKey: key) ?? "" }
        switch try fields.decode(String.self, forKey: .kind) {
        case "command":
            self = try .command(command: fields.decode(String.self, forKey: .command), output: text(.output),
                                background: fields.decodeIfPresent(Bool.self, forKey: .background) ?? false)
        case "change":
            self = try .change(path: fields.decode(String.self, forKey: .path), added: fields.decode(Int.self, forKey: .added),
                               removed: fields.decode(Int.self, forKey: .removed), lines: fields.decode([ChangeLine].self, forKey: .lines),
                               files: fields.decodeIfPresent([ChatFileChange].self, forKey: .files) ?? [])
        case "output": self = try .output(fields.decode(String.self, forKey: .text))
        case "mcp": self = try .mcp(ChatMCP(from: decoder))
        case "question":
            self = try .question(fields.decode([ChatQuestion].self, forKey: .questions),
                                 answers: fields.decodeIfPresent([String].self, forKey: .answers) ?? [])
        case "plan": self = try .plan(fields.decode(String.self, forKey: .text))
        case "agent":
            self = try .agent(name: text(.name), steps: fields.decodeIfPresent(Int.self, forKey: .steps) ?? 0,
                              doing: fields.decodeIfPresent(ChatStep.self, forKey: .doing), said: text(.said),
                              children: fields.decodeIfPresent([ChatChild].self, forKey: .children) ?? [])
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown tool detail \(kind)")
        }
    }
}

public struct ChatMCP: Decodable, Equatable, Sendable {
    public let server: String
    public let tool: String
    public let input: String
    public let output: String
    public let error: String
    public let ms: UInt64?
}

public struct ChatHelper: Identifiable, Decodable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let task: String
    public let steps: Int
    public let doing: ChatStep?
    public let said: String
}

public struct ChatChild: Identifiable, Decodable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let state: ChatToolState
    public let model: String
    public let text: String
}

public struct ChatSource: Decodable, Equatable, Sendable {
    public let label: String
    public let url: String
}

public struct ChatStep: Decodable, Equatable, Sendable {
    public let kind: ChatToolKind
    public let target: String

    private enum Key: String, CodingKey {
        case kind, target
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        kind = try fields.decode(ChatToolKind.self, forKey: .kind)
        target = try fields.decodeIfPresent(String.self, forKey: .target) ?? ""
    }
}

public struct ChangeLine: Decodable, Equatable, Sendable {
    public let sign: ChangeSign
    public let text: String
}

public enum ChangeSign: String, Decodable, Sendable {
    case same, added, removed
}

public struct ChatQueued: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let said: ChatSaid
    public let refused: String?
    public let terminal: Bool
    public let given: ChatGiven?
    public let starting: Bool
    public let by: ChatPerson?

    private enum Key: String, CodingKey {
        case id, refused, terminal, given, starting, by
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        id = try fields.decode(String.self, forKey: .id)
        said = try ChatSaid(from: decoder)
        refused = try fields.decodeIfPresent(String.self, forKey: .refused)
        terminal = try fields.decodeIfPresent(Bool.self, forKey: .terminal) ?? false
        given = try fields.decodeIfPresent(ChatGiven.self, forKey: .given)
        starting = try fields.decodeIfPresent(Bool.self, forKey: .starting) ?? false
        by = try fields.decodeIfPresent(ChatPerson.self, forKey: .by)
    }
}

public enum ChatGiven: String, Decodable, Sendable {
    case step
    case turn
}

public struct ChatCommand: Decodable, Equatable, Identifiable, Sendable {
    public let name: String
    public let description: String
    public let origin: String
    public let hint: String
    public let opens: ChatControl?
    public let terminal: Bool

    public var id: String {
        name
    }

    private enum Key: String, CodingKey {
        case name, description, opens, terminal, origin, hint
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        name = try fields.decode(String.self, forKey: .name)
        description = try fields.decodeIfPresent(String.self, forKey: .description) ?? ""
        origin = try fields.decodeIfPresent(String.self, forKey: .origin) ?? ""
        hint = try fields.decodeIfPresent(String.self, forKey: .hint) ?? ""
        opens = try fields.decodeIfPresent(ChatControl.self, forKey: .opens)
        terminal = try fields.decodeIfPresent(Bool.self, forKey: .terminal) ?? false
    }
}

public enum ChatControl: String, Decodable, Sendable {
    case model
    case usage
    case settings
}

public struct ChatSetting: Decodable, Equatable, Identifiable, Sendable {
    public let key: String
    public let label: String
    public let description: String
    public let kind: ChatSettingKind
    public internal(set) var value: String
    public let options: [String]
    public let locked: Bool
    public internal(set) var refusal: String?

    public var id: String {
        key
    }

    private enum Key: String, CodingKey {
        case key, label, description, kind, value, options, locked, refusal
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        key = try fields.decode(String.self, forKey: .key)
        label = try fields.decode(String.self, forKey: .label)
        description = try fields.decodeIfPresent(String.self, forKey: .description) ?? ""
        kind = try fields.decode(ChatSettingKind.self, forKey: .kind)
        value = try fields.decode(String.self, forKey: .value)
        options = try fields.decodeIfPresent([String].self, forKey: .options) ?? []
        locked = try fields.decodeIfPresent(Bool.self, forKey: .locked) ?? false
        refusal = try fields.decodeIfPresent(String.self, forKey: .refusal)
    }
}

public enum ChatSettingKind: String, Decodable, Sendable {
    case toggle, choice, text, number
}

public struct ChatPerson: Decodable, Equatable, Sendable {
    public let id: String
    public let name: String
}

public struct ChatFacts: Decodable, Equatable, Sendable {
    public var agent: String?
    public var model: String?
    public var folder: String?
    public var effort: String?
    public var mode: ChatMode?
    public var context: ChatContext?
    public var limits: [UsageLimit]
    public var cost: Double?
    public var credits: ChatCredits?
    public var background: Int

    private enum Key: String, CodingKey {
        case agent, model, folder, effort, mode, context, limits, cost, credits, background
    }

    public init() {
        limits = []
        background = 0
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        agent = try fields.decodeIfPresent(String.self, forKey: .agent)
        model = try fields.decodeIfPresent(String.self, forKey: .model)
        folder = try fields.decodeIfPresent(String.self, forKey: .folder)
        effort = try fields.decodeIfPresent(String.self, forKey: .effort)
        mode = try fields.decodeIfPresent(ChatMode.self, forKey: .mode)
        context = try fields.decodeIfPresent(ChatContext.self, forKey: .context)
        limits = try fields.decodeIfPresent([UsageLimit].self, forKey: .limits) ?? []
        cost = try fields.decodeIfPresent(Double.self, forKey: .cost)
        credits = try fields.decodeIfPresent(ChatCredits.self, forKey: .credits)
        background = try fields.decodeIfPresent(Int.self, forKey: .background) ?? 0
    }
}

public struct ChatContext: Decodable, Equatable, Sendable {
    public let tokens: UInt64
    public let window: UInt64
    public let used: Int
    public let level: UsageLevel
}

public struct ChatCredits: Decodable, Equatable, Sendable {
    public let used: Double
    public let limit: Double?
    public let share: Int?
    public let level: UsageLevel
}
