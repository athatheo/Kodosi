import Foundation
import Observation
import os

/// The agents of one computer: which there are, how the next session starts, what they offer and used of their plans,
/// and their installs. That computer keeps all of it. The app says what its views show, and draws the last answer.
@MainActor
@Observable
public final class LauncherState {
    private let commands: CommandSink
    public let computer: String?
    /// Nil until the computer has said so.
    public private(set) var agents: [AgentInfo]?
    public private(set) var choice = AgentChoice()
    /// What Dosi uses on this computer, only while its settings are visible.
    public private(set) var dosi: AgentChoice?
    public private(set) var checkingUpdates = false
    /// The person's own shell finds the `kodosi` command there.
    public private(set) var findsKodosi = true
    public private(set) var places: FolderList?
    /// Why nothing shows yet.
    public private(set) var failure: String?
    /// The choices that are on their way. What the person chose stands until the computer has them all.
    private var choosing = 0
    @ObservationIgnored private var looks: [UUID: Look] = [:]
    @ObservationIgnored private var following: Task<Void, Never>?

    /// What a view shows beside which agents there are.
    private struct Look {
        var models: Set<String> = []
        /// The agents whose accounts show how much of their plan is used.
        var plans: Set<String> = []
        /// All plans, kept fresh while they show.
        var usage = false
        var updates = false
        var dosi = false
        /// The person asks for it now, so that the answer waits for it.
        var asked = false

        var json: JSONValue {
            [
                "models": .array(models.map(JSONValue.string)), "plans": .array(plans.map(JSONValue.string)), "usage": .bool(usage),
                "updates": .bool(updates), "dosi": .bool(dosi), "asked": .bool(asked),
            ]
        }
    }

    private struct Shown: Decodable {
        var revision: UInt64
        var agents: [AgentInfo]
        var choice: AgentChoice
        var dosi: AgentChoice?
        var checksUpdates: Bool
        var findsKodosi: Bool
    }

    public init(commands: CommandSink, computer: String? = nil) {
        self.commands = commands
        self.computer = computer
    }

    public var installed: [AgentInfo] {
        agents?.filter(\.installed) ?? []
    }

    public func agent(_ id: String?) -> AgentInfo? {
        agents?.first { $0.agent == id }
    }

    /// Keeps what a view shows up to date for as long as this runs.
    public func look(models: String? = nil, plan: String? = nil, usage: Bool = false, updates: Bool = false, dosi: Bool = false) async {
        let view = UUID()
        looks[view] = Look(models: Set([models].compactMap(\.self)), plans: Set([plan].compactMap(\.self)), usage: usage, updates: updates, dosi: dosi)
        lookAgain()
        await untilCancelled()
        looks[view] = nil
        let leftDosi = dosi && !looks.values.contains(where: \.dosi)
        if leftDosi { self.dosi = nil }
        if looks.isEmpty || leftDosi { lookAgain() }
    }

    /// Asks anew what the views show, so that the computer reads again what is old.
    public func lookAgain() {
        following?.cancel()
        following = looks.isEmpty ? nil : Task { await follow() }
    }

    /// The first answer comes at once, each later one with something new.
    private func follow() async {
        var seen: UInt64?
        while !Task.isCancelled {
            let wanted = looks.values.reduce(into: Look()) { wanted, look in
                wanted.models.formUnion(look.models)
                wanted.plans.formUnion(look.plans)
                wanted.usage = wanted.usage || look.usage
                wanted.updates = wanted.updates || look.updates
                wanted.dosi = wanted.dosi || look.dosi
            }
            do {
                seen = try await read(wanted, after: seen) ?? seen
            } catch {
                guard !Task.isCancelled else { return }
                seen = nil
                if agents == nil || wanted.dosi && dosi == nil { failure = error.localizedDescription }
                Logger.app.warning("Agents of a computer unknown: \(error.localizedDescription, privacy: .public)")
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    /// Answers which revision it was, or nil when there was nothing new.
    private func read(_ look: Look, after seen: UInt64? = nil) async throws -> UInt64? {
        let reply = try await commands.request("agents.read", fields(["look": look.json, "after": seen.map(JSONValue.uint)]))
        guard !Task.isCancelled, let shown = try reply.value("agents", as: Shown?.self) else { return nil }
        var agents = shown.agents
        // The models that no view shows now do not come along.
        for index in agents.indices where agents[index].models == nil {
            agents[index].models = agent(agents[index].agent)?.models
        }
        failure = nil
        if self.agents != agents { self.agents = agents }
        if choosing == 0, choice != shown.choice { choice = shown.choice }
        if look.dosi, dosi != shown.dosi { dosi = shown.dosi }
        if checkingUpdates != shown.checksUpdates { checkingUpdates = shown.checksUpdates }
        if findsKodosi != shown.findsKodosi { findsKodosi = shown.findsKodosi }
        return shown.revision
    }

    /// Asks an agent for its models that says them only on request, because it can open its own sign-in there.
    public func askModels(_ agent: String) async {
        guard let info = self.agent(agent), info.models == nil, !info.modelsPending else { return }
        _ = try? await read(Look(models: [agent], asked: true))
    }

    public func checkUpdates() {
        Task { _ = try? await read(Look(updates: true, asked: true)) }
    }

    /// Installs or updates an agent.
    public func setUp(_ agent: String, _ kind: AgentTask.Kind) {
        commands.attempt { [self] in _ = try await commands.request("agents.\(kind.rawValue)", fields(["agent": .string(agent)])) }
    }

    /// What the person chooses shows at once.
    public func choose(_ change: AgentChoiceChange) {
        choice.apply(change)
        choosing += 1
        Task {
            let reply = try? await commands.request("agents.choose", fields(["change": change.json]))
            choosing -= 1
            if choosing == 0, let settled = try? reply?.value("choice", as: AgentChoice.self) { choice = settled }
        }
    }

    /// Makes another account of an agent, which its next session uses.
    public func addAccount(_ agent: String, name: String) async throws {
        _ = try await commands.request("agents.addAccount", fields(["agent": .string(agent), "name": .string(name)]))
    }

    public func projectFolder(_ project: String) async throws -> String? {
        let reply = try await commands.request("folders.project", fields(["projectId": .string(project)]))
        return reply.string("path")
    }

    func setProjectFolder(_ project: String, path: String?) async throws {
        _ = try await commands.request("folders.project", fields([
            "projectId": .string(project), "path": path.map(JSONValue.string), "clear": .bool(path == nil),
        ]))
    }

    public func folders(at path: String? = nil) async throws -> FolderList {
        let reply = try await commands.request("folders.list", fields(["path": path.map(JSONValue.string)]))
        let list: FolderList = try reply.value("folders")
        if path == nil {
            places = list
        }
        return list
    }

    private func fields(_ fields: JSONValue) -> JSONValue {
        var fields = fields
        fields["computer"] = computer.map(JSONValue.string)
        return fields
    }
}
