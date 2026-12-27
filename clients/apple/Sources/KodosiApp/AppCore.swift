import Foundation
import KodosiBridge
import KodosiDesign
import Observation

/// What the Mac and the iPhone app both hold, and how both follow the runtime. Each app adds its own parts in a subclass.
@MainActor
@Observable
open class AppCore {
    public enum Phase: Equatable {
        case launching, ready, failed(String)
        /// A host of another version of Kodosi still runs on this Mac.
        case hostOutdated(RuntimeStartFailure)
    }

    public var phase = Phase.launching
    public private(set) var updateRequired = false
    public var updateNoticeDismissed = false
    public private(set) var accountKnown = false
    public private(set) var accountEpoch: UInt64 = 0
    public private(set) var notice: Notice?

    public let commands: CommandSink
    public let runtime: RuntimeHandle
    public let account: AccountStore
    public let power: PowerStore
    public let people: PeopleStore
    public let projects: ProjectStore
    public let sessions: SessionStore
    public let dosi: DosiStore
    public let approvals: SharingApprovals
    public let notes: MyNotes
    /// What the person wrote for a session that they have not started.
    let firstWords: UnsentWords
    @ObservationIgnored private var launchers: [String?: LauncherState] = [:]
    @ObservationIgnored private var network: NetworkWatch?
    @ObservationIgnored private var routeChanged = false
    @ObservationIgnored private var followers: [Follower] = []
    /// Counts the connections to the runtime. A new one knows nothing of the screen.
    private var connection = 0
    @ObservationIgnored private var connectedCanvas: String?

    public init(commands: CommandSink, runtime: RuntimeHandle, sessions: SessionStore, dosi: DosiStore, browser: String) {
        self.commands = commands
        self.runtime = runtime
        self.sessions = sessions
        self.dosi = dosi
        account = AccountStore(commands: commands, browser: browser)
        power = PowerStore(commands: commands)
        people = PeopleStore(commands: commands)
        projects = ProjectStore(commands: commands)
        approvals = SharingApprovals(commands: commands)
        notes = MyNotes(commands: commands)
        firstWords = UnsentWords(commands: commands)
        commands.onFailure = { [weak self] message in self?.show(message) }
    }

    /// What this app has on its screen now.
    open var screen: ScreenReport { ScreenReport() }

    /// Dosi's canvas on another computer, while this app shows it.
    open var viewedDosiCanvas: String? { nil }

    /// What the app does by itself when something that it reads becomes another one. Each app adds its own.
    open func followed() -> [Follower] {
        [
            telling { [weak self] in self?.screen } by: { [weak self] in self?.report($0) },
            telling { [weak self] in self?.viewedDosiCanvas } by: { [weak self] in self?.connect($0) },
        ]
    }

    private struct Told<Value: Equatable & Sendable>: Equatable, Sendable {
        let value: Value
        let connection: Int
        let epoch: UInt64
    }

    /// Follows a value for the runtime, which has to hear it again on each connection and for each account.
    public final func telling<Value: Equatable & Sendable>(
        _ value: @escaping @MainActor @Sendable () -> Value, by tell: @escaping @MainActor (Value) -> Void,
    ) -> Follower {
        Follower { [weak self] in
            self.flatMap { $0.accountKnown ? Told(value: value(), connection: $0.connection, epoch: $0.accountEpoch) : nil }
        } act: { told in
            if let told { tell(told.value) }
        }
    }

    /// From what is on the screen the runtime knows what the person sees.
    private func report(_ screen: ScreenReport?) {
        guard let screen, commands.transport != nil else { return }
        commands.perform("app.shows", [
            "sessionIds": .strings(screen.sessionIds), "dosi": .bool(screen.dosi), "projectId": screen.project.map(JSONValue.string),
            "watching": .bool(screen.watching), "onScreen": .bool(screen.onScreen),
        ])
    }

    /// The app is connected to a canvas of Dosi for as long as it shows it.
    private func connect(_ next: String?) {
        if let old = connectedCanvas, old != next { sessions.disconnect(old) }
        connectedCanvas = next
        guard let next else { return }
        Task { try? await sessions.open(next) }
    }

    /// The app waits for its owner, and shows nothing of a computer until then.
    open var locked: Bool { false }

    /// The runtime hears of a new network now, or at the next `reportNetwork`.
    open var followsNetwork: Bool { true }

    /// Tells the person what went wrong.
    public func show(_ problem: String) {
        notice = Notice(message: problem, done: false, epoch: accountKnown ? accountEpoch : nil)
    }

    /// Tells the person that something they asked for is done.
    public func confirm(_ message: String) {
        notice = Notice(message: message, done: true, epoch: accountKnown ? accountEpoch : nil)
    }

