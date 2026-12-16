import CoreGraphics
import Foundation
import Observation

public extension RuntimeSession {
    var hasPrivateDesktop: Bool {
        isOwner && canControl && stalled != true && sharedWith.isEmpty && projectId == nil
    }

    var hasDesktopRun: Bool { hasPrivateDesktop && canvas?.desktopRevision != nil }
}

public struct DesktopState: Decodable, Equatable, Sendable {
    public enum Phase: String, Decodable, Sendable {
        case idle, starting, agent, pausing, human, live, paused, stopping
    }

    public enum Activity: String, Decodable, Sendable {
        case inspect, point, click, set, type, press, scroll, drag, wait
    }

    public struct Computer: Decodable, Equatable, Sendable {
        public let device: String
        public let name: String
    }

    package struct Control: Decodable, Equatable, Sendable {
        package enum Kind: String, Decodable, Sendable { case button, toggle, field, scroll }
        package let reference: String
        package let label: String
        package let kind: Kind

        var previous: JSONValue {
            .object(["reference": .string(reference), "label": .string(label), "kind": .string(kind.rawValue)])
        }
    }

    public struct Marker: Decodable, Equatable, Sendable {
        public let x: Double
        public let y: Double
        public let width: Double
        public let height: Double
        public let action: String
        public let step: Int
        public let note: String?
        public let verified: Bool

        public func frame(in size: CGSize) -> CGRect {
            CGRect(x: size.width * x / 10000, y: size.height * y / 10000,
                   width: size.width * width / 10000, height: size.height * height / 10000)
        }
    }

    public let phase: Phase
    public let run: String?
    public let revision: UInt64?
    public let generation: UInt64
    public let window: String?
    public let mine: Bool
    public let inputGeneration: UInt64?
    public let canResume: Bool
    public let watchable: Bool
    public let watching: [String]
    public let driver: String?
    public let computer: Computer?
    package let decisions: Bool?
    package let controls: [Control]?
    package let target: String?
    package let choice: String?
    public let activity: Activity?
    public let marker: Marker?
    public fileprivate(set) var localWindow: UInt32?
    public let result: String?
}

@MainActor
@Observable
public final class DesktopControl {
    private struct Answer: Decodable { let state: DesktopState }

    public let session: String
    public let incarnation: String
    private let local: Bool
    public let feed: ScreenFeed
    public private(set) var state: DesktopState?
    public var here: Bool { local && state?.computer == nil }
    public private(set) var watching = false
    public private(set) var changing = false
    public var usingMicrophone: Bool { takeover?.microphone == true }
    package private(set) var takeover: Takeover?
    package private(set) var decisions = false
    @ObservationIgnored private var checkingDecisions: Task<Bool?, Never>?
    public package(set) var failure: String?
    @ObservationIgnored private var refused = false
    private enum Launch { case front, existing }
    @ObservationIgnored private var launching: Launch?
    private static let launchFailure = String(localized: "Couldn’t start Takeover for this window.", bundle: .module)
    @ObservationIgnored private let commands: CommandSink
    private var available = false
    @ObservationIgnored private var provider: (String?, Int?, Bool?)
    @ObservationIgnored private var revision: UInt64?
    @ObservationIgnored private var reading = false
    @ObservationIgnored private var change = 0

    init(session: RuntimeSession, store: CanvasStore, commands: CommandSink) {
        self.session = session.id
        incarnation = session.incarnationId
        local = session.kind == .local
        self.commands = commands
        provider = (session.program, session.programAccount, session.programOutside)
        feed = ScreenFeed(store: store, session: session.id, window: true)
    }

    func observe(_ value: RuntimeSession) {
        guard value.hasPrivateDesktop, value.incarnationId == incarnation else { return retire() }
        available = true
        let next = (value.program, value.programAccount, value.programOutside)
        if provider != next {
            provider = next
            if takeover?.model == .copilot { stop() }
            clearDecisions()
        }
        let current = value.canvas?.desktopRevision
        guard current != revision else { return }
        revision = current
        guard current != nil else { return clear(keepingProvider: true) }
        if needsState { refresh() }
    }

