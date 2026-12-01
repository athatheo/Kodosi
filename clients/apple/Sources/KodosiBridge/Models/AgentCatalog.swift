import Foundation

public struct AgentCatalog: Decodable, Equatable, Sendable {
    public var agents: [AgentInfo]
    public var kodosi: String?
}

public struct AgentInfo: Decodable, Equatable, Identifiable, Sendable {
    public var agent: String
    public var program: String
    public var installed: Bool
    public var accounts: [AgentAccount]
    public var install: String
    public var addsAccounts: Bool
    public var reportsUsage: Bool
    public var permissions: [AgentPermissions]
    public var outputs: [AgentOutput]
    public var defaultPermissions: AgentPermissions
    public var defaultOutput: AgentOutput
    public var fast: Bool
    /// A session of the agent can open in its chat.
    public var chat: Bool
    /// The agent works in its chat in a conversation of its own, instead of its app in the terminal.
    public var ownChat: Bool
    /// Dosi can run on the agent.
    public var dosi: Bool

    public init(
        agent: String, program: String, installed: Bool, accounts: [AgentAccount], install: String, addsAccounts: Bool,
        reportsUsage: Bool, permissions: [AgentPermissions] = [.ask], outputs: [AgentOutput] = [],
        defaultPermissions: AgentPermissions = .ask, defaultOutput: AgentOutput = .standard, fast: Bool = false,
        chat: Bool = false, ownChat: Bool = false, dosi: Bool = false,
    ) {
        self.agent = agent
        self.program = program
        self.installed = installed
        self.accounts = accounts
        self.install = install
        self.addsAccounts = addsAccounts
        self.reportsUsage = reportsUsage
        self.permissions = permissions
        self.outputs = outputs
        self.defaultPermissions = defaultPermissions
        self.defaultOutput = defaultOutput
        self.fast = fast
        self.chat = chat
        self.ownChat = ownChat
        self.dosi = dosi
    }

    public var id: String {
        agent
    }
}

public struct AgentAccount: Decodable, Equatable, Identifiable, Sendable {
    public var name: String
    public var command: String
    public var identity: String?
    public var folder: String?

    public init(name: String, command: String, identity: String? = nil, folder: String? = nil) {
        self.name = name
        self.command = command
        self.identity = identity
        self.folder = folder
    }

    public var id: String {
        name
    }

    public var signIn: String {
        folder ?? command
    }

    public func title(program: String) -> String {
        guard name != program else { return String(localized: "Default", bundle: .module) }
        var base = Substring(name)
        if base.count > program.count + 1, base.hasPrefix(program), ["-", "_"].contains(base.dropFirst(program.count).first) {
            base = base.dropFirst(program.count + 1)
        }
        return base.prefix(1).uppercased() + base.dropFirst()
    }
}

public struct AgentModels: Decodable, Equatable, Sendable {
    public var models: [AgentModel]
    public var efforts: [AgentOption]

    public init(models: [AgentModel], efforts: [AgentOption]) {
        self.models = models
        self.efforts = efforts
    }

    /// The efforts that a listed model takes, none when it lists none, and every effort of the agent
    /// for a model that the catalog does not list or for the agent's own choice of model.
    public func efforts(for model: String?) -> [AgentOption] {
        guard let allowed = models.first(where: { $0.id == model })?.efforts else { return efforts }
        return efforts.filter { allowed.contains($0.id) }
    }

    public func contexts(for model: String?) -> [ModelContext] {
        models.first { $0.id == model }?.contexts ?? []
    }
}

public struct AgentModel: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    public var label: String
    public var efforts: [String]
    /// The context windows that the model can start with, when it has more than one.
    public var contexts: [ModelContext]

    public init(id: String, label: String, efforts: [String], contexts: [ModelContext] = []) {
        self.id = id
        self.label = label
        self.efforts = efforts
        self.contexts = contexts
    }
}

public struct ModelContext: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    /// The window's size in every language, such as 200K or 1M.
    public var label: String
    public var costsMore: Bool
}

public struct AgentOption: Decodable, Equatable, Identifiable, Sendable {
    public var id: String

    public init(id: String) {
        self.id = id
    }

