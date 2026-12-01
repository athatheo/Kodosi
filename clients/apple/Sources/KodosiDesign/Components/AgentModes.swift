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
            String(localized: "A safety check approves what is safe and asks you for the rest. The check uses tokens.", bundle: .module)
        case (.auto, .antigravity):
            String(localized: "Edits files and runs safe commands on its own, and asks before what it cannot undo.", bundle: .module)
        case (.auto, _): String(localized: "Accepts its own actions, except what you denied.", bundle: .module)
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

    var symbol: KodosiIcon {
        switch self {
        case .quiet: .filter
        case .standard: .lines
        case .detailed: .align
        }
    }

    var detail: String {
        switch self {
        case .quiet: String(localized: "Shows less of its work.", bundle: .module)
        case .standard: String(localized: "Shows its work as the agent is set up.", bundle: .module)
        case .detailed: String(localized: "Shows each step of its work in full.", bundle: .module)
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
        case .chat: .message
        }
    }

    /// What shows first of a session whose agent opens in this view. Antigravity CLI's chat is a
    /// conversation of its own, which its server runs in place of its terminal app.
    func opening(for kind: AgentKind) -> String {
        switch (self, kind) {
        case (.terminal, .antigravity): String(localized: "Its own app runs in the terminal.", bundle: .module)
        case (.chat, .antigravity): String(localized: "It works in the chat, in a conversation of its own.", bundle: .module)
        case (.terminal, _): String(localized: "Its own app shows first. You can switch to its chat at any time.", bundle: .module)
        case (.chat, _): String(localized: "Its chat shows first. Its own app keeps running in the terminal.", bundle: .module)
        }
    }
}
