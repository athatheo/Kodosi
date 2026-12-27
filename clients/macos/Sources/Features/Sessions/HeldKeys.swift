import AppKit
import KodosiApp
import KodosiBridge
import KodosiDesign
import KodosiTerminal
import KodosiTerminalSessions

/// A key that waits. A paste also knows which copy it is about.
struct HeldKey {
    let event: NSEvent
    var clipboard: Int?
}

/// What the person types from the moment they pick a session until a view of it has the keyboard, because the last one keeps it for
/// a moment. The same goes for a field that a shortcut opens.
final class HeldKeys {
    /// Stands for that field where the others have the ID of a session.
    private static let field = "field"
    let typeAhead = TypeAhead<HeldKey>()
    private let sessions: SessionStore
    /// What had the keyboard when the person picked the session that the keys wait for.
    private weak var before: NSResponder?
    private var fieldCame: NSKeyValueObservation?

    init(sessions: SessionStore) {
        self.sessions = sessions
    }

    func hold(for id: String, _ pick: StageState.Pick) {
        let ready = switch pick {
        case .tile: takesKeys(id)
        case .same: view(of: id) != nil
        case .moved: false
        }
        if !ready {
            before = AppWindow.main.window?.firstResponder
            typeAhead.hold(for: id)
        } else if typeAhead.session != id {
            typeAhead.drop()
        }
    }

    /// A shortcut opens a place with a field. A small field that has the keyboard keeps it until then: what is typed there runs nothing.
    func holdForField() {
        guard let window = AppWindow.main.window, (window.firstResponder as? NSText)?.isFieldEditor != true else { return }
        before = window.firstResponder
        typeAhead.hold(for: Self.field)
        fieldCame = window.observe(\.firstResponder) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.give(to: Self.field) }
        }
    }

    /// The terminal of this session takes no keys for a while. The person may type on there.
    func lose(at id: String) {
        if sessions.live[id]?.renderer.hasKeyboard == true { typeAhead.lose(for: id) }
    }

    /// True when the key waits for the session that the person picked.
    func takes(_ event: NSEvent, covered: Bool) -> Bool {
        guard let id = typeAhead.session else { return false }
        let pastes = event.charactersIgnoringModifiers?.lowercased() == "v"
            && event.modifierFlags.intersection([.command, .control, .option, .shift]) == .command
        // A field that took the keyboard since the pick, like the one for a name, keeps what is typed there.
        let elsewhere = event.window?.firstResponder is NSText && event.window?.firstResponder !== before && view(of: id) == nil
        guard AppWindow(event.window) == .main, !covered || id == Self.field, !elsewhere,
              pastes || !event.modifierFlags.contains(.command)
        else {
            typeAhead.interrupt()
            return false
        }
        let key = HeldKey(event: event, clipboard: pastes ? NSPasteboard.general.changeCount : nil)
        return typeAhead.takes(key, at: event.timestamp, endsLine: ["\r", "\u{3}", "\u{1b}"].contains(event.characters))
    }

    /// A view of this session says that it has the keyboard, or that it takes what a person types by now.
    func give(to id: String) {
        guard typeAhead.session == id else { return }
        // AppKit first finishes changing the first responder.
        DispatchQueue.main.async { [self] in
            guard let view = view(of: id) else { return }
            // Keep buffered keystrokes out of answers. Until chat connects, it cannot tell whether a question is open.
            let chat = sessions.session(id)?.showsChat == true ? sessions.chats.chat(id) : nil
            if let chat, !chat.canWrite { return }
            let takes = chat?.canWriteMessage ?? true
            for key in typeAhead.arrive(at: id, takes: takes) {
                guard self.view(of: id) === view else { return }
                guard let clipboard = key.clipboard else {
                    // SwiftUI hears an arrow or Escape in the window, not in the view.
                    view.window?.sendEvent(key.event)
                    continue
                }
                guard NSPasteboard.general.changeCount == clipboard, view.tryToPerform(#selector(NSText.paste(_:)), with: nil) else { return }
            }
        }
    }

    private func takesKeys(_ id: String) -> Bool {
        guard let session = sessions.session(id) else { return false }
        return session.showsChat ? sessions.chats.chat(id).canWrite : sessions.live[id]?.state == .rendered
    }

    /// The view that has the keyboard, if what a person types there goes to this session.
    private func view(of id: String) -> NSView? {
        guard let window = AppWindow.main.window, window.isKeyWindow,
              let view = window.firstResponder as? NSView, !view.isHiddenOrHasHiddenAncestor else { return nil }
        if id == Self.field { return view is NSText && view !== before ? view : nil }
        guard let session = sessions.session(id) else { return nil }
        let takes = if session.showsChat {
            (view as? ComposerTextView)?.types(in: sessions.chats.chat(id))
        } else {
            sessions.live[id]?.renderer.acceptsInput(from: view)
        }
        return takes == true ? view : nil
    }
}