    private func clear(keepingProvider: Bool = false) {
        revision = nil
        change += 1
        changing = false
        if !keepingProvider { clearDecisions() }
        endTakeover()
        if !refused || !keepingProvider { failure = nil }
        if keepingProvider, let launching {
            // The catalog can announce the end before the launch request returns.
            if launching == .front { failure = Self.launchFailure }
            else { commands.onFailure?(Self.launchFailure) }
        }
        launching = nil
        refused = false
        state = nil
        hide()
    }

    func retire() {
        guard available else { return }
        available = false
        clear()
    }

    private func ask(_ intent: [String: JSONValue]) async throws -> DesktopState {
        guard available else { throw CancellationError() }
        let account = commands.account
        let event = try await commands.request("canvas.request", [
            "sessionId": .string(session), "request": .object(["type": .string("desktop"), "intent": .object(intent)]),
        ])
        guard available, commands.account == account else { throw CancellationError() }
        var state = try event.value("answer", as: Answer.self).state
        if !local || state.computer != nil { state.localWindow = nil }
        return state
    }

    private func accept(_ next: DesktopState) {
        if let current = state?.revision, (next.revision ?? 0) < current, revision != nil { return }
        let changed = next.run != state?.run || next.computer?.device != state?.computer?.device
        if let takeover, !takeover.owns(next) || (!local || next.computer != nil) && !next.watchable { endTakeover() }
        if changed || !next.watchable || next.phase == .stopping { hide() }
        if next.result == "interrupted", next.revision != state?.revision { takeover?.touched() }
        if watching { feed.authorize(next.inputGeneration) }
        state = next
    }

    private var needsState: Bool { (revision ?? 0) > (state?.revision ?? 0) }

    private func refresh(retry: Bool = true) {
        guard available, !reading else { return }
        reading = true
        let wanted = revision
        let action = change
        let account = commands.account
        Task { [self] in
            defer {
                reading = false
                if commands.account == account, needsState {
                    if action != change || wanted != revision {
                        refresh()
                    } else if retry {
                        Task { [weak self] in
                            try? await Task.sleep(for: .seconds(1))
                            guard let self, commands.account == account, change == action, revision == wanted, needsState else { return }
                            refresh(retry: false)
                        }
                    }
                }
            }
            guard action == change else { return }
            do {
                let next = try await ask(["do": .string("state")])
                guard action == change, (next.revision ?? 0) >= (revision ?? 0) else { return }
                failure = nil
                accept(next)
            } catch {
                if action == change, wanted == revision {
                    if takeover != nil { stop() }
                    failure = error.localizedDescription
                }
            }
        }
    }

    public func watch() {
        guard available, !watching, !here, let state, state.watchable, state.run != nil, [.agent, .human, .live, .paused].contains(state.phase) else { return }
        feed.beginWindow()
        feed.authorize(state.inputGeneration)
        watching = true
    }

    public func hide() {
        guard watching else { return }
        if takeover != nil { return stop() }
        watching = false
        feed.endShare()
    }

    public func stop() {
        endTakeover()
        feed.authorize(nil)
        hide()
        if let run = state?.run {
            issue(["do": .string("stop"), "run": .string(run)])
        } else if let revision {
            Task {
                guard let run = try? await ask(["do": .string("state")]).run, revision == self.revision else { return }
                issue(["do": .string("stop"), "run": .string(run)])
            }
        }
    }

    #if os(macOS)
        public func endBeforeQuit() async {
            endTakeover()
            feed.authorize(nil)
            guard let run = state?.run else { return }
            let stopping = Task { _ = try? await ask(["do": .string("stop"), "run": .string(run)]) }
            let limit = Task {
                try? await Task.sleep(for: .seconds(2))
                stopping.cancel()
            }
            await stopping.value
            limit.cancel()
        }
    #endif

    public func resume() {
        guard !changing, let state, state.canResume, let run = state.run else { return }
        endTakeover()
        feed.authorize(nil)
        issue(["do": .string("resume"), "run": .string(run), "generation": .uint(state.generation)])
    }

    package func checkDecisions() async {
        guard available, takeover == nil else { return }
        let account = commands.account
        let check = checkingDecisions ?? Task<Bool?, Never> { [weak self] in
            guard let state = try? await self?.ask(["do": .string("liveReady")]) else { return nil }
            return state.decisions == true
        }
        checkingDecisions = check
        let capability = await check.value
        if checkingDecisions == check { checkingDecisions = nil }
        guard !check.isCancelled, available, commands.account == account else { return }
        decisions = capability == true
    }

