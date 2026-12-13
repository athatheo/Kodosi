import Foundation
import Observation
import os

@MainActor
@Observable
public final class LauncherState {
    private let commands: CommandSink
    public let computer: String?
    public private(set) var catalog: AgentCatalog? {
        didSet {
            let before = oldValue?.usageSources ?? [:]
            let after = catalog?.usageSources ?? [:]
            guard before != after else { return }
            // An alias such as "default" can now point at another sign-in.
            usage = usage.filter { after[$0.key] != nil && after[$0.key] == before[$0.key] }
            usageRead = false
            readingUsage = false
            usageSourceID = after.isEmpty ? nil : UUID()
        }
    }

    public private(set) var choice = AgentChoice()
    public private(set) var models: [String: AgentModels] = [:]
    private var modelRequests: [String: Bool] = [:]
    public var loadingModels: [String: Bool].Keys {
        modelRequests.keys
    }

    public private(set) var places: FolderList?
    public private(set) var usage: [String: AccountUsage] = [:]
    public private(set) var usageRead = false
    public private(set) var usageSourceID: UUID?
    public private(set) var updates: [String: AgentUpdateInfo] = [:]
    public private(set) var updatesChecked = false
    public private(set) var checkingUpdates = false
    public private(set) var tasks: [String: AgentTask] = [:]
    public private(set) var failure: String?
    public private(set) var readingUsage = false
    private var refreshing = false
    private var refreshesAgain = false
    private var refreshedAt: ContinuousClock.Instant?
    private var checksUpdatesAgain = false
    private var checksUpdatesForce = false
    private var serverTasks: [String: AgentTask] = [:]
    private var localTaskErrors: [String: AgentTask] = [:]
    private var tasksRevision: UInt64?
    private var changes = 0

    private struct Chosen: Decodable {
        var choice: AgentChoice
    }

    private struct ModelList: Decodable {
        var models: [AgentModel]
        var efforts: [AgentOption]
        var choice: AgentChoice
        var listed: Bool
    }

    public init(commands: CommandSink, computer: String? = nil) {
        self.commands = commands
        self.computer = computer
    }

    public var installed: [AgentInfo] {
        catalog?.agents.filter(\.installed) ?? []
    }

    public var allAgents: [AgentInfo] {
        catalog?.agents ?? []
    }

    public var updatableAgents: [AgentInfo] {
        installed.filter { info in
            guard tasks[info.agent]?.status != .running else { return false }
            return updates[info.agent]?.updateAvailable == true && updates[info.agent]?.canUpdate == true
        }
    }

    public func updateInfo(for agent: String) -> AgentUpdateInfo? {
        updates[agent]
    }

    public func task(for agent: String) -> AgentTask? {
        tasks[agent]
    }

    public func agent(_ id: String?) -> AgentInfo? {
        catalog?.agents.first { $0.agent == id }
    }

    public func refresh(force: Bool = false) async {
        if refreshing {
            refreshesAgain = refreshesAgain || force
            return
        }
        guard force || refreshedAt.map({ $0.duration(to: .now) > .seconds(8) }) ?? true else { return }
        refreshing = true
        defer { refreshing = false }
        repeat {
            refreshesAgain = false
            failure = nil
            do {
                let asOf = changes
                let reply = try await commands.request("provider.agents", fields())
                let catalog: AgentCatalog = try reply.value("result")
                if catalog != self.catalog {
                    let installed = Set(catalog.agents.filter(\.installed).map(\.agent))
                    models = models.filter { installed.contains($0.key) }
                    self.catalog = catalog
                }
                try adopt(reply.value("result", as: Chosen.self).choice, asOf: asOf)
                refreshedAt = .now
            } catch {
                if error is CancellationError || (error as? RuntimeError) == .accountChanged {
                    continue
                }
                failure = error.localizedDescription
                Logger.app.warning("Agents of a computer unknown: \(error.localizedDescription, privacy: .public)")
            }
        } while refreshesAgain
    }

    public var usageAccounts: [(info: AgentInfo, account: AgentAccount)] {
        installed.filter(\.reportsUsage).flatMap { info in
            let shown = info.accounts.filter { $0.identity != nil || usage(of: info.agent, account: $0.name) != nil }
            return (shown.isEmpty ? Array(info.accounts.prefix(1)) : shown).map { (info, $0) }
        }
    }

