import Foundation
import KodosiBridge
import Observation

/// The computer, folder, project, agent and first prompt for a new session. A late reply cannot
/// replace a newer draft.
@MainActor
@Observable
public final class NewSession: Identifiable {
    public enum Place: Hashable {
        case here
        case computer(String)

        public init(_ computer: String?) {
            self = computer.map(Place.computer) ?? .here
        }

        public var computer: String? {
            if case let .computer(id) = self { id } else { nil }
        }
    }

    private struct Draft: Equatable {
        /// Nil until the person chose a computer, or wrote something for the one that they saw.
        var place: Place?
        var folders: [Place: String] = [:]
        var command = ""
    }

    public struct ProjectPlace: Hashable {
        let place: Place
        let project: String
    }

    private var defaultFolder: (target: ProjectPlace, path: String?)?
    private var draft = Draft()
    private var launch: UUID?
    public private(set) var failure: String?
    /// The project that the session is for. It is chosen anew each time.
    public var project: String?
    /// The session opens as a chat, for something that only a chat takes.
    public let chatOnly: Bool
    @ObservationIgnored private unowned let app: AppCore

    public init(_ app: AppCore, computer: String? = nil, folder: String? = nil, project: String? = nil, chatOnly: Bool = false) {
        self.app = app
        self.chatOnly = chatOnly
        self.project = project
        if let computer {
            draft.place = .computer(computer)
            draft.folders[.computer(computer)] = folder
        }
    }

    public var place: Place? {
        draft.place ?? app.preferredPlace
    }

    /// False while the chosen computer is away. The draft waits for it.
    public var available: Bool {
        guard let place else { return false }
        return place == .here || app.power[place.computer]?.canStart == true
    }

    /// The programs of the chosen computer.
    public var launcher: LauncherState {
        app.launcher(for: place?.computer)
    }

    public var agent: AgentInfo? {
        guard let info = launcher.agent(launcher.choice.agent), info.installed || app.installsAgents, !chatOnly || info.chat else { return nil }
        return info
    }

    public var plan: LaunchPlan {
        LaunchPlan(launcher: launcher, agent: agent?.agent)
    }

    public var projectPlace: ProjectPlace? {
        guard available, let project, let place, chosenFolder == nil else { return nil }
        return ProjectPlace(place: place, project: project)
    }

    public var missingProjectFolder: Bool {
        guard let target = projectPlace else { return false }
        return defaultFolder?.target != target
    }

    public func loadProjectFolder() async {
        failure = nil
        guard let target = projectPlace else { return }
        do {
            let path = try await launcher.projectFolder(target.project)
            guard !Task.isCancelled, target == projectPlace else { return }
            defaultFolder = (target, path)
        } catch {
            guard !Task.isCancelled, target == projectPlace else { return }
            failure = error.localizedDescription
        }
    }

    public var folder: String? {
        guard let place else { return nil }
        if let chosenFolder { return chosenFolder }
        if let target = projectPlace {
            guard defaultFolder?.target == target else { return nil }
            if let path = defaultFolder?.path { return path }
        }
        return place == .here ? app.localFolder : launcher.places?.recent.first
    }

    public var chosenFolder: String? {
        place.flatMap { draft.folders[$0] }
    }

    public var prompt: String {
        get { app.firstWords.text }
        set {
            stay()
            app.firstWords.text = newValue
        }
    }

    public var command: String {
        get { draft.command }
        set {
            stay()
            draft.command = newValue
        }
    }

    public var starting: Bool {
        launch != nil
    }

    public var ready: Bool {
        guard !starting, available, project.map({ app.projects.project($0) != nil }) ?? true, !missingProjectFolder else { return false }
        return agent.map { !$0.installed || plan.start != nil } ?? !chatOnly
    }

    public func choose(_ place: Place, remember: Bool = true) {
        draft.place = place
        if remember { app.lastComputer = place.computer }
    }

    /// `launcher` is the computer that the folder is on.
    public func choose(folder: String?, on launcher: LauncherState) {
        guard launcher === self.launcher, let place else { return }
        stay()
        draft.folders[place] = folder
    }

    public func choose(_ change: AgentChoiceChange) {
        guard available else { return }
        stay()
        launcher.choose(change)
    }

    public func choose(_ change: (inout AgentPick) -> Void) {
        guard var pick = plan.pick else { return }
        change(&pick)
        choose(.pick(pick))
    }

    /// Keeps the computer that the person sees, whatever comes or goes.
    public func stay() {
        if draft.place == nil { draft.place = place }
    }

    /// Lets a computer go that is away and has nothing written for it.
    public func settle() {
        if !available, let place, prompt.isEmpty, draft.command.isEmpty, draft.folders[place] == nil { draft.place = nil }
    }

    /// The person left, with their words kept. A session that starts later shows in the list only.
    public func leave() {
        launch = nil
        failure = nil
        defaultFolder = nil
        project = nil
    }

    public func reset() {
        draft = Draft()
        leave()
    }

    /// Starts the session. The answer is nil when it did not start, or when the person did something else meanwhile.
    public func start() async -> String? {
        guard ready, let place else { return nil }
        let (launcher, agent, sent, first) = (launcher, agent, draft, prompt)
        let choice = launcher.choice
        let words = (agent == nil ? sent.command : first).trimmingCharacters(in: .whitespacesAndNewlines)
        let written = words.isEmpty || chatOnly ? nil : words
        var start = agent.flatMap { LaunchPlan(launcher: launcher, agent: $0.agent).start }
        if chatOnly { start?["chat"] = true }
        let attempt = UUID()
        launch = attempt
        failure = nil
        defer { if launch == attempt { launch = nil } }
        do {
            let started = try await app.start(SessionStart(
                directory: folder, computer: place.computer, projectId: project,
                command: agent == nil ? written : start == nil ? agent?.install : nil, agent: start, prompt: start == nil ? nil : written,
            ))
            let changed = draft != sent || prompt != first || launcher.choice != choice
            // An agent that is only being installed has not had the words, and a start that only opens a chat sent none.
            if start != nil, !chatOnly { app.firstWords.sent(first) }
            guard !changed else { return nil }
            if agent == nil { draft.command = "" }
            if start != nil || agent == nil, prompt.isEmpty, draft.command.isEmpty { draft = Draft() }
            guard launch == attempt else { return nil }
            project = nil
            return started
        } catch is CancellationError, RuntimeError.declined {
            return nil
        } catch {
            guard launch == attempt else { return nil }
            failure = error.localizedDescription
            return nil
        }
    }
}
