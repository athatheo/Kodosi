import AppKit
import Foundation

// Every view that reads the model reads what it inherits.
@_exported import KodosiApp
import KodosiBridge
import KodosiDesign
import KodosiLinks
import KodosiTerminal
import KodosiTerminalSessions
import Observation

/// The parts of the Mac app, and how they follow each other.
@Observable
final class AppDependencies: AppCore {
    let storageBootstrap: RuntimeStorageBootstrap
    let settings: DesktopSettings
    let look: AppLook
    let windows = AppWindows()
    let workbench: WorkbenchState
    let opener: SessionOpener
    let keys: HeldKeys
    let keyMonitor = KeyMonitor()
    let dosiDictation: ChatTalk
    let dosiTouches = DosiTouches()
    let listener: CallListener
    let updater: AppUpdater
    let sessionNotifications: SessionNotifications
    let presence: PresenceReporter

    var signInPresented = false
    var asked: Asked? {
        didSet { openAsked() }
    }

    /// The host runs in a terminal of the person, so it goes on without the app.
    var hostForeground = false
    /// How many running programs stop when the update restarts the host.
    var restartStops = 0
    @ObservationIgnored var earlierHost = EarlierHost()
    @ObservationIgnored var restoreAsked = false
    @ObservationIgnored var startsQuickTerminal = false
    /// What the person is about to start, on the start page and over the window.
    @ObservationIgnored private(set) lazy var newSession = NewSession(self)
    @ObservationIgnored private(set) lazy var dosiPlace = makeDosiPlace()

    init(defaults: UserDefaults, storageBootstrap: RuntimeStorageBootstrap,
         notificationDriver: any DesktopNotificationDriving = SystemNotificationDriver(),
         presenceSource: PresenceSource = .system,
         updateDriver: any AppUpdateDriver = NoopUpdateDriver(),
         dosiDictation: ChatTalk = ChatTalk())
    {
        sessionNotifications = SessionNotifications(driver: notificationDriver)
        self.storageBootstrap = storageBootstrap
        let settings = DesktopSettings(defaults: defaults)
        self.settings = settings
        look = AppLook(settings: settings, defaults: defaults)
        let commands = CommandSink()
        let runtime = RuntimeHandle()
        let sessions = SessionStore(
            commands: commands, runtime: runtime,
            style: { TerminalStyle(settings: settings.terminalSettings, look: $0) },
        )
        sessions.canvas.codeEnabled = settings.showsCode
        sessions.canvas.codeServers = settings.codeServers
        let dosi = DosiStore(commands: commands)
        let presence = PresenceReporter(source: presenceSource) { state in
            CommandSink.didAcceptSynchronously(commands.send("app.presence", ["state": .string(state.rawValue)]))
        }
        self.presence = presence
        workbench = WorkbenchState(defaults: defaults, sessions: sessions)
        keys = HeldKeys(sessions: sessions)
        opener = SessionOpener(workbench: workbench, sessions: sessions, keys: keys, commands: commands)
        self.dosiDictation = dosiDictation
        let listener = CallListener(commands: commands, folder: storageBootstrap.root.appending(path: "listen-models"), defaults: defaults)
        self.listener = listener
        updater = AppUpdater(driver: updateDriver) {
            presence.quietForRestart && !listener.busy && !listener.recordingOnHost && !dosi.status.worksHere
                && NSApp?.modalWindow == nil && NSApp?.windows.contains(where: { $0.attachedSheet != nil }) != true
        }
        super.init(commands: commands, runtime: runtime, sessions: sessions, dosi: dosi, browser: "system")
        connectParts()
    }

    private func connectParts() {
        sessions.changed = { [weak self] before in self?.groupUnreads(from: before) }
        sessions.settled = { [weak self] _ in self?.sessionsSettled() }
        stage.onPick = { [keys] in keys.hold(for: $0, $1) }
        workbench.restaged = { [opener, sessions] left in
            left.forEach(opener.release)
            sessions.live.reconcile(with: sessions.entries)
        }
        workbench.moved = { [weak self] in self?.dismissProblem() }
        projects.onDeparture = { [weak workbench] projects in
            if let selected = workbench?.selectedProjectId, projects.contains(selected) { workbench?.selectedProjectId = nil }
        }
        listener.started = { [weak self] target in
            guard let self else { return }
            if let target {
                if frontSessionId == target.sessionId { showCanvas(target.sessionId) }
            } else {
                workbench.showDosiCanvas(on: dosi.canvases.first { $0.kind == .local }?.hostDeviceId)
            }
        }
    }

    var stage: StageState { workbench.stage }

    func session(_ id: String) -> RuntimeSession? {
        sessions.session(id)
    }

    // MARK: What is on the screen

    var inFront: Bool { windows.inFront }