    public func usage(of agent: String, account: String) -> AccountUsage? {
        usage[AccountUsage.key(agent, account)]
    }

    public var loadingUsage: Bool {
        readingUsage && !usageRead
    }

    public func refreshUsage() async {
        guard !readingUsage, let source = usageSourceID else { return }
        readingUsage = true
        defer { if source == usageSourceID { readingUsage = false } }
        do {
            let reply = try await commands.request("provider.usage", fields())
            guard source == usageSourceID else { return }
            let answer: AgentUsageReply = try reply.value("result")
            let read = Dictionary(answer.accounts.map { (AccountUsage.key($0.agent, $0.account), $0) }) { first, _ in first }
            if read != usage {
                usage = read
            }
            usageRead = true
        } catch {
            if !(error is CancellationError), (error as? RuntimeError) != .accountChanged {
                Logger.app.warning("Plan usage unknown: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    public func checkUpdates(force: Bool = false) async {
        if checkingUpdates {
            checksUpdatesAgain = true
            checksUpdatesForce = checksUpdatesForce || force
            return
        }
        checkingUpdates = true
        defer { checkingUpdates = false }
        var runForce = force
        repeat {
            checksUpdatesAgain = false
            checksUpdatesForce = false
            do {
                let reply = try await commands.request("provider.agentUpdates", fields(["force": .bool(runForce)]))
                let answer: AgentUpdatesReply = try reply.value("result")
                let mapped = Dictionary(answer.agents.map { ($0.agent, $0) }) { first, _ in first }
                if mapped != updates {
                    updates = mapped
                }
                updatesChecked = true
                if runForce {
                    await refresh(force: true)
                }
            } catch {
                if !Self.isBenignCancellation(error) {
                    Logger.app.warning("Agent updates unknown: \(error.localizedDescription, privacy: .public)")
                }
            }
            runForce = checksUpdatesForce
        } while checksUpdatesAgain && !Task.isCancelled
    }

    public func installAgent(_ agent: String) async {
        localTaskErrors.removeValue(forKey: agent)
        rebuildTasks()
        do {
            let reply = try await commands.request("provider.installAgent", fields(["agent": .string(agent)]))
            let answer: AgentTasksReply = try reply.value("result")
            if adoptTasks(answer) {
                await refresh(force: true)
                await checkUpdates(force: true)
            }
        } catch {
            if !Self.isBenignCancellation(error) {
                localTaskErrors[agent] = AgentTask(agent: agent, kind: .install, status: .failed, message: error.localizedDescription)
                rebuildTasks()
            }
        }
    }

    public func updateAgent(_ agent: String) async {
        localTaskErrors.removeValue(forKey: agent)
        rebuildTasks()
        do {
            let reply = try await commands.request("provider.updateAgent", fields(["agent": .string(agent)]))
            let answer: AgentTasksReply = try reply.value("result")
            if adoptTasks(answer) {
                await refresh(force: true)
                await checkUpdates(force: true)
            }
        } catch {
            if !Self.isBenignCancellation(error) {
                localTaskErrors[agent] = AgentTask(agent: agent, kind: .update, status: .failed, message: error.localizedDescription)
                rebuildTasks()
            }
        }
    }

    public func updateAllAgents() async {
        for info in updatableAgents {
            await updateAgent(info.agent)
        }
    }

    public func watchTasks() async {
        var first = true
        while !Task.isCancelled {
            do {
                var extra: [String: JSONValue] = [:]
                if !first, let rev = tasksRevision {
                    extra["after"] = .uint(rev)
                }
                first = false
                let reply = try await commands.request("provider.agentTasks", fields(extra))
                let answer: AgentTasksReply = try reply.value("result")
                let finished = adoptTasks(answer)
                if finished {
                    await refresh(force: true)
                    await checkUpdates(force: true)
                }
            } catch {
                if Self.isBenignCancellation(error) || Task.isCancelled {
                    return
                }
                Logger.app.warning("Agent tasks watch paused: \(error.localizedDescription, privacy: .public)")
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    @discardableResult
    private func adoptTasks(_ reply: AgentTasksReply) -> Bool {
        if let current = tasksRevision, reply.revision < current, !(reply.revision == 0 && reply.tasks.isEmpty) {
            return false
        }
        let previouslyRunning = Set(serverTasks.values.filter { $0.status == .running }.map(\.agent))
        let next = Dictionary(reply.tasks.map { ($0.agent, $0) }) { first, _ in first }
        let finished = previouslyRunning.contains { agent in
            next[agent]?.status == .done
        }
        tasksRevision = reply.revision
        if next != serverTasks {
            for agent in next.keys {
                if next[agent] != serverTasks[agent] {
                    localTaskErrors.removeValue(forKey: agent)
                }
            }
            serverTasks = next
            rebuildTasks()
        }
        return finished
    }

    private func rebuildTasks() {
        var merged = serverTasks
        for (agent, errorTask) in localTaskErrors where merged[agent]?.status != .running {
            merged[agent] = errorTask
        }
        if merged != tasks {
            tasks = merged
        }
    }

    public func loadModels(_ agent: String, ask: Bool = false) async {
        if ask, modelRequests[agent] == false {
            for await passive in Observations({ self.modelRequests[agent] == false }) {
                if !passive {
                    break
                }
            }
        }
        guard !Task.isCancelled, models[agent] == nil, modelRequests[agent] == nil, self.agent(agent)?.installed == true else { return }
        modelRequests[agent] = ask
        defer { modelRequests.removeValue(forKey: agent) }
        do {
            let asOf = changes
            let reply = try await commands.request("provider.agentModels", fields(["agent": .string(agent), "ask": .bool(ask)]))
            let list: ModelList = try reply.value("result")
            if list.listed {
                models[agent] = AgentModels(models: list.models, efforts: list.efforts)
            }
            adopt(list.choice, asOf: asOf)
        } catch {
            if !Self.isBenignCancellation(error) {
                Logger.app.warning("Models of \(agent, privacy: .public) unknown: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    public func choose(_ change: AgentChoiceChange) {
        changes += 1
        let asOf = changes
        choice.apply(change)
        Task {
            do {
                let reply = try await commands.request("provider.choose", fields(["change": change.json]))
                try adopt(reply.value("result"), asOf: asOf)
            } catch {
                if !Self.isBenignCancellation(error) {
                    Logger.app.warning("Launch choice not kept: \(error.localizedDescription, privacy: .public)")
                }
            }
        }
    }

    private static func isBenignCancellation(_ error: any Error) -> Bool {
        error is CancellationError || (error as? RuntimeError) == .accountChanged
    }

    public func answerView(chat: Bool, always: Bool, for plan: LaunchPlan) -> AgentStart? {
        if always {
            choose(.view(chat: chat))
        }
        var start = plan.start
        start?.chat = chat
        return start
    }

    public func addAccount(_ agent: String, name: String) async throws -> AgentAccount {
        let reply = try await commands.request("provider.addAccount", fields(["agent": .string(agent), "name": .string(name)]))
        let account: AgentAccount = try reply.value("result")
        if let index = catalog?.agents.firstIndex(where: { $0.agent == agent }) {
            catalog?.agents[index].accounts.append(account)
        }
        await refresh(force: true)
        return account
    }

    public func folders(at path: String? = nil) async throws -> FolderList {
        let reply = try await commands.request("folders.list", fields(path.map { ["path": .string($0)] } ?? [:]))
        let list: FolderList = try reply.value("folders")
        if path == nil {
            places = list
        }
        return list
    }

    private func fields(_ fields: [String: JSONValue] = [:]) -> [String: JSONValue] {
        var fields = fields
        if let computer {
            fields["computer"] = .string(computer)
        }
        return fields
    }

    private func adopt(_ choice: AgentChoice, asOf change: Int) {
        guard change == changes, choice != self.choice else { return }
        self.choice = choice
    }
}

private extension AgentCatalog {
    var usageSources: [String: AgentAccount] {
        var sources: [String: AgentAccount] = [:]
        for info in agents where info.installed && info.reportsUsage {
            for account in info.accounts {
                sources[AccountUsage.key(info.agent, account.name)] = account
            }
        }
        return sources
    }
}
