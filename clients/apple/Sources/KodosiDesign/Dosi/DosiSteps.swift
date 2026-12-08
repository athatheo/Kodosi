import KodosiBridge
import SwiftUI

struct ThinkingDisclosure: View {
    @Environment(\.theme) private var theme
    let text: String
    let live: Bool
    var seconds: Int?
    var reveal = false
    var hold: (() -> Void)?
    @State private var userOpen: Bool?

    private var shown: Bool {
        userOpen ?? live
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Button {
                hold?()
                userOpen = !shown
            } label: {
                HStack(spacing: 6) {
                    Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(shown ? 90 : 0))
                    Text(live ? String(localized: "Thinking", bundle: .module)
                        : seconds.map { String(localized: "Thought for \($0)s", bundle: .module) } ?? String(localized: "Thought", bundle: .module))
                        .appTextStyle(.footnote)
                }
                .foregroundStyle(theme.colors.inkFaint)
                .controlHeight(24).touchTarget(Rectangle())
            }
            .buttonStyle(.plain).disabled(text.isEmpty)
            .accessibilityValue(shown ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
            if shown, !text.isEmpty {
                SteadyScrollView {
                    Text(text).font(mac: 12, ios: .footnote).lineSpacing(2).foregroundStyle(theme.colors.inkMuted).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(10)
                }
                .defaultScrollAnchor(live ? .bottom : .top)
                .frame(maxHeight: 160).fixedSize(horizontal: false, vertical: true)
                .well(Radius.sm)
                .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: shown)
        .onChange(of: reveal, initial: true) { _, show in
            if show {
                userOpen = true
            }
        }
    }
}

struct DosiThinking: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Text("thinking", bundle: .module).font(mac: 11, ios: .caption, design: .monospaced).foregroundStyle(theme.colors.inkFaint)
            .padding(.leading, 14).controlHeight(18)
            .accessibilityIdentifier("dosi.thinking")
    }
}

struct DosiMini: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    let target: DosiTarget?
    let action: DosiTool.Action

    var body: some View {
        switch target?.kind {
        case .terminal:
            if let target, let session = place.terminal(target.value) {
                AgentMark(session: session, size: 14)
            } else {
                glyph(.terminal)
            }
        case .project:
            ProjectSigil(key: target.map { place.project($0.value)?.id ?? $0.value } ?? "", size: 14)
        case .terminals where !place.sessions().isEmpty:
            HStack(spacing: -5) {
                ForEach(place.sessions().prefix(3)) { session in
                    AgentMark(session: session, size: 14)
                        .overlay { RoundedRectangle(cornerRadius: 4.2, style: .continuous).stroke(theme.colors.ground, lineWidth: 1.5) }
                }
            }
        case .projects where !place.projects().isEmpty:
            HStack(spacing: -5) {
                ForEach(place.projects().prefix(3)) { project in
                    ProjectSigil(key: project.id, size: 14)
                        .overlay { RoundedRectangle(cornerRadius: 4.2, style: .continuous).stroke(theme.colors.ground, lineWidth: 1.5) }
                }
            }
        case .agent:
            AgentMark(kind: AgentKind(program: target?.value ?? ""), size: 14)
        case .url:
            glyph(.web)
        case .file:
            glyph(.doc)
        case .query:
            glyph(.search)
        case .command:
            glyph(.prompt)
        default:
            glyph(DosiWords.deed(action).symbol)
        }
    }

    private func glyph(_ symbol: KodosiIcon) -> some View {
        StepGlyph(symbol: symbol)
    }
}

struct StepGlyph: View {
    @Environment(\.theme) private var theme
    let symbol: KodosiIcon