    public func dismiss(_ notice: Notice) {
        if self.notice == notice { self.notice = nil }
    }

    /// The person went on, so a problem that they were told of is past.
    public func dismissProblem() {
        if notice?.done == false { notice = nil }
    }

    open func accountChanged(from _: (userId: String?, epoch: UInt64)?, by _: RuntimeEvent) {}

    open func becameReady(_: RuntimeEvent) throws {}

    open func signInChanged(from _: AccountState) {}

    /// Why nobody is signed in any more shows on the page for the sign-in, else in a notice.
    open var showsSignIn: Bool { !account.isReady }

    open func start() {
        guard !runtime.active else { return }
        network = NetworkWatch { [weak self] in
            self?.routeChanged = true
            self?.reportNetwork()
        }
        followers = followed()
        runtime.start(commandSink: commands, receive: { [weak self] in try self?.receive($0) }) { [weak self] outcome in
            self?.finishStart(outcome)
        }
    }

    open func finishStart(_ outcome: RuntimeHandle.StartOutcome) {
        switch outcome {
        case .started: break
        case .incompatibleRuntime: failDamaged()
        case let .failed(failure): fail(failure)
        }
    }

    public func retry() {
        phase = .launching
        dismissProblem()
        shutdown { [weak self] in
            guard let self else { return }
            accountKnown = false
            accountEpoch = 0
            commands.setAccount(userId: nil, epoch: 0)
            start()
        }
    }

    public func fail(_ failure: RuntimeStartFailure?) {
        fail(failure?.message ?? String(localized: "Kodosi could not start."))
    }

    private func failDamaged() {
        fail(String(localized: "This copy of Kodosi is damaged. Install it again."))
    }

    private func fail(_ message: String) {
        if case .failed = phase { return }
        stop(in: .failed(message))
    }

    public func stop(in phase: Phase) {
        shutdown()
        self.phase = phase
    }

    /// What the person wrote last is kept once this is over.
    public func saveWriting() async {
        async let notes: Void = notes.save()
        async let documents: Void = documentPages.save()
        #if os(macOS)
            async let code: Void = CanvasCodePages.save()
            _ = await (notes, documents, code)
        #else
            _ = await (notes, documents)
        #endif
    }

    open func shutdown(completion: @escaping @MainActor () -> Void = {}) {
        followers = []
        network = nil
        resetStores(userId: nil)
        notes.release()
        SpeechAccount.shared.reset(commands)
        commands.endPending()
        commands.transport = nil
        commands.frames = nil
        runtime.stop(completion: completion)
    }

    public func reportNetwork() {
        guard routeChanged, phase == .ready, followsNetwork else { return }
        routeChanged = !CommandSink.didAcceptSynchronously(commands.send("app.network"))
    }

    open func resetStores(userId: String?) {
        launchers = launchers.filter { $0.key == nil }
        account.reset(userId: userId)
        power.forgetComputers()
        people.reset(userId: userId)
        projects.reset(userId: userId)
        approvals.reset()
        MessageReader.shared.stop()
        dosi.reset()
        sessions.reset()
        firstWords.forget()
        connectedCanvas = nil
    }

    private func acceptAccount(_ event: RuntimeEvent) -> Bool {
        if !accountKnown || event.accountEpoch > accountEpoch {
            guard ["account.state", "system.ready"].contains(event.type) else { return false }
            let before = accountKnown ? (account.userId, accountEpoch) : nil
            if let before, notice?.epoch == before.1 { notice = nil }
            if event.type == "system.ready" { account.forgetSignIn() }
            resetStores(userId: event.accountUserId)
            accountKnown = true
            accountEpoch = event.accountEpoch
            commands.setAccount(userId: event.accountUserId, epoch: event.accountEpoch)
            firstWords.open(.launcher)
            SpeechAccount.shared.reset(commands)
            accountChanged(from: before, by: event)
        }
        return event.accountEpoch == accountEpoch && event.accountUserId == account.userId
    }

    /// The programs of a computer, or of this one.
    public func launcher(for computer: String?) -> LauncherState {
        if let known = launchers[computer] {
            return known
        }
        let made = LauncherState(commands: commands, computer: computer)
        launchers[computer] = made
        return made
    }

    /// The person is back. Their computers look again at what is old, for what is on the screen.
    public func lookAgain() {
        launchers.values.forEach { $0.lookAgain() }
    }

    /// The programs of the session's computer, unless it is somebody else's.
    public func launcher(of session: RuntimeSession) -> LauncherState? {
        if session.kind == .local { return launcher(for: nil) }
        guard session.isOwner, let host = session.hostDeviceId else { return nil }
        return launcher(for: host)
    }

