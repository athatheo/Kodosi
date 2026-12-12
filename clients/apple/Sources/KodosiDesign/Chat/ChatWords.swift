import Foundation
import KodosiBridge

enum ChatWords {
    private static var locale: Locale {
        Locale(identifier: AppLanguage.current)
    }

    static func deed(_ kind: ChatToolKind) -> DosiWords.Deed {
        DosiWords.deed(action(kind))
    }

    private static func action(_ kind: ChatToolKind) -> DosiTool.Action {
        switch kind {
        case .command: .run
        case .read: .read
        case .edit: .edit
        case .write: .write
        case .search: .search
        case .web: .fetch
        case .agent: .delegate
        case .plan: .plan
        case .skill, .question, .other: .other
        }
    }

    static func symbol(_ kind: ChatToolKind) -> KodosiIcon {
        switch kind {
        case .question: .ask
        case .skill: .tools
        default: deed(kind).symbol
        }
    }

    static func step(_ tool: ChatTool) -> String {
        if case let .mcp(call)? = tool.detail {
            return [call.server, call.tool].filter { !$0.isEmpty }.joined(separator: " / ")
        }
        let subject = subject(of: tool)
        if tool.kind == .question, case let .question(questions, answers)? = tool.detail, let first = questions.first {
            return answers.first.map { "\(first.question): \($0)" } ?? first.question
        }
        let deed = deed(tool.kind)
        return tool.state.isOpen ? deed.doing(subject) : deed.done(subject)
    }

    private static func subject(of tool: ChatTool) -> String? {
        let target = tool.target.split(separator: "\n").first.map(String.init) ?? ""
        if !target.isEmpty {
            return target
        }
        return [.skill, .other].contains(tool.kind) ? tool.name : nil
    }

    @MainActor
    static func now(_ now: ChatNow?, in chat: SessionChat) -> String {
        switch now {
        case .writing: String(localized: "writing", bundle: .module)
        case .waiting: String(localized: "waiting", bundle: .module)
        case .retrying: String(localized: "retrying", bundle: .module)
        case .compacting: String(localized: "compacting", bundle: .module)
        case let .tool(id):
            if let item = chat.item(id), case let .tool(tool) = item.body {
                step(tool)
            } else {
                String(localized: "thinking", bundle: .module)
            }
        case .thinking, nil: String(localized: "thinking", bundle: .module)
        }
    }

    static func mode(_ mode: ChatMode) -> String {
        switch mode {
        case .ask: AgentPermissions.ask.label
        case .auto: AgentPermissions.auto.label
        case .unrestricted: AgentPermissions.unrestricted.label
        case .edits: String(localized: "Edits", bundle: .module)
        case .plan: String(localized: "Plan", bundle: .module)
        case .rules: String(localized: "Rules", bundle: .module)
        }
    }

    static func duration(_ ms: UInt64) -> String {
        Duration.milliseconds(Int64(ms)).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .narrow).locale(locale))
    }

    static func cost(_ dollars: Double) -> String {
        dollars.formatted(.currency(code: "USD").precision(.fractionLength(2)).locale(locale))
    }

    static func credits(_ credits: Double) -> String {
        credits.formatted(.number.precision(.fractionLength(0 ... 2)).locale(locale))
    }
}