    override var screen: ScreenReport {
        let shown = windows.mainShown
        return ScreenReport(sessionIds: shownSessionIds, dosi: showsDosi, project: shown ? projects.reading : nil,
                            watching: inFront, onScreen: shown)
    }

    override var viewedDosiCanvas: String? {
        guard showsDosi, let shown = dosiCanvas, shown.kind == .remote, shown.canOpen else { return nil }
        return shown.id
    }

    override func followed() -> [Follower] {
        super.followed() + [
            telling { [weak self] in self?.look.terminals } by: { [commands] in
                commands.perform("app.look", ["look": $0.map { .string($0.rawValue) }])
            },
            Follower { [weak self] in self?.windows.active } act: { [weak self] active in
                self?.presence.update()
                if active == true { self?.lookAgain() }
            },
            Follower { [settings] in settings.showsCode } act: { [sessions] in sessions.showCode($0) },
            telling { [canvas] in canvas.codeEnabled } by: { [canvas] _ in canvas.tellCode() },
            Follower { [settings] in settings.codeServers } act: { [sessions] in sessions.canvas.codeServers = $0 },
            Follower { [weak self] in self?.frontCanvas } act: { [weak self] in self?.follow($0) },
            Follower { [weak self] in self?.dosiCanvasSight } act: { [weak self] in self?.follow(dosi: $0) },
        ]
    }

    // MARK: Start and end

    override func start() {
        guard !runtime.active else { return }
        keyMonitor.start { [weak self] in self?.takes($0) == true }
        super.start()
    }

    override func finishStart(_ outcome: RuntimeHandle.StartOutcome) {
        switch outcome {
        case .started:
            if !storageBootstrap.isIsolated {
                sessionNotifications.removeLeftovers()
            }
        case .incompatibleRuntime:
            super.finishStart(outcome)
        case let .failed(failure):
            resolveStartFailure(failure)
        }
    }

    override func shutdown(completion: @escaping @MainActor () -> Void = {}) {
        updater.quiet = false
        signInPresented = false
        sessionNotifications.follow([])
        presence.disconnected()
        restoreAsked = false
        super.shutdown(completion: completion)
    }

    // MARK: The account

    override func resetStores(userId: String?) {
        opener.reset()
        keys.typeAhead.drop()
        dosiDictation.end(keepingWords: false)
        listener.follow(nil)
        listener.drop()
        dosiTouches.reset()
        super.resetStores(userId: userId)
    }

    override func accountChanged(from _: (userId: String?, epoch: UInt64)?, by event: RuntimeEvent) {
        if event.type == "system.ready" {
            restoreAsked = false
        }
        sessionNotifications.follow([])
        workbench.switchAccount(account.userId)
        newSession.reset()
    }

    override func becameReady(_ event: RuntimeEvent) throws {
        let awaySeconds: UInt64 = try event.value("awaySeconds")
        updater.quiet = false
        hostForeground = event.string("host") == "foreground"
        presence.connected(awaySeconds: TimeInterval(awaySeconds))
    }

    override func signInChanged(from before: AccountState) {
        let state = account.state
        askRestore()
        if state.isUntrusted, before.isUnderWay, !before.isUntrusted { signInPresented = true }
        if signInPresented, state.page != before.page, let page = account.signInPage { ExternalOpen.open(page) }
        if state.deletion?.page != before.deletion?.page, let page = account.deletionPage { ExternalOpen.open(page) }
        if before.step == .browser, state.step == .finishing { windows.bringToFront() }
        if state.deviceId != nil {
            leaveWhatNeedsAccount()
            openAsked()
        }
    }

    override var showsSignIn: Bool { signInPresented }

    override func dispatch(_ event: RuntimeEvent) throws {
        guard try !receiveOwn(event) else { return }
        let conversation = dosi.snapshot?.conversation?.id
        try super.dispatch(event)
        try follow(event, conversation: conversation)
    }

    // MARK: New sessions

    override var usualPlace: NewSession.Place? { .here }

    override var localFolder: String? {
        selectedLocalDirectory ?? settings.lastWorkingDir ?? storageBootstrap.defaultWorkingDirectory?.path
    }

    override var installsAgents: Bool { true }

    override func start(_ session: SessionStart) async throws -> String? {
        var session = session
        if session.branch != nil {
            session.worktrees = settings.branchFolder
        }
        session.size = startSize(computer: session.computer, projectId: session.projectId)
        let id = try await super.start(session)
        if session.computer == nil {
            settings.lastWorkingDir = session.directory
        }
        return id
    }

    override var dosiContext: DosiContext {
        switch workbench.section {
        case .sessions:
            return DosiContext(terminal: stage.focused ?? stage.selected)
        case .projects:
            guard let project = workbench.selectedProjectId else { return DosiContext() }
            return DosiContext(terminal: workbench.workspace?.selectedTerminal, project: project)
        case .people, .settings:
            return DosiContext()
        }
    }
}
