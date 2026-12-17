import Foundation
import KodosiBridge
import KodosiDesign
import Observation
import SwiftUI
import UIKit

@Observable
final class AppModel {
    enum Phase: Equatable {
        case launching
        case ready
        case failed(String)
    }

    private(set) var phase: Phase = .launching
    private(set) var updateRequired = false
    var updateNoticeDismissed = false
    let notices = NoticeCenter()
    let lock: AppLock
    let commands: CommandSink
    let account: AccountStore
    let power: PowerStore
    let sessions: SessionStore
    let projects: ProjectStore
    let people: PeopleStore
    let dosi: DosiStore
    let dosiTalk: DosiTalk
    let approvals: SharingApprovals
    let notes: MyNotes
    let push: PushNotifications
    let shareInbox: ShareInbox?
    var shareOwner: ShareInbox.Owner?
    var sendingShare: UUID?
    var requestedShare: UUID?
    var shareRoute: ShareRoute? {
        didSet { if shareRoute != nil { push.opened = nil } }
    }

    @ObservationIgnored var lastShareTargets: ShareTargets?
    var dosiDevice: String? {
        didSet {
            if dosiDevice != oldValue {
                syncShareTargets()
            }
        }
    }

    var openedInvite: String? {
        didSet { if openedInvite != nil { push.opened = nil } }
    }

    private(set) var talkWanted = false
    @ObservationIgnored private var talkWish: Task<Void, Never>?
    @ObservationIgnored private var openedJoin: String?

    @ObservationIgnored private let inbox: RuntimeEventInbox
    @ObservationIgnored private let runtime: RuntimeHandle
    @ObservationIgnored private var eventTask: Task<Void, Never>?
    @ObservationIgnored private var accountKnown = false
    @ObservationIgnored private(set) var accountEpoch: UInt64 = 0
    @ObservationIgnored private var launchers: [String: LauncherState] = [:]
    @ObservationIgnored private var projectScreens: [String: ProjectScreenState] = [:]
    private var scene = ScenePhase.active
    private let presence = ActivityReport("app.presence")
    private let lifecycle = ActivityReport("app.lifecycle")
    @ObservationIgnored private var backgroundTask = UIBackgroundTaskIdentifier.invalid
    @ObservationIgnored private var network: NetworkWatch?
    @ObservationIgnored private var routeChanged = false

    enum ShareRoute: Equatable {
        case dosi
        case session(String)
    }

    init(shareInbox: ShareInbox? = .shared, lock: AppLock = AppLock()) {
        self.shareInbox = shareInbox
        self.lock = lock
        let commands = CommandSink()
        let inbox = RuntimeEventInbox()
        self.commands = commands
        self.inbox = inbox
        let runtime = RuntimeHandle(inbox: inbox)
        self.runtime = runtime
        account = AccountStore(commands: commands, browser: "app")
        power = PowerStore(commands: commands)
        sessions = SessionStore(commands: commands, notices: notices, runtime: runtime)
        projects = ProjectStore(commands: commands)
        people = PeopleStore(commands: commands)
        dosi = DosiStore(commands: commands)
        dosiTalk = DosiTalk(commands: commands, runtime: runtime)
        approvals = SharingApprovals(commands: commands)
        notes = MyNotes(commands: commands)
        push = PushNotifications(commands: commands)
        commands.onFailure = { [notices] message in notices.show(message) }
        account.notify = { [notices] message in notices.show(message) }
        projects.notify = { [notices] message in notices.show(message) }
        approvals.notify = { [notices] message in notices.show(message) }
        projects.isFront = { [weak self] in self?.inFront == true }
        dosiTalk.notify = { [notices] message in notices.show(message) }
        dosiTalk.changed = { [weak self] in self?.reportLifecycle() }
        network = NetworkWatch { [weak self] in self?.networkChanged() }
    }

    func start() {
        guard eventTask == nil else { return }
        do {
            try RuntimeEnvironment.install()
        } catch {
            phase = .failed(error.localizedDescription)
            return
        }
        let inbox = inbox
        let runtime = runtime
        eventTask = Task(name: "Runtime events") { [weak self] in
            while !Task.isCancelled, !runtime.isRunning {
                try? await Task.sleep(for: .milliseconds(10))
            }
            var faults = RuntimeEventFaults()
            while !Task.isCancelled {
                guard let item = await inbox.nextItem() else { break }
                guard !Task.isCancelled, let self else { return }
                switch item {
                case let .event(event):
                    do {
                        try receive(event)
                    } catch {
                        faults.unreadable(event.type, error)
                    }
                case let .unreadable(error):
                    faults.unreadable(nil, error)
                case let .behind(drop):
                    RuntimeEventFaults.behind(drop)
                    catchUp()
                }
            }
        }
        runtime.start(commandSink: commands) { [weak self] outcome in
            self?.finishStart(outcome)
        }
    }

