import Foundation

nonisolated struct TerminalAlert: Equatable {
    let terminal: String
    let agent: String?
    let state: String
    let kind: String?

    init?(_ userInfo: [AnyHashable: Any]) {
        guard let fields = userInfo["kodosi"] as? [String: Any], let terminal = fields["terminal"] as? String,
              let state = fields["state"] as? String
        else { return nil }
        self.terminal = terminal
        agent = fields["agent"] as? String
        self.state = state
        kind = fields["kind"] as? String
    }

    private var agentName: String? {
        switch agent {
        case "claude": "Claude Code"
        case "codex": "Codex"
        case "copilot": "Copilot CLI"
        case "cursor": "Cursor"
        case "opencode": "OpenCode"
        case "antigravity": "Antigravity CLI"
        default: nil
        }
    }

    func body(in bundle: Bundle) -> String {
        guard let name = agentName else {
            return switch (state, kind) {
            case ("blocked", "permission"): String(localized: "An agent asks for permission", bundle: bundle)
            case ("blocked", "question"): String(localized: "An agent asks you a question", bundle: bundle)
            case ("blocked", "auth"): String(localized: "An agent needs you to sign in", bundle: bundle)
            case ("blocked", _): String(localized: "An agent waits for you", bundle: bundle)
            case ("error", _): String(localized: "An agent failed", bundle: bundle)
            default: String(localized: "An agent finished", bundle: bundle)
            }
        }
        return switch (state, kind) {
        case ("blocked", "permission"): String(localized: "\(name) asks for permission", bundle: bundle)
        case ("blocked", "question"): String(localized: "\(name) asks you a question", bundle: bundle)
        case ("blocked", "auth"): String(localized: "\(name) needs you to sign in", bundle: bundle)
        case ("blocked", _): String(localized: "\(name) waits for you", bundle: bundle)
        case ("error", _): String(localized: "\(name) failed", bundle: bundle)
        default: String(localized: "\(name) finished", bundle: bundle)
        }
    }
}