    public var label: String {
        switch id {
        case "none": String(localized: "None", bundle: .module)
        case "minimal": String(localized: "Minimal", bundle: .module)
        case "low": String(localized: "Low", bundle: .module)
        case "medium": String(localized: "Medium", bundle: .module)
        case "high": String(localized: "High", bundle: .module)
        case "xhigh": String(localized: "Extra high", bundle: .module)
        case "max": String(localized: "Max", bundle: .module)
        default: id.prefix(1).uppercased() + id.dropFirst()
        }
    }
}

public struct AgentUsageReply: Decodable, Sendable {
    public var accounts: [AccountUsage]
}

public struct AccountUsage: Decodable, Equatable, Sendable {
    public var agent: String
    public var account: String
    public var limits: [UsageLimit]
    public var readAtMs: UInt64

    public func headline(for model: String?) -> UsageLimit? {
        UsageLimit.nearest(of: limits.filter { $0.model == nil || model == nil || $0.model == model })
    }

    public var stale: Bool {
        Date().timeIntervalSince1970 - Double(readAtMs) / 1000 > 60
    }

    public static func key(_ agent: String, _ account: String) -> String {
        "\(agent)/\(account)"
    }
}

public struct UsageLimit: Decodable, Equatable, Identifiable, Sendable {
    public var hours: Int?
    public var scope: String?
    public var model: String?
    public var used: Int
    public var level: UsageLevel
    public var resetsAtMs: UInt64?

    public var id: String {
        scope.map { "scope:\($0)" } ?? hours.map { "hours:\($0)" } ?? "month"
    }

    public var resetsAt: Date? {
        resetsAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
    }

    public var window: String {
        if let scope {
            return scope
        }
        switch hours {
        case nil: return String(localized: "month", bundle: .module)
        case 24: return String(localized: "day", bundle: .module)
        case 168: return String(localized: "week", bundle: .module)
        case let hours? where hours % 24 == 0: return String(localized: "\(hours / 24)d", bundle: .module)
        case let hours?: return String(localized: "\(hours)h", bundle: .module)
        }
    }

    public var spoken: String {
        let name = switch (scope, hours) {
        case (nil, nil): String(localized: "This month", bundle: .module)
        case (nil, 168): String(localized: "This week", bundle: .module)
        case let (nil, hours?) where hours > 24 && hours % 24 == 0: String(localized: "Last \(hours / 24) days", bundle: .module)
        case let (nil, hours?): String(localized: "Last \(hours) hours", bundle: .module)
        case let (scope?, nil): String(localized: "\(scope), this month", bundle: .module)
        case let (scope?, 168): String(localized: "\(scope), this week", bundle: .module)
        case let (scope?, hours?) where hours > 24 && hours % 24 == 0: String(localized: "\(scope), last \(hours / 24) days", bundle: .module)
        case let (scope?, hours?): String(localized: "\(scope), last \(hours) hours", bundle: .module)
        }
        return String(localized: "\(name): \(used)% used", bundle: .module)
    }

    public static func nearest(of limits: [Self]) -> Self? {
        limits.max { ($0.level, $0.used) < ($1.level, $1.used) }
    }
}

public enum UsageLevel: String, Decodable, Comparable, Sendable {
    case normal, near, reached

    private var rank: Int {
        switch self {
        case .normal: 0
        case .near: 1
        case .reached: 2
        }
    }

    public static func < (lhs: Self, rhs: Self) -> Bool {
        lhs.rank < rhs.rank
    }
}

public struct AgentStart: Equatable, Sendable {
    public var agent: String
    public var account: String?
    public var model: String?
    public var effort: String?
    public var context: String?
    public var permissions: AgentPermissions?
    public var output: AgentOutput?
    public var fast: Bool?
    /// This session opens in the agent's chat, whatever the agent's saved choice says.
    public var chat: Bool?