    func retry() {
        phase = .launching
        shutdown { [weak self] in
            guard let self else { return }
            inbox.reopen()
            accountKnown = false
            accountEpoch = 0
            commands.setAccount(userId: nil, epoch: 0)
            resetStores(userId: nil)
            start()
        }
    }

    var inFront: Bool {
        scene == .active && !lock.locked
    }

    func sceneChanged(to scenePhase: ScenePhase) {
        lock.sceneChanged(to: scenePhase)
        scene = scenePhase
        if scenePhase == .active {
            resolveShares()
        }
        if scenePhase == .background {
            sessions.stale()
            sessions.closeLeft()
        }
        reportPresence()
        reportLifecycle()
        projects.markShownRead()
        if scenePhase == .active, dosiTalk.phase == .off {
            DosiTalkPresence.end()
        }
        if scenePhase == .active {
            push.refresh()
        }
        guard scenePhase == .active, phase == .ready else { return }
        refresh()
    }

    private func reportPresence() {
        guard phase == .ready else { return }
        presence.report(scene == .background ? "away" : "kodosi", via: commands)
    }

    private func reportLifecycle() {
        guard phase == .ready else { return }
        guard scene == .background, dosiTalk.phase == .off else {
            endBackgroundTask()
            lifecycle.report("foreground", via: commands)
            if routeChanged { networkChanged() }
            return
        }
        lifecycle.report("background", via: commands, prepare: { [weak self] in
            guard let self else { return }
            if backgroundTask == .invalid {
                backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "Kodosi connections") { [weak self] in
                    self?.endBackgroundTask()
                }
            }
            await dosiTalk.finished()
        }, finished: { [weak self] in self?.endBackgroundTask() })
    }

    private func resetActivity() {
        presence.reset()
        lifecycle.reset()
        endBackgroundTask()
    }

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    private func networkChanged() {
        routeChanged = true
        guard phase == .ready, scene != .background || dosiTalk.phase != .off else { return }
        routeChanged = !CommandSink.didAcceptSynchronously(commands.send("app.network"))
    }

    func projectScreen(_ projectId: String) -> ProjectScreenState {
        if let screen = projectScreens[projectId] {
            return screen
        }
        let screen = ProjectScreenState()
        projectScreens[projectId] = screen
        return screen
    }

    func launcher(for computer: String) -> LauncherState {
        if let known = launchers[computer] {
            return known
        }
        let made = LauncherState(commands: commands, computer: computer)
        launchers[computer] = made
        return made
    }

    func refreshLaunchers() async {
        let launchers = account.computers.map { launcher(for: $0.deviceId) }
        await withDiscardingTaskGroup { group in
            for launcher in launchers {
                group.addTask { await launcher.refresh() }
            }
        }
    }

    func refresh() {
        sessions.list()
        guard account.userId != nil else { return }
        commands.perform("auth.refresh")
        commands.perform("friends.refresh")
        commands.perform("devices.refresh")
        commands.perform("project.list")
    }

    private func finishStart(_ outcome: RuntimeHandle.StartOutcome) {
        guard eventTask != nil else { return }
        switch outcome {
        case .started:
            break
        case .incompatibleRuntime:
            fail(String(localized: "This copy of Kodosi is damaged. Install it again."))
        case let .failed(failure):
            fail(failure?.message ?? String(localized: "Kodosi could not start."))
        }
    }

    private func catchUp() {
        commands.abandonPending()
        sessions.canvas.renewPipes()
        notes.renewAfterLoss()
        approvals.reset()
        commands.send("app.resync")
    }

    private func fail(_ message: String) {
        guard phase != .failed(message) else { return }
        shutdown()
        phase = .failed(message)
    }

    private func shutdown(completion: @escaping @MainActor () -> Void = {}) {
        endDosiTalk()
        MessageReader.shared.stop()
        SpeechAccount.shared.reset(commands)
        resetActivity()
        sessions.releaseAll()
        approvals.reset()
        notes.release()
        commands.cancelPending()
        commands.transport = nil
        inbox.close()
        runtime.stop(completion: completion)
        eventTask?.cancel()
        eventTask = nil
    }

    private func resetStores(userId: String?) {
        launchers.removeAll()
        projectScreens.removeAll()
        account.reset(userId: userId)
        sessions.reset(userId: userId)
        projects.reset(userId: userId)
        people.reset(userId: userId)
        dosi.reset()
        shareOwner = nil
        sendingShare = nil
        shareRoute = nil
        lastShareTargets = nil
        MessageReader.shared.stop()
        approvals.reset()
        dosiDevice = nil
    }

    private func acceptAccount(_ event: RuntimeEvent) -> Bool {
        let establishes = ["auth.ready", "auth.required", "system.ready"].contains(event.type)
        if !accountKnown || event.accountEpoch > accountEpoch {
            guard establishes else { return false }
            let before = accountKnown ? account.userId : nil
            if before != nil {
                endDosiTalk()
            }
            accountKnown = true
            accountEpoch = event.accountEpoch
            resetStores(userId: event.accountUserId)
            commands.setAccount(userId: event.accountUserId, epoch: event.accountEpoch)
            SpeechAccount.shared.reset(commands)
            if event.type != "system.ready" {
                resetActivity()
                reportPresence()
                reportLifecycle()
            }
            if let before, before != event.accountUserId {
                push.opened = nil
                push.forgetDelivered()
            }
        }
        return event.accountEpoch == accountEpoch && event.accountUserId == account.userId
    }

    func receive(_ event: RuntimeEvent) throws {
        if event.type.hasPrefix("notes.") {
            notes.receive(event)
            return
        }
        guard acceptAccount(event) else { return }
        let delivery = commands.receive(event)
        if event.type.hasSuffix(".error") {
            receiveError(event, delivery: delivery)
            return
        }
        try dispatch(event)
        joinOpened()
    }

    func open(join code: String) {
        push.opened = nil
        openedJoin = code
        joinOpened()
    }

    var talkGranted: Bool {
        talkWanted && inFront && dosiTalk.available && dosiTalkComputer != nil
    }

    func wantTalk() {
        push.opened = nil
        talkWish?.cancel()
        talkWanted = true
        talkWish = Task { [weak self] in
            try? await Task.sleep(for: .seconds(20))
            guard !Task.isCancelled else { return }
            self?.talkWanted = false
        }
    }

    func endDosiTalk() {
        cancelTalkWish()
        dosiTalk.end()
    }

    private func cancelTalkWish() {
        talkWish?.cancel()
        talkWish = nil
        talkWanted = false
    }

    func talkAsWanted() {
        guard talkGranted else { return }
        cancelTalkWish()
        talkWithDosi()
    }

    private func joinOpened() {
        guard let code = openedJoin else { return }
        if account.joinDevice(scanned: code) || account.stage == .signedIn {
            openedJoin = nil
        }
    }

    private func dispatch(_ event: RuntimeEvent) throws {
        switch event.type.prefix(while: { $0 != "." }) {
        case "system": try receiveSystem(event)
        case "auth": try receiveAuth(event)
        case "devices":
            try account.receiveDevices(event)
            if event.type == "devices.list" || event.type == "devices.hosts" {
                checkDosiTalkAccess()
                syncShareTargets()
                dispatchPendingShares()
            }
        case "connection" where event.type == "connection.state": try account.receiveConnection(event)
        case "power": try power.receive(event)
        case "sessions", "session", "term", "document": try receiveSessions(event)
        case "friends": try people.receive(event)
        case "project", "projects": try projects.receive(event)
        case "dosi":
            try dosi.receive(event)
            if event.type == "dosi.canvases" {
                sessions.observe(dosiCanvases: dosi.canvases)
            }
            if event.type == "dosi.snapshot" {
                if !dosiConnected {
                    dosiTalk.end()
                }
                syncShareTargets()
                dispatchPendingShares()
            }
        case "talk": try dosiTalk.receive(event)
        case "speech": SpeechAccount.shared.receive(event)
        case "sharing": try approvals.receive(event)
        default: break
        }
    }

    private func receiveSessions(_ event: RuntimeEvent) throws {
        try sessions.receive(event)
        if sessions.fresh, ["sessions.snapshot", "session.result"].contains(event.type) {
            push.settle(sessions.entries)
        }
        if event.type == "sessions.snapshot" {
            syncShareTargets()
            dispatchPendingShares()
        }
    }

    private func receiveSystem(_ event: RuntimeEvent) throws {
        if event.type == "system.updateRequired" {
            updateRequired = true
            return
        }
        guard event.type == "system.ready" else { return }
        SpeechAccount.shared.interruptStreams()
        let version: UInt32 = try event.value("protocolVersion")
        guard version == RuntimeHandle.expectedProtocolVersion else {
            fail(String(localized: "This copy of Kodosi is damaged. Install it again."))
            return
        }
        phase = .ready
        resetActivity()
        reportPresence()
        reportLifecycle()
        sessions.reportVisible()
        refresh()
    }

    private func receiveAuth(_ event: RuntimeEvent) throws {
        try account.receiveAuth(event)
        switch event.type {
        case "auth.ready":
            checkDosiTalkAccess()
            bindShares(to: account.isReady ? account.userId : nil)
            sessions.list()
            commands.perform("friends.refresh")
            commands.perform("devices.refresh")
            commands.perform("project.list")
        case "auth.required":
            push.opened = nil
            endDosiTalk()
            bindShares(to: nil)
            sessions.list()
        case "auth.restoring", "auth.finalizing":
            break
        default:
            break
        }
    }

    private func receiveError(_ event: RuntimeEvent, delivery: CommandSink.Delivery) {
        sessions.absorb(error: event)
        guard delivery == .app, !["provider.", "canvas.", "document.", "app."].contains(where: event.type.hasPrefix),
              event.string("operation") != "project.act" else { return }
        let message = event.string("message") ?? String(localized: "That did not work.")
        people.absorb(error: event)
        guard !account.absorb(error: event, message: message), !event.failedRefresh, !event.refused else { return }
        notices.show(message)
    }
}