    /// What another computer is called where a session starts. It says when that computer is away.
    public func computerName(_ id: String) -> String {
        guard let device = account.devices.first(where: { $0.deviceId == id }) else { return String(localized: "Offline") }
        return power[id]?.canStart == true ? device.label : String(localized: "\(device.label) is offline")
    }

    /// The computer that the person chose last for a new session.
    public var lastComputer: String? {
        get { UserDefaults.standard.string(forKey: "session.lastComputer") }
        set { UserDefaults.standard.set(newValue, forKey: "session.lastComputer") }
    }

    /// Where a new session starts when the person does not choose. Nil while there is no computer to start it on.
    public var preferredPlace: NewSession.Place? {
        power[lastComputer]?.canStart == true ? NewSession.Place(lastComputer) : usualPlace
    }

    /// Fallback if no computer was selected or the selected computer is offline.
    open var usualPlace: NewSession.Place? { power.startable.first.map { .computer($0.deviceId) } }

    /// The folder on this computer that a new session starts in when the person does not choose one.
    open var localFolder: String? { nil }

    /// The start page also installs an agent.
    open var installsAgents: Bool { false }

    open func start(_ session: SessionStart) async throws -> String? {
        try await sessions.start(session)
    }

    /// What the person looks at while they write to Dosi.
    open var dosiContext: DosiContext { DosiContext() }

    /// The computer whose Dosi answers here. Nil on a computer, which has its own.
    open var dosiComputer: DosiComputer? { nil }

    /// A message for Dosi can go out now.
    open func reachesDosi(on _: DosiComputer?, withFiles _: Bool) -> Bool {
        dosi.status.takesMessages
    }

    private func receive(_ news: RuntimeNews) throws {
        switch news {
        case let .event(event): try receive(event)
        case let .frame(frame, pipe): sessions.links.receive(frame, of: pipe)
        }
    }

    public final func receive(_ event: RuntimeEvent) throws {
        if event.type.hasPrefix("notes.") {
            try notes.receive(event)
            return
        }
        guard acceptAccount(event) else { return }
        try dispatch(event)
    }

    open func dispatch(_ event: RuntimeEvent) throws {
        switch event.type.prefix(while: { $0 != "." }) {
        case "command": commands.receive(event)
        case "system": try receiveSystem(event)
        case "account": try receiveAccount(event)
        case "devices": try account.receiveDevices(event)
        case "connection": try account.receiveConnection(event)
        case "power": try power.receive(event)
        case "session" where event.type == "session.notice": event.string("message").map(show)
        case "sessions", "session", "pipe": try sessions.receive(event)
        case "friends": try people.receive(event)
        case "project", "projects": try projects.receive(event)
        case "dosi":
            try dosi.receive(event)
            if event.type == "dosi.canvases" {
                sessions.observe(dosiCanvases: dosi.canvases)
            }
        case "speech": try SpeechAccount.shared.receive(event)
        case "sharing": try approvals.receive(event)
        default: throw UntakenEvent()
        }
    }

    private func receiveSystem(_ event: RuntimeEvent) throws {
        if event.type == "system.updateRequired" {
            updateRequired = true
            return
        }
        guard event.type == "system.ready" else { throw UntakenEvent() }
        // The host can be another one now.
        SpeechAccount.shared.interruptStreams()
        sessions.links.renewAfterLoss()
        sessions.chats.reopenWatched()
        notes.renewAfterLoss()
        approvals.reset()
        phase = .ready
        connection += 1
        try becameReady(event)
        reportNetwork()
        lookAgain()
    }

    private func receiveAccount(_ event: RuntimeEvent) throws {
        let (before, heard) = (account.state, account.heard)
        try account.receiveAccount(event)
        let state = account.state
        signInChanged(from: before)
        guard heard, state.step != before.step, state.step == .signedOut, !showsSignIn else { return }
        if let problem = state.message { show(problem) }
    }
}

public extension AppCore {
    var canvas: CanvasStore {
        sessions.canvas
    }

    var chats: ChatStore {
        sessions.chats
    }

    var documentPages: CanvasDocumentPages {
        sessions.documentPages
    }

    var marksPages: CanvasMarksPages {
        sessions.marksPages
    }

    func personName(_ id: String) -> String {
        people.name(of: id, account: account, projects: projects) ?? String(localized: "Someone")
    }

    func viewers(of session: RuntimeSession) -> [AvatarStack.Person] {
        (session.connectedUsers ?? []).filter { $0 != account.userId }.map { AvatarStack.Person(id: $0, name: personName($0)) }
    }
}
