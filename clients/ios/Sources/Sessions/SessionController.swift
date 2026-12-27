import Foundation
import GameController
import KodosiBridge
import KodosiTerminal
import KodosiTerminalSessions
import Observation
import UIKit

/// One session on the screen of the phone: whether the person sees it, what lies over it, and where their keys go.
@Observable
final class SessionController {
    private(set) var sessionId: String
    let surfaceId = UUID()
    var keyboard = TerminalKeyboard(hardware: GCKeyboard.coalesced != nil)
    /// The search in the chat.
    var finding = false

    var prompt: SessionPrompt?
    var sharing = false
    var addingFile = false
    var canvasOpen = false

    private(set) var visible = false
    private(set) var active = false
    private(set) var opening = false
    private(set) var openFailure: String?
    private(set) var ending = false
    private(set) var sent = 0
    private(set) var presses = 0

    /// What a hardware keyboard types before the session can take it.
    let typeAhead = TypeAhead<HeldKey>()
    @ObservationIgnored let visits: SessionVisits
    @ObservationIgnored let store: SessionStore
    @ObservationIgnored let lock: AppLock
    @ObservationIgnored private let unsent: UnsentWords
    @ObservationIgnored private var openTask: Task<Void, Never>?
    @ObservationIgnored private var listed: RuntimeSession?
    /// The person came here or did something here, and the terminal does not know it yet.
    @ObservationIgnored private var acted = false
    /// The person wrote before the session said whether it has a chat. Until then it opens as a terminal.
    @ObservationIgnored private var wroteEarly = false

    init(sessionId: String, visits: SessionVisits, lock: AppLock) {
        self.sessionId = sessionId
        self.visits = visits
        store = visits.sessions
        self.lock = lock
        unsent = UnsentWords(commands: store.commands)
        opening = store.session(sessionId).map { $0.canOpen && !$0.isConnected } ?? false
    }

    var session: RuntimeSession? {
        store.session(sessionId)
    }

    var replacement: RuntimeSession? {
        guard !ending, let listed, let owner = listed.ownerUserId, let host = listed.hostDeviceId else { return nil }
        return store.entries.restart(of: listed.id, owner: owner, host: host)
    }

    /// What the person writes in the box under the terminal.
    var draft: String {
        get { unsent.text }
        set {
            guard newValue != draft else { return }
            unsent.text = newValue
            wroteEarly = session?.isConnected != true
        }
    }

    /// The terminal of the session, once the screen showed it.
    var live: LiveTerminal? {
        store.live[sessionId]
    }

    /// The terminal that the screen shows. It starts with the first look at it.
    var terminal: LiveTerminal? {
        guard visible, let session, session.isConnected, session.shownFace == .terminal else { return nil }
        return store.live.terminal(of: sessionId)
    }

    var watching: Bool {
        visible && active
    }

    var face: SessionFace {
        get { chatting ? .chat : .terminal }
        set { store.pick(newValue, of: sessionId) }
    }

    var chatting: Bool {
        session?.shownFace == .chat
    }

    /// The chat stays to read while the connection is away.
    var showsChat: Bool {
        guard chatting, let session else { return false }
        if session.isConnected { return true }
        return store.chats.chat(sessionId).loaded && !session.hostOffline && session.connectionState != .blocked
            && !session.unreachable && openFailure == nil
    }

    var covered: Bool {
        canvasOpen || sharing || prompt != nil
    }

    /// The chat or the terminal can take what the person types.
    var takesKeys: Bool {
        chatting ? store.chats.chat(sessionId).canWrite : canType
    }

    var rendered: Bool {
        session?.shownFace == .terminal && live?.state == .rendered
    }

    var allowsKeyboard: Bool {
        visible && rendered && session?.canControl == true && !lock.locked
    }

    var canType: Bool {
        active && allowsKeyboard
    }

    func appear(active: Bool) {
        guard !visible else { return }
        visible = true
        self.active = active
        acted = true
        visits.show(sessionId, on: surfaceId)
        refresh()
        open()
    }

    func disappear() {
        guard visible else { return }
        visible = false
        typeAhead.drop()
        // The page reads them again when it comes back, because another page of the session can have sent them.
        unsent.forget()
        leave()
        visits.leave(sessionId, from: surfaceId)
    }

    func setActive(_ active: Bool) {
        guard self.active != active else { return }
        self.active = active
        refresh()
        guard active, visible else { return }
        recover()
    }

    func refresh() {
        if let replacement {
            follow(replacement)
        } else if let session {
            listed = session
        }
        visits.watch(sessionId, watching, on: surfaceId)
        if visible { unsent.open(.terminal(session: sessionId)) }
        guard let terminal else { return letGo() }
        terminal.connection.allowInput(canType, by: surfaceId)
        guard canType else { return terminal.unfocus(by: surfaceId) }
        terminal.focus(by: surfaceId, returning: !acted)
        acted = false
    }