    public init(
        agent: String, account: String? = nil, model: String? = nil, effort: String? = nil, context: String? = nil,
        permissions: AgentPermissions? = nil, output: AgentOutput? = nil, fast: Bool? = nil, chat: Bool? = nil,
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

    public var json: JSONValue {
        var fields: [String: JSONValue] = ["agent": .string(agent)]
        fields["account"] = account.map(JSONValue.string)
        fields["model"] = model.map(JSONValue.string)
        fields["effort"] = effort.map(JSONValue.string)
        fields["context"] = context.map(JSONValue.string)
        fields["permissions"] = permissions.map { .string($0.rawValue) }
        fields["output"] = output.map { .string($0.rawValue) }
        fields["fast"] = fast.map(JSONValue.bool)
        fields["chat"] = chat.map(JSONValue.bool)
        return .object(fields)
    }
}

@MainActor
public struct LaunchPlan {
    public let info: AgentInfo?
    public let pick: AgentPick?
    public let models: AgentModels?
    private let usage: [String: AccountUsage]
    private let loadingUsage: Bool
    private let viewChosen: Bool

    public init(launcher: LauncherState, agent: String? = nil) {
        let agent = agent ?? launcher.choice.agent
        info = launcher.agent(agent)
        pick = agent.map(launcher.choice.pick)
        models = agent.flatMap { launcher.models[$0] }
        usage = launcher.usage
        loadingUsage = launcher.loadingUsage
        viewChosen = launcher.choice.viewChosen
    }

    public func usage(of account: AgentAccount?) -> UsageLimit? {
        guard let info, let account, account.identity != nil else { return nil }
        return usage[AccountUsage.key(info.agent, account.name)]?.headline(for: modelId)
    }

    public func loadsUsage(of account: AgentAccount?) -> Bool {
        guard loadingUsage, let info, info.reportsUsage, let account, account.identity != nil else { return false }
        return usage[AccountUsage.key(info.agent, account.name)] == nil
    }

    public var account: AgentAccount? {
        guard let info else { return nil }
        return info.accounts.first { $0.name == pick?.account } ?? info.accounts.first
    }

    public var modelId: String? {
        guard let saved = pick?.model else { return nil }
        guard let models else { return saved }
        return models.models.contains { $0.id == saved } ? saved : nil
    }

    public var model: AgentModel? {
        models?.models.first { $0.id == modelId }
    }

    public var efforts: [AgentOption] {
        models?.efforts(for: modelId) ?? []
    }

    public var effortId: String? {
        guard let saved = pick?.effort else { return nil }
        guard models != nil else { return saved }
        return efforts.contains { $0.id == saved } ? saved : nil
    }

    public var contexts: [ModelContext] {
        models?.contexts(for: modelId) ?? []
    }

    public var contextId: String? {
        guard let saved = pick?.context else { return nil }
        guard models != nil else { return saved }
        return contexts.contains { $0.id == saved } ? saved : nil
    }

    public var context: ModelContext? {
        contexts.first { $0.id == contextId }
    }

    public var listsModels: Bool {
        models == nil || !(models?.models.isEmpty ?? true)
    }

    public var permissions: AgentPermissions {
        guard let info else { return .ask }
        guard let saved = pick?.permissions, info.permissions.contains(saved) else { return info.defaultPermissions }
        return saved
    }

    public var output: AgentOutput {
        guard let info else { return .standard }
        guard let saved = pick?.output, info.outputs.contains(saved) else { return info.defaultOutput }
        return saved
    }

    /// The verbosities to choose from, none while the agent works in its own chat without its app.
    public var outputs: [AgentOutput] {
        guard let info, !(chat && info.ownChat) else { return [] }
        return info.outputs
    }

    public var fast: Bool {
        pick?.fast == true && info?.fast == true
    }

    public var chat: Bool {
        pick?.chat == true && info?.chat == true
    }

    /// A start asks first whether the agent opens in its terminal or its chat, as long as the
    /// person has not chosen that for every agent.
    public var asksView: Bool {
        info?.installed == true && info?.chat == true && !viewChosen
    }

    public var shown: AgentPick? {
        info.map {
            AgentPick(
                agent: $0.agent, account: account?.name, model: modelId, effort: effortId, context: contextId,
                permissions: permissions, output: output, fast: fast, chat: chat,
            )
        }
    }

    public var start: AgentStart? {
        guard let info, info.installed, let account else { return nil }
        return AgentStart(
            agent: info.agent, account: account.name, model: modelId ?? "", effort: effortId ?? "", context: contextId ?? "",
            permissions: permissions, output: info.outputs.isEmpty ? nil : output, fast: fast, chat: info.chat ? chat : nil,
        )
    }
}
