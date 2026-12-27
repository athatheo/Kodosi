import Foundation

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
    public var chat: Bool
    public var ownChat: Bool
    public var dosi: Bool
    /// Nil until it said so, and while no view asks.
    public var models: AgentModels?
    /// It is asked for its models now.
    public var modelsPending: Bool
    /// Its versions, once the computer compared them.
    public var update: AgentUpdate?
    /// An install or update that runs, or that failed.
    public var task: AgentTask?

    public var id: String {
        agent
    }

    /// It is installed or updated now.
    public var setsUp: Bool {
        task != nil && task?.failure == nil
    }

    public var takesUpdate: Bool {
        !setsUp && update?.updateAvailable == true && update?.canUpdate == true
    }

    /// The accounts with a plan to show, or the first one while nobody is signed in.
    public var plans: [AgentAccount] {
        guard installed, reportsUsage else { return [] }
        let shown = accounts.filter { $0.usage != nil || $0.usagePending }
        return shown.isEmpty && accounts.allSatisfy { $0.identity == nil } ? Array(accounts.prefix(1)) : shown
    }
}

public struct AgentAccount: Decodable, Equatable, Identifiable, Sendable {
    public var name: String
    /// Its name as a person reads it. The engine says it.
    public var title: String
    public var command: String
    public var identity: String?
    public var folder: String?
    public var usage: PlanUsage?
    /// Its plan was not read yet.
    public var usagePending: Bool

    public var id: String {
        name
    }

    public var signIn: String {
        folder ?? command
    }
}

public struct AgentModels: Decodable, Equatable, Sendable {
    public let models: [AgentModel]
    private let efforts: [AgentEffort]

    public func efforts(for model: String?) -> [AgentEffort] {
        models.first { $0.id == model }?.efforts ?? efforts
    }

    public func contexts(for model: String?) -> [ModelContext] {
        models.first { $0.id == model }?.contexts ?? []
    }
}

public struct AgentModel: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let label: String
    public let efforts: [AgentEffort]
    public let contexts: [ModelContext]
}

public struct ModelContext: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let label: String
    public let costsMore: Bool
}

public struct AgentEffort: Decodable, Equatable, Identifiable, Sendable {
    public let id: String

    public init(from decoder: any Decoder) throws {
        id = try decoder.singleValueContainer().decode(String.self)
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
        case "ultra": String(localized: "Ultra", bundle: .module)
        case "persistent": String(localized: "Persistent", bundle: .module)
        default: id.prefix(1).uppercased() + id.dropFirst()
        }
    }
}

public struct AgentUpdate: Decodable, Equatable, Sendable {
    public var installedVersion: String?
    public var latestVersion: String?
    public var updateAvailable: Bool
    public var canUpdate: Bool
}

/// An install or update of an agent. It runs as long as it has no failure.
public struct AgentTask: Decodable, Equatable, Sendable {
    public enum Kind: String, Decodable, Sendable {
        case install, update
    }

    public struct Failure: Decodable, Equatable, Sendable {
        public var message: String
        /// What the person can run in a session to see more.
        public var command: String?
    }

    public var kind: Kind
    public var failure: Failure?
}