    func focusTerminal() {
        acted = true
        refresh()
    }

    func tapped() {
        guard canType else { return }
        focusTerminal()
    }

    func resizeHere() {
        live?.unfocus(by: surfaceId)
        focusTerminal()
        live?.takeSize()
    }

    func open() {
        guard openTask == nil, visible, let session, session.canOpen else { return }
        opening = true
        openFailure = nil
        openTask = Task { [weak self, store, sessionId] in
            do {
                try await store.open(sessionId)
                self?.finishOpen(sessionId, failure: nil)
            } catch is CancellationError {
                return
            } catch {
                self?.finishOpen(sessionId, failure: error.localizedDescription)
            }
        }
    }

    func retry() {
        store.live.restart(sessionId)
        refresh()
    }

    /// What of the draft goes into the terminal. A line break at its end would send it before the person does.
    private var message: String? {
        var text = draft
        while let last = text.unicodeScalars.last, CharacterSet.newlines.contains(last) {
            text.unicodeScalars.removeLast()
        }
        return text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : text
    }

    var canSend: Bool {
        canType && message != nil
    }

    func send() -> Bool {
        guard let message, canType, let renderer = terminal?.renderer, renderer.pasteText(message) else { return false }
        renderer.sendKeyPress(.keyboardReturnOrEnter)
        draft = ""
        sent += 1
        return true
    }

    func press(_ key: TerminalKey) {
        guard canType, let renderer = terminal?.renderer, renderer.sendKeyPress(key.usage, modifiers: key.modifiers) else { return }
        presses += 1
    }

    /// Send the buffered typing to the session. Keep it out of answers to questions.
    func takeHeldKeys() {
        let takes = session?.shownFace != .chat || store.chats.chat(sessionId).canWriteMessage
        type(typeAhead.arrive(at: sessionId, takes: takes))
        guard wroteEarly else { return }
        wroteEarly = false
        if chatting {
            store.chats.chat(sessionId).write(draft)
            draft = ""
        }
    }

    func type(_ keys: [HeldKey]) {
        guard let session, !keys.isEmpty else { return }
        if session.shownFace == .chat {
            let chat = store.chats.chat(sessionId)
            for key in keys where chat.canCompose {
                switch key {
                case let .text(text): chat.draft += text
                case .press(.keyboardDeleteOrBackspace, _): _ = chat.draft.popLast()
                // The composer opens the command's menu without sending the command to the agent.
                case .press(.keyboardReturnOrEnter, _): if chat.control(of: chat.draft) == nil { chat.submit() }
                case .press: break
                }
            }
        } else if canType, let renderer = terminal?.renderer {
            focusTerminal()
            for key in keys {
                switch key {
                case let .text(text): renderer.typeText(text)
                case let .press(usage, modifiers): renderer.sendKeyPress(usage, modifiers: modifiers)
                }
            }
        }
    }

    func openCanvas(at section: CanvasSection? = nil) {
        guard let session else { return }
        store.canvas.open(session, at: section)
        canvasOpen = true
    }

    func openCanvas(on shown: CanvasShown) {
        guard let session else { return }
        store.canvas.open(shown, in: session)
        canvasOpen = true
    }

    func showChanges() {
        guard let session else { return }
        openCanvas(at: .files)
        store.showChanges(session)
    }

    func dismissInputNote() {
        live?.inputError = nil
    }

    func interrupt() {
        guard let session else { return }
        store.interrupt(session)
    }

    func goOn() {
        guard let session else { return }
        store.continueTask(session)
    }

    func noteEnding() {
        ending = true
    }

    private func finishOpen(_ opened: String, failure: String?) {
        guard opened == sessionId else { return }
        openTask = nil
        opening = false
        openFailure = failure
    }

    private func follow(_ next: RuntimeSession) {
        leave()
        visits.forget(sessionId, from: surfaceId)
        typeAhead.follow(sessionId, to: next.id)
        sessionId = next.id
        prompt = nil
        if visible {
            visits.show(sessionId, on: surfaceId)
        }
        listed = next
        openFailure = nil
        open()
    }

    private func leave() {
        openTask?.cancel()
        openTask = nil
        opening = false
        letGo()
        visits.watch(sessionId, false, on: surfaceId)
    }

    private func letGo() {
        live?.unfocus(by: surfaceId)
        live?.connection.allowInput(false, by: surfaceId)
    }

    private func recover() {
        guard let session else { return }
        if !session.isConnected || openFailure != nil {
            open()
        }
        switch live?.state {
        case .failed, .closed:
            if session.isConnected, session.shownFace == .terminal {
                retry()
            }
        case .connecting, .rendered, nil:
            break
        }
    }
}
