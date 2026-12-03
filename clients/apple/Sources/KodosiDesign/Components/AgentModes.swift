import Foundation
import KodosiBridge

public extension AgentPermissions {
    var label: String {
        switch self {
        case .ask: String(localized: "Ask", bundle: .module)
        case .auto: String(localized: "Auto", bundle: .module)
        case .unrestricted: String(localized: "Unrestricted", bundle: .module)
        }
    }

    var symbol: KodosiIcon {
        switch self {
        case .ask: .ask
        case .auto: .wand
        case .unrestricted: .unrestricted
        }
    }

    func detail(for kind: AgentKind) -> String {
        switch (self, kind) {
        case (.ask, _): String(localized: "Asks before it changes files or runs commands.", bundle: .module)
        case (.auto, .claude), (.auto, .codex), (.auto, .copilot):
            String(localized: "Goes ahead when it is safe and asks you otherwise. Uses extra tokens.", bundle: .module)
        case (.auto, .antigravity):
            String(localized: "Works on its own and asks before anything it cannot undo.", bundle: .module)
        case (.auto, _): String(localized: "Goes ahead on its own, except what you blocked.", bundle: .module)
        case (.unrestricted, _): String(localized: "Never asks, and runs every command as you.", bundle: .module)
        }
    }
}

public extension AgentOutput {
    var label: String {
        switch self {
        case .quiet: String(localized: "Quiet", bundle: .module)
        case .standard: String(localized: "Standard", bundle: .module)
        case .detailed: String(localized: "Detailed", bundle: .module)
        }
    }

    var detail: String {
        switch self {
        case .quiet: String(localized: "Shows less of its work.", bundle: .module)
        case .standard: String(localized: "Uses the agent's own setting.", bundle: .module)
        case .detailed: String(localized: "Shows every step in full.", bundle: .module)
        }
    }
}

public extension SessionFace {
    init(chat: Bool) {
        self = chat ? .chat : .terminal
    }

    var label: String {
        switch self {
        case .terminal: String(localized: "Terminal", bundle: .module)
        case .chat: String(localized: "Chat", bundle: .module)
        }
    }

    var symbol: KodosiIcon {
        switch self {
        case .terminal: .terminal
        case .chat: .chat
        }
    }

    /// What shows first of a session whose agent opens in this view.
    func opening(ownChat: Bool) -> String {
        switch (self, ownChat) {
        case (.terminal, true): String(localized: "Its own app runs in the terminal.", bundle: .module)
        case (.chat, true): String(localized: "Works in the chat, in a separate conversation.", bundle: .module)
        case (.terminal, false): String(localized: "You can switch to the chat at any time.", bundle: .module)
        case (.chat, false): String(localized: "You can switch to the terminal at any time.", bundle: .module)
        }
    }
}
