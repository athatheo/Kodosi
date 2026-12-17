import Foundation
import KodosiBridge
import Observation

struct NewSessionRequest: Identifiable {
    let id = UUID()
    var computer: String?
    var folder: String?
    var projectId: String?
    var chatOnly = false
}

@Observable
final class NewSession {
    static let lastComputerKey = "terminals.lastComputer"

    var computer: String?
    var prompt = ""
    let chatOnly: Bool
    var projectId: String?
    private(set) var folders: [String: String] = [:]
    private(set) var starting = false
    private(set) var failure: String?
    @ObservationIgnored private let defaults: UserDefaults

    init(request: NewSessionRequest, online: [String], defaults: UserDefaults = .standard) {
        projectId = request.projectId
        chatOnly = request.chatOnly
        self.defaults = defaults
        computer = request.computer
        chooseDefault(from: online)
        if let section = request.computer, let folder = request.folder {
            folders[section] = folder
        }
    }

    func chooseDefault(from online: [String]) {
        guard computer == nil else { return }
        let last = defaults.string(forKey: Self.lastComputerKey)
        computer = last.flatMap { online.contains($0) ? $0 : nil } ?? online.first
    }

    func agent(in launcher: LauncherState) -> AgentInfo? {
        launcher.choice.agent.flatMap { agent in launcher.installed.first { $0.agent == agent && (!chatOnly || $0.chat) } }
    }

    func folder(in launcher: LauncherState) -> String? {
        launcher.computer.flatMap { folders[$0] } ?? launcher.places?.recent.first
    }

    func choose(folder: String, in launcher: LauncherState) {
        guard let computer, computer == launcher.computer else { return }
        folders[computer] = folder
    }

    func ready(in launcher: LauncherState) -> Bool {
        guard let computer, computer == launcher.computer else { return false }
        return agent(in: launcher).map { LaunchPlan(launcher: launcher, agent: $0.agent).start != nil } ?? !chatOnly
    }

    func start(in launcher: LauncherState, on sessions: SessionStore) async -> String? {
        guard !starting, let computer = launcher.computer, ready(in: launcher) else { return nil }
        var agent = agent(in: launcher).flatMap { LaunchPlan(launcher: launcher, agent: $0.agent).start }
        if chatOnly { agent?.chat = true }
        let words = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        let request = SessionStart(
            directory: folder(in: launcher), computer: computer, projectId: projectId, agent: agent,
            prompt: chatOnly || agent == nil || words.isEmpty ? nil : words,
        )
        starting = true
        failure = nil
        defer { starting = false }
        do {
            let started = try await sessions.start(request)
            defaults.set(computer, forKey: Self.lastComputerKey)
            return started
        } catch is CancellationError, RuntimeError.refused {
            return nil
        } catch {
            failure = error.localizedDescription
            Task { await launcher.refresh(force: true) }
            return nil
        }
    }
}
