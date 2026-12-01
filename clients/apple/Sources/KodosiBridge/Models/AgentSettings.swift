import Foundation

public struct AgentSettings: Decodable, Equatable, Sendable {
    public var model: String?
    public var effort: String?
    public var context: String?
    public var permissions: AgentPermissions?
    public var output: AgentOutput?
    public var fast: Bool?

    public init(model: String? = nil, effort: String? = nil, context: String? = nil, permissions: AgentPermissions? = nil, output: AgentOutput? = nil, fast: Bool? = nil) {
        self.model = model
        self.effort = effort
        self.context = context
        self.permissions = permissions
        self.output = output
        self.fast = fast
    }

    /// The settings once `pending`, the change that waits for the end of the agent's turn,
    /// applies. A new model starts with its own effort and context window.
    public func applying(_ pending: AgentSettings) -> AgentSettings {
        let sameModel = pending.model == nil
        return AgentSettings(
            model: pending.model ?? model,
            effort: pending.effort ?? (sameModel ? effort : nil),
            context: pending.context ?? (sameModel ? context : nil),
            permissions: pending.permissions ?? permissions,
            output: pending.output ?? output,
            fast: pending.fast ?? fast,
        )
    }

    public var json: JSONValue {
        var fields: [String: JSONValue] = [:]
        fields["model"] = model.map(JSONValue.string)
        fields["effort"] = effort.map(JSONValue.string)
        fields["context"] = context.map(JSONValue.string)
        fields["permissions"] = permissions.map { .string($0.rawValue) }
        fields["output"] = output.map { .string($0.rawValue) }
        fields["fast"] = fast.map(JSONValue.bool)
        return .object(fields)
    }
}

public struct AgentLive: Decodable, Equatable, Sendable {
    public let model: Bool
    public let effort: Bool
    public let context: Bool
    public let fast: Bool
    public let permissions: [AgentPermissions]
    /// Whether live changes to model, effort, or fast mode persist to future sessions.
    public let keeps: Bool
}