    package var canStartTakeover: Bool {
        guard available, takeover == nil else { return false }
        guard let state, state.run != nil else { return local && revision == nil }
        return state.inputGeneration != nil && [.agent, .human, .paused].contains(state.phase)
            && (here || watching && feed.showing == .live)
    }

    package func startTakeover(_ model: Takeover.Model, front: (pid: UInt32, window: UInt32)? = nil) {
        guard canStartTakeover, !changing,
              model == .apple ? Takeover.appleAvailable : decisions else { return }
        let expected = state
        let intent: [String: JSONValue]
        if let expected, let run = expected.run {
            intent = ["do": .string("liveStart"), "run": .string(run), "generation": .uint(expected.generation)]
        } else if local, let front {
            intent = ["do": .string("liveWindow"), "pid": .uint(UInt64(front.pid)), "window": .uint(UInt64(front.window))]
        } else {
            failure = String(localized: "Bring an app window forward first.", bundle: .module)
            return
        }
        let account = commands.account
        let expectedProvider = provider
        feed.authorize(nil)
        issue(intent, launch: expected?.run == nil ? .front : .existing) { [weak self] granted in
            guard let self, available, commands.account == account else { return }
            guard let run = granted.run, granted.phase == .live, granted.mine else {
                let reason = switch granted.result {
                case "recording_required", "accessibility_required", "permission_required":
                    String(localized: "Allow Screen Recording and Accessibility for Kodosi in System Settings.", bundle: .module)
                case "target_gone": String(localized: "Bring an app window forward first.", bundle: .module)
                default: Self.launchFailure
                }
                if expected?.run != nil, granted.run == nil || granted.phase == .stopping {
                    commands.onFailure?(reason)
                } else {
                    refused = true
                    failure = reason
                }
                return
            }
            guard expected?.run == nil ? granted.localWindow == front?.window : expected?.run == run,
                  (expected?.generation ?? 0) &+ 1 == granted.generation,
                  expected?.computer?.device == granted.computer?.device, let state, state.run == run,
                  state.generation == granted.generation, state.phase == .live, state.mine else { return }
            if model == .copilot, !decisions || provider != expectedProvider { return stop() }
            guard here || watching else { return stop() }
            takeover = Takeover(control: self, model: model, run: run, generation: granted.generation,
                                device: granted.computer?.device, account: account)
        }
    }

    func canDirect(_ sender: Takeover) -> Bool {
        guard takeover === sender, available, commands.account == sender.account, let state, sender.owns(state) else { return false }
        return here || watching && feed.showing == .live
    }

    func liveRequest(_ sender: Takeover, _ action: String, fields: [String: JSONValue] = [:]) async throws -> DesktopState {
        try Task.checkCancellation()
        guard canDirect(sender), action == "liveRead" && fields.isEmpty || sender.quiet else { throw CancellationError() }
        var intent = fields
        intent["do"] = .string(action)
        intent["run"] = .string(sender.run)
        intent["generation"] = .uint(sender.generation)
        let next = try await ask(intent)
        try Task.checkCancellation()
        guard canDirect(sender) else { throw CancellationError() }
        guard sender.owns(next) else {
            endTakeover()
            refresh()
            throw CancellationError()
        }
        return next
    }

    func takeoverEnded(_ sender: Takeover) {
        guard takeover === sender else { return }
        guard commands.account == sender.account else { return endTakeover() }
        if state?.canResume == true { resume() } else { stop() }
    }

    private func endTakeover() {
        let prior = takeover
        takeover = nil
        prior?.end()
    }

    private func clearDecisions() {
        checkingDecisions?.cancel()
        checkingDecisions = nil
        decisions = false
    }

    private func issue(_ intent: [String: JSONValue], launch: Launch? = nil, after: (@MainActor (DesktopState) -> Void)? = nil) {
        change += 1
        let change = change
        let account = commands.account
        changing = true
        failure = nil
        refused = false
        launching = launch
        Task {
            defer {
                if change == self.change {
                    // A read started during the command may predate its result.
                    self.change += 1
                    changing = false
                    launching = nil
                    if commands.account == account, needsState { refresh() }
                }
            }
            do {
                guard change == self.change else { return }
                let next = try await ask(intent)
                guard change == self.change else { return }
                accept(next)
                after?(next)
            } catch {
                if change == self.change {
                    failure = error.localizedDescription
                }
            }
        }
    }
}