    var body: some View {
        Image(icon: symbol).font(.system(size: 7.5, weight: .bold)).foregroundStyle(theme.colors.inkMuted)
            .frame(width: 14, height: 14)
            .background(theme.colors.lifted, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
    }
}

struct DosiWork: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.chatFindTarget) private var findTarget
    let items: [DosiItem]
    let hold: () -> Void
    @State private var open = false
    @State private var railOpen = false
    @State private var thoughtOpen = false
    @State private var memoryOpen = false
    @State private var decisionsOpen = false
    @State private var filesOpen = false
    @State private var attention: String?

    private var tools: [(DosiItem, DosiTool)] {
        items.compactMap { item in
            if case let .tool(tool) = item.body {
                return (item, tool)
            }
            return nil
        }
    }

    private var reasoningTexts: [String] {
        items.compactMap { item in
            if case let .reasoning(text, _, _) = item.body, !text.isEmpty {
                return text
            }
            return nil
        }
    }

    private var answeredQuestions: [(DosiItem, DosiQuestion)] {
        items.compactMap { item in
            if case let .question(q) = item.body, q.answer != nil {
                return (item, q)
            }
            return nil
        }
    }

    private var memories: [(DosiItem, DosiTool)] {
        tools.filter { [.remember, .forget].contains($0.1.action) }
    }

    private var fileEdits: [(DosiItem, DosiTool)] {
        tools.filter { [.edit, .write].contains($0.1.action) && $0.1.target?.kind == .file }
    }

    private var railItems: [DosiItem] {
        items.filter { item in
            switch item.body {
            case .tool, .text, .question: true
            default: false
            }
        }
    }

    private var touchedTargets: [DosiTarget] {
        var seen: [DosiTarget] = []
        for (_, tool) in tools {
            guard let target = tool.target, [.terminal, .project].contains(target.kind),
                  !seen.contains(target) else { continue }
            seen.append(target)
        }
        return seen
    }

    private var marks: [DosiTool] {
        let hasTerminal = tools.contains { $0.1.target?.kind == .terminal }
        let hasProject = tools.contains { $0.1.target?.kind == .project }
        var seen: [DosiTarget?] = []
        var picked: [DosiTool] = []
        for (_, tool) in tools where tool.target != nil {
            guard let kind = tool.target?.kind, [.terminal, .terminals, .project, .projects, .agent].contains(kind) else { continue }
            if kind == .terminals, hasTerminal {
                continue
            }
            if kind == .projects, hasProject {
                continue
            }
            guard !seen.contains(tool.target), picked.count < 4 else { continue }
            seen.append(tool.target)
            picked.append(tool)
        }
        return picked
    }

    private var seconds: Int {
        let reported = items.reduce(0) { sum, item in
            if case let .reasoning(_, _, s) = item.body {
                return sum + (s ?? 0)
            }
            return sum
        }
        if reported > 0 {
            return reported
        }
        guard let first = items.first?.at, let last = items.last?.at, last > first else { return 0 }
        let span = Int((last - first) / 1000)
        return span >= 1 ? span : 0
    }

    var body: some View {
        let tools = tools
        let running = tools.contains { $0.1.status == .running }
        let failedCount = tools.count(where: { $0.1.status == .failed })
        let decisions = answeredQuestions
        let memorySteps = memories
        let changed = fileEdits
        let touched = touchedTargets
        let rail = railItems
        let secs = seconds
        let hasChips = failedCount > 0 || !reasoningTexts.isEmpty || !touched.isEmpty || !memorySteps.isEmpty || !decisions.isEmpty || !changed.isEmpty
        let showRail = !hasChips || railOpen

        VStack(alignment: .leading, spacing: 6) {
            // Stage 0: Quiet 1-line-above header with Dosi's touched session/project sigils
            Button {
                hold()
                open.toggle()
            } label: {
                HStack(spacing: 6) {
                    Image(icon: .disclosure)
                        .font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(open ? 90 : 0))
                        .foregroundStyle(theme.colors.inkFaint)
                    if !marks.isEmpty {
                        HStack(spacing: -4) {
                            ForEach(marks.enumerated(), id: \.offset) { _, tool in
                                DosiMini(target: tool.target, action: tool.action)
                                    .overlay {
                                        RoundedRectangle(cornerRadius: 4.2, style: .continuous)
                                            .stroke(theme.colors.ground, lineWidth: 1.5)
                                    }
                            }
                        }
                    }
                    if running {
                        Spinner(size: 10)
                        Text(DosiWords.summary(tools.map(\.1)))
                            .appTextStyle(.footnote)
                            .foregroundStyle(theme.colors.ink)
                            .lineLimit(1)
                    } else {
                        Text(Self.headerSummary(steps: tools.count, decisions: decisions.count, hasThought: !reasoningTexts.isEmpty))
                            .appTextStyle(.footnote)
                            .foregroundStyle(theme.colors.inkMuted)
                            .lineLimit(1)
                    }
                    if failedCount > 0 {
                        HStack(spacing: 4) {
                            Circle().fill(theme.colors.caution).frame(width: 6, height: 6)
                            Text("\(failedCount) failed", bundle: .module)
                                .appTextStyle(.footnote)
                                .foregroundStyle(theme.colors.caution)
                        }
                        .fixedSize()
                    }
                    if !running, secs > 0 {
                        Text(verbatim: "\(secs)s")
                            .appTextStyle(.footnote)
                            .foregroundStyle(theme.colors.inkFaint)
                            .fixedSize()
                    }
                    Spacer(minLength: 0)
                }
                .controlHeight(26).touchTarget(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
            .help(open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module))
            .accessibilityHint(open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module))

            // Stage 1: Borderless solid raised outcome chips (celebrating Dosi's sessions, projects, memory, decisions)
            if open {
                VStack(alignment: .leading, spacing: 8) {
                    if hasChips {
                        FlowLayout(spacing: 5) {
                            if failedCount > 0 {
                                chip(active: false, caution: true) {
                                    hold()
                                    attention = tools.first { $0.1.status == .failed }?.0.id
                                    railOpen = true
                                } label: {
                                    Circle().fill(theme.colors.caution).frame(width: 6, height: 6)
                                    Text("\(failedCount) failed", bundle: .module)
                                }
                            }
                            if !reasoningTexts.isEmpty {
                                chip(active: thoughtOpen) {
                                    hold()
                                    thoughtOpen.toggle()
                                } label: {
                                    Text("Thought", bundle: .module)
                                }
                            }
                            ForEach(touched.prefix(3), id: \.self) { target in
                                chip(active: false) {
                                    place.open(target)
                                } label: {
                                    if target.kind == .terminal, let session = place.terminal(target.value) {
                                        AgentMark(session: session, size: 13)
                                        Text(verbatim: session.name).lineLimit(1)
                                    } else if target.kind == .project {
                                        let proj = place.project(target.value)
                                        ProjectSigil(key: proj?.id ?? target.value, size: 13)
                                        Text(verbatim: proj?.name ?? target.value).lineLimit(1)
                                    } else {
                                        Text(verbatim: target.value).lineLimit(1)
                                    }
                                    Image(icon: .open).font(mac: 8.5, ios: .caption2).foregroundStyle(theme.colors.inkFaint)
                                }
                            }
                            if !memorySteps.isEmpty {
                                chip(active: memoryOpen) {
                                    hold()
                                    memoryOpen.toggle()
                                } label: {
                                    Image(icon: .pin).font(mac: 9, ios: .caption2, weight: .semibold)
                                    Text("Memory", bundle: .module)
                                }
                            }
                            if !decisions.isEmpty {
                                chip(active: decisionsOpen) {
                                    hold()
                                    decisionsOpen.toggle()
                                } label: {
                                    Image(icon: .check).font(mac: 8.5, ios: .caption2, weight: .bold).foregroundStyle(theme.colors.ready)
                                    Text("\(decisions.count) decisions", bundle: .module)
                                }
                            }
                            if !changed.isEmpty {
                                chip(active: filesOpen) {
                                    hold()
                                    filesOpen.toggle()
                                } label: {
                                    Text("Changed \(changed.count) files", bundle: .module)
                                }
                            }
                            if !rail.isEmpty {
                                Button {
                                    hold()
                                    railOpen.toggle()
                                } label: {
                                    HStack(spacing: 4) {
                                        Text(railOpen ? String(localized: "Hide steps", bundle: .module)
                                            : String(localized: "All \(tools.isEmpty ? rail.count : tools.count) steps", bundle: .module))
                                            .appTextStyle(.caption)
                                        Image(icon: .disclosure).font(mac: 7.5, ios: .caption2, weight: .bold)
                                            .rotationEffect(.degrees(railOpen ? 90 : 0))
                                    }
                                    .foregroundStyle(theme.colors.inkFaint)
                                    .padding(.horizontal, 8).controlHeight(26).touchTarget(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }

                    if thoughtOpen, !reasoningTexts.isEmpty {
                        SteadyScrollView {
                            Text(reasoningTexts.joined(separator: "\n\n"))
                                .font(mac: 12, ios: .footnote).lineSpacing(2)
                                .foregroundStyle(theme.colors.inkMuted)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(10)
                        }
                        .frame(maxHeight: 160).fixedSize(horizontal: false, vertical: true)
                        .well(Radius.sm)
                        .transition(.opacity)
                    }

                    if memoryOpen, !memorySteps.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            ForEach(memorySteps, id: \.0.id) { _, tool in
                                HStack(alignment: .firstTextBaseline, spacing: 6) {
                                    Image(icon: .pin).font(mac: 9.5, ios: .caption2, weight: .semibold)
                                        .foregroundStyle(theme.colors.inkFaint)
                                    Text(DosiWords.receipt(tool))
                                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                                        .textSelection(.enabled)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                        .well(Radius.sm)
                        .transition(.opacity)
                    }

                    if decisionsOpen, !decisions.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            ForEach(decisions, id: \.0.id) { _, q in
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(verbatim: q.question).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                                    let chosen = q.answer?.isEmpty == false ? q.answer!.joined(separator: ", ") : String(localized: "not answered", bundle: .module)
                                    HStack(spacing: 5) {
                                        Image(icon: q.answer?.isEmpty == false ? .check : .empty)
                                            .font(mac: 8.5, ios: .caption2, weight: .bold)
                                            .foregroundStyle(q.answer?.isEmpty == false ? theme.colors.ready : theme.colors.inkFaint)
                                        Text(verbatim: chosen).appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                                    }
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                        .well(Radius.sm)
                        .transition(.opacity)
                    }

                    if filesOpen, !changed.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            ForEach(changed, id: \.0.id) { _, tool in
                                HStack(spacing: 6) {
                                    Image(icon: tool.action == .write ? .compose : .edit)
                                        .font(mac: 9.5, ios: .caption2, weight: .semibold)
                                        .foregroundStyle(theme.colors.inkFaint)
                                    Text(verbatim: tool.target?.value ?? DosiWords.receipt(tool))
                                        .appTextStyle(.monoCaption).foregroundStyle(theme.colors.ink)
                                        .lineLimit(1).truncationMode(.head)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                        .well(Radius.sm)
                        .transition(.opacity)
                    }

                    // Stage 2: Borderless hairline vertical rail behind solid icon/sigil badges (trimmed to badge centers)
                    if showRail, !rail.isEmpty {
                        VStack(alignment: .leading, spacing: 2) {
                            ForEach(rail) { item in
                                DosiStepLine(item: item, hold: hold, showAttention: item.id == attention)
                            }
                        }
                        .padding(.leading, 15)
                        .background(alignment: .leading) {
                            Rectangle().fill(theme.colors.hairline).frame(width: 1)
                                .padding(.leading, 10)
                                .padding(.vertical, 14)
                        }
                        .padding(.bottom, 4)
                        .transition(.opacity)
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .animation(theme.motion.snappy, value: railOpen)
        .animation(theme.motion.snappy, value: thoughtOpen)
        .animation(theme.motion.snappy, value: memoryOpen)
        .animation(theme.motion.snappy, value: decisionsOpen)
        .animation(theme.motion.snappy, value: filesOpen)
        .onChange(of: findTarget, initial: true) { _, target in
            guard let target, let matched = items.first(where: { $0.id == target }) else { return }
            attention = nil
            open = true
            switch matched.body {
            case .reasoning:
                thoughtOpen = true
            case .question:
                decisionsOpen = true
            default:
                railOpen = true
            }
        }
    }

    private func chip(
        active: Bool,
        caution: Bool = false,
        action: @escaping () -> Void,
        @ContentBuilder label: () -> some View,
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                label()
            }
            .appTextStyle(.caption)
            .foregroundStyle(caution ? theme.colors.caution : active ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.horizontal, 10)
            .controlHeight(26)
            .raisedCapsule(fill: active ? theme.colors.lifted : theme.colors.raised)
            .touchTarget(Capsule())
        }
        .buttonStyle(.plain)
    }

    private static func headerSummary(steps: Int, decisions: Int, hasThought: Bool) -> String {
        if steps == 0, decisions == 0, hasThought {
            return String(localized: "Thought", bundle: .module)
        }
        if steps == 0, decisions > 0 {
            return String(localized: "\(decisions) decisions", bundle: .module)
        }
        let stepsWords = String(localized: "\(steps) steps", bundle: .module)
        guard decisions > 0 else { return stepsWords }
        let decWords = String(localized: "\(decisions) decisions", bundle: .module)
        return "\(stepsWords), \(decWords)"
    }
}

struct DosiStepLine: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.dosiComputer) private var computer
    @Environment(\.chatFindTarget) private var findTarget
    let item: DosiItem
    let hold: () -> Void
    var showAttention = false
    @State private var open = false

    private func openable(_ tool: DosiTool) -> Bool {
        if tool.showsOnCanvas, tool.target?.kind == .file {
            return place.dosi.canvas(showing: tool, on: computer) != nil
        }
        if tool.showsOnCanvas {
            return true
        }
        switch tool.target?.kind {
        case .terminal, .project, .terminals, .url:
            return true
        #if os(iOS)
            case .projects:
                return true
        #endif
        default:
            return false
        }
    }

    var body: some View {
        switch item.body {
        case let .tool(tool):
            let canOpen = openable(tool)
            let hasOutput = tool.output != nil
            let isFailed = tool.status == .failed
            let rowContent = HStack(spacing: 8) {
                DosiRailBadge(target: tool.target, action: tool.action, failed: isFailed)
                Text(DosiWords.receipt(tool))
                    .font(mac: 11.5, ios: .footnote, design: .monospaced)
                    .foregroundStyle(tool.status == .running || isFailed ? theme.colors.ink : theme.colors.inkMuted)
                    .lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 4)
                if tool.status == .running {
                    Spinner(size: 10)
                } else if isFailed {
                    Circle().fill(theme.colors.caution).frame(width: 6, height: 6)
                }
                if hasOutput {
                    Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(open ? 90 : 0))
                        .foregroundStyle(theme.colors.inkFaint)
                }
            }
            #if os(iOS)
            .frame(minHeight: 38)
            #else
            .frame(minHeight: 28)
            #endif
            .contentShape(Rectangle())
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    if hasOutput || canOpen {
                        Button {
                            if hasOutput {
                                hold()
                                open.toggle()
                            } else if canOpen {
                                place.open(tool, of: computer)
                            }
                        } label: {
                            rowContent
                        }
                        .buttonStyle(.plain)
                        .help(tool.target?.value ?? "")
                    } else {
                        rowContent.help(tool.target?.value ?? "")
                    }
                    if canOpen {
                        Button { place.open(tool, of: computer) } label: {
                            Image(icon: .open).font(mac: 10, ios: .caption)
                                .foregroundStyle(theme.colors.inkFaint)
                                .frame(width: 22).controlHeight(24).touchTarget(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help(tool.target?.value ?? "")
                    }
                }
                if open, let output = tool.output {
                    CodeTile(text: "", output: output)
                        .padding(.leading, 18).padding(.bottom, 6)
                        .transition(AnyTransition.unfold)
                }
            }
            .animation(theme.motion.snappy, value: open)
            .onChange(of: showAttention, initial: true) { _, show in
                if show, hasOutput {
                    open = true
                }
            }
            .onChange(of: findTarget, initial: true) { _, target in
                if target == item.id, hasOutput {
                    open = true
                }
            }
        case let .text(text, _):
            Text(verbatim: text)
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                .textSelection(.enabled)
                .padding(.vertical, 4).padding(.leading, 4)
        case let .question(q):
            let chosen = q.answer?.isEmpty == false ? q.answer!.joined(separator: ", ") : String(localized: "not answered", bundle: .module)
            HStack(spacing: 8) {
                RailIconBadge(symbol: q.answer?.isEmpty == false ? .check : .empty, halo: theme.colors.ground)
                Text(verbatim: "\(q.question) → \(chosen)")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .lineLimit(2)
            }
            #if os(iOS)
            .frame(minHeight: 38)
            #else
            .frame(minHeight: 28)
            #endif
        default:
            EmptyView()
        }
    }
}

private struct DosiRailBadge: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    let target: DosiTarget?
    let action: DosiTool.Action
    let failed: Bool

    var body: some View {
        if failed {
            RailIconBadge(symbol: DosiWords.deed(action).symbol, sign: .failed, halo: theme.colors.ground)
        } else if target?.kind == .terminal, let target, let session = place.terminal(target.value) {
            AgentMark(session: session, size: 18)
                .frame(width: 20, height: 20)
                .padding(2)
                .background(theme.colors.ground, in: RoundedRectangle(cornerRadius: Radius.xs + 2, style: .continuous))
                .padding(.leading, -17)
        } else if target?.kind == .project, let target {
            ProjectSigil(key: place.project(target.value)?.id ?? target.value, size: 18)
                .frame(width: 20, height: 20)
                .padding(2)
                .background(theme.colors.ground, in: RoundedRectangle(cornerRadius: Radius.xs + 2, style: .continuous))
                .padding(.leading, -17)
        } else if target?.kind == .agent, let target {
            AgentMark(kind: AgentKind(program: target.value), size: 18)
                .frame(width: 20, height: 20)
                .padding(2)
                .background(theme.colors.ground, in: RoundedRectangle(cornerRadius: Radius.xs + 2, style: .continuous))
                .padding(.leading, -17)
        } else {
            let symbol: KodosiIcon = switch target?.kind {
            case .url: .web
            case .file: .doc
            case .query: .search
            case .command: .prompt
            default: DosiWords.deed(action).symbol
            }
            RailIconBadge(symbol: symbol, halo: theme.colors.ground)
        }
    }
}

struct DosiCanvasResult: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.chatFindTarget) private var findTarget
    let item: DosiItem
    let name: String
    let steps: [DosiItem]
    let hold: () -> Void
    @State private var open = false

    private var hasDetails: Bool {
        steps.contains { step in
            if case let .tool(tool) = step.body {
                return tool.output != nil
            }
            return false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 12) {
                if case let .tool(tool) = item.body {
                    Button { place.open(tool, of: item.computer) } label: { CanvasFileTitle(name: name, available: true) }
                        .buttonStyle(.plain)
                        .accessibilityLabel(Text("Open \(name) on canvas", bundle: .module)).accessibilityIdentifier("dosi.canvas.file")
                }
                if hasDetails {
                    Button { hold(); open.toggle() } label: {
                        Text(open ? "Hide" : "Details", bundle: .module)
                            .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                            .padding(.horizontal, 6).controlHeight(24).touchTarget(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module))
                }
            }
            .foregroundStyle(theme.colors.inkMuted)
            if open {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(steps) { step in
                        if case let .tool(tool) = step.body, let output = tool.output {
                            CodeTile(text: "", output: output)
                        }
                    }
                }
            }
        }
        .onChange(of: findTarget, initial: true) {
            _, id in if steps.contains(where: { $0.id == id }) {
                open = true
            }
        }
    }
}
