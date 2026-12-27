import KodosiBridge
import SwiftUI

/// The sizes in the card of a question. The card has room for its longest text with the head and the keys around it, so what
/// answers the question stays in sight.
@MainActor
enum AskRoom {
    static let edge: CGFloat = 11
    static let gap: CGFloat = 10
    static let head: CGFloat = 22
    static let text: CGFloat = 260

    static func card(_ theme: AppTheme) -> CGFloat {
        2 * edge + theme.scaled(head + KodosiButtonStyle.Size.small.height) + 2 * gap + text
    }
}

struct ChatAskCard: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat
    let ask: ChatAsk
    let agent: AgentKind
    /// A field of the card has the keyboard.
    let filling: FocusState<Bool>.Binding
    let showTerminal: () -> Void

    var body: some View {
        Group {
            switch ask.body {
            case .terminal:
                Button(action: showTerminal) { Text("Answer in terminal", bundle: .module) }
                    .buttonStyle(.kodosi(.primary, size: .small))
                    .accessibilityIdentifier("chat.ask.terminal")
            case let .permission(tool, always, helper, reason):
                ChatPermission(chat: chat, ask: ask, agent: agent, tool: tool, always: always, helper: helper, reason: reason)
            case let .question(questions):
                ChatQuestions(chat: chat, ask: ask, agent: agent, questions: questions, filling: filling)
            case let .plan(text, choices):
                ChatPlan(chat: chat, ask: ask, agent: agent, text: text, choices: choices)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, AskRoom.edge)
        .frame(maxWidth: .infinity, alignment: .leading)
        .raised(Radius.lg, fill: theme.colors.raised, elevation: .lifted)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat.ask.\(AccessibilityIdentifier.token(ask.id))")
    }
}

private struct AskHeader<Title: View>: View {
    let agent: AgentKind
    let sign: StatusSign.Form
    @ContentBuilder let title: Title

    var body: some View {
        HStack(alignment: .center, spacing: 8) {
            AgentMark(kind: agent, size: 20).accessibilityHidden(true)
            title
            Spacer(minLength: 4)
            StatusSign(form: sign, size: 14)
        }
        .frame(minHeight: AskRoom.head)
    }
}

private struct AnswerKey: View {
    let chat: SessionChat
    let ask: ChatAsk
    let answer: ChatAnswer
    let kind: KodosiButtonStyle.Kind
    let label: Text
    var wide = false

    var body: some View {
        Button { chat.answer(ask, answer) } label: {
            label.lineLimit(nil).padding(.vertical, 5).frame(maxWidth: wide ? .infinity : nil)
        }
        .buttonStyle(.kodosi(kind, size: .small))
        // A key that gives way lets the card measure less than its words need, and their last line is cut.
        .fixedSize(horizontal: false, vertical: true)
    }
}

private struct ChatPermission: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat
    let ask: ChatAsk
    let agent: AgentKind
    let tool: ChatTool
    let always: AskAlways?
    let helper: String
    let reason: String

    var body: some View {
        ViewThatFits(in: .vertical) {
            card(command: 140, lines: 14)
            card(command: 56, lines: 4)
            SteadyScrollView { card(command: 140, lines: 14) }.hintsAtMore()
        }
    }

    private func card(command: CGFloat, lines most: Int) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            AskHeader(agent: agent, sign: .hand) {
                HStack(spacing: 6) {
                    StepSymbol(kind: tool.kind)
                    Text(verbatim: tool.target.isEmpty ? tool.name : tool.target)
                        .appTextStyle(.mono).foregroundStyle(theme.colors.ink)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                        .help(tool.name)
                }
            }
            if !helper.isEmpty {
                Label { Text(verbatim: helper) } icon: { Image(icon: .agents) }
                    .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
            }
            if !reason.isEmpty {
                Text(verbatim: reason).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
            if case let .command(text, _, _)? = tool.detail {
                CodeTile(text: text, most: command)
            } else if case let .change(files)? = tool.detail {
                let lines = files.flatMap(\.lines)
                if !lines.isEmpty { ChangeLines(lines: lines, most: most) }
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 6) {
                    decisions
                    Spacer(minLength: 6)
                    alwaysKey
                }
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 6) { decisions }
                    alwaysKey
                }
            }
        }
    }

    @ContentBuilder
    private var decisions: some View {
        AnswerKey(chat: chat, ask: ask, answer: .allow, kind: .primary, label: Text("Allow once", bundle: .module))
            .accessibilityIdentifier("chat.ask.allow")
        AnswerKey(chat: chat, ask: ask, answer: .deny(nil), kind: .secondary, label: Text("Deny", bundle: .module))
            .accessibilityIdentifier("chat.ask.deny")
    }

    @ContentBuilder
    private var alwaysKey: some View {
        if let always {
            let offer = label(for: always.target)
            let offered = Text(verbatim: offer.text).monospaced(offer.code).foregroundStyle(theme.colors.inkMuted)
            let label = always.session
                ? Text("Allow \(offered) for this session", bundle: .module)
                : Text("Always \(offered)", bundle: .module)
            AnswerKey(chat: chat, ask: ask, answer: .always, kind: .secondary, label: label)
                .help(label)
                .accessibilityIdentifier("chat.ask.always")
        }
    }

    private func label(for target: AskAlways.Target) -> (text: String, code: Bool) {
        switch target {
        case let .rule(text): (text, true)
        case let .mode(mode): (ChatWords.mode(mode), false)
        }
    }
}

private struct ChatQuestions: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat
    let ask: ChatAsk
    let agent: AgentKind
    let questions: [ChatQuestion]
    let filling: FocusState<Bool>.Binding
    private var picked: [Int: [ChatPick]] {
        chat.picks(for: ask)
    }

    private var direct: Bool {
        questions.count == 1 && !questions[0].multiple && !questions[0].optional
    }

    private var hasField: Bool {
        !direct && questions.contains(where: \.options.isEmpty)
    }

    var body: some View {
        if hasField {
            // The keyboard takes room from the card. In another shape the field would be a new one, and the keyboard would go again.
            SteadyScrollView { complete }.hintsAtMore()
        } else {
            ViewThatFits(in: .vertical) {
                complete
                VStack(alignment: .leading, spacing: AskRoom.gap) {
                    header
                    SteadyScrollView(upTo: AskRoom.text) { VStack(alignment: .leading, spacing: 14) { list } }.hintsAtMore()
                    sendKey
                }
                SteadyScrollView { complete }.hintsAtMore()
            }
        }
    }

    private var complete: some View {
        VStack(alignment: .leading, spacing: AskRoom.gap) {
            header
            list
            sendKey
        }
    }

    private var header: some View {
        AskHeader(agent: agent, sign: .question) {
            let topics = questions.map(\.header).filter { !$0.isEmpty }
            if !topics.isEmpty {
                Text(verbatim: topics.joined(separator: " · ")).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
            }
        }
    }

    private var list: some View {
        ForEach(questions.indices, id: \.self) { index in
            let question = questions[index]
            let label = !question.optional && questions.contains(where: \.optional) ? question.question + " *" : question.question
            VStack(alignment: .leading, spacing: 8) {
                Text(verbatim: label).appTextStyle(.body).foregroundStyle(theme.colors.ink).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                if !question.options.isEmpty {
                    ChatOptions(question: question, chosen: picked[index] ?? []) { choose($0, in: index) }
                } else if !direct {
                    TextField(text: Binding(
                        get: { picked[index]?.first?.words ?? "" },
                        set: { chat.pick([.words($0)], at: index, for: ask) },
                    )) { EmptyView() }
                        .textFieldStyle(WellTextFieldStyle())
                        .focused(filling)
                        .accessibilityLabel(Text(verbatim: label))
                        .accessibilityIdentifier("chat.ask.field.\(index)")
                }
            }
        }
    }

    @ContentBuilder
    private var sendKey: some View {
        if !direct {
            Button { send() } label: { Text("Send", bundle: .module) }
                .buttonStyle(.kodosi(.primary, size: .small))
                .disabled(questions.indices.contains { index in
                    !questions[index].optional && (picked[index] ?? []).allSatisfy(\.isBlank)
                })
                .accessibilityIdentifier("chat.ask.send")
        }
    }

    private func choose(_ option: ChatPick, in index: Int) {
        if direct {
            chat.answer(ask, .answers([[option]]))
            return
        }
        var chosen = picked[index] ?? []
        if questions[index].multiple {
            if let at = chosen.firstIndex(of: option) {
                chosen.remove(at: at)
            } else {
                chosen.append(option)
            }
        } else {
            chosen = questions[index].optional && chosen.contains(option) ? [] : [option]
        }
        withAnimation(theme.motion.snappy) { chat.pick(chosen, at: index, for: ask) }
    }

    private func send() {
        chat.answer(ask, .answers(questions.indices.map { picked[$0] ?? [] }))
    }
}

private struct ChatOptions: View {
    @Environment(\.theme) private var theme
    let question: ChatQuestion
    let chosen: [ChatPick]
    let choose: (ChatPick) -> Void
    @Namespace private var thumb

    var body: some View {
        VStack(spacing: 2) {
            ForEach(question.options.indices, id: \.self) { place in
                let option = question.options[place]
                let on = chosen.contains(.option(place))
                Button { choose(.option(place)) } label: {
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(verbatim: option.label).appTextStyle(.subhead)
                                .foregroundStyle(on ? theme.colors.ink : theme.colors.inkMuted)
                            if !option.description.isEmpty {
                                Text(verbatim: option.description).appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                                    .lineLimit(3)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .multilineTextAlignment(.leading)
                        if question.multiple {
                            Image(icon: on ? .done.fill : .circle)
                                .font(mac: 13, ios: .body)
                                .foregroundStyle(on ? theme.colors.accent : theme.colors.inkFaint)
                                .contentTransition(.symbolEffect(.replace))
                        }
                    }
                    .padding(.horizontal, 11).padding(.vertical, 7)
                    .frame(minHeight: Self.row)
                    .background {
                        if on {
                            RaisedBackground(shape: RoundedRectangle(cornerRadius: Radius.md - 3, style: .continuous),
                                             fill: theme.colors.raised, elevation: .resting)
                                .matchedGeometryEffect(id: question.multiple ? place : 0, in: thumb)
                        }
                    }
                    .hoverRow(radius: Radius.md - 3, selected: on)
                }
                .buttonStyle(PressScaleStyle(scale: 0.98))
                .accessibilityAddTraits(on ? .isSelected : [])
                .accessibilityIdentifier("chat.ask.option.\(AccessibilityIdentifier.token(option.label))")
            }
        }
        .padding(3)
        .well(Radius.md)
    }

    private static var row: CGFloat {
        #if os(iOS)
            40
        #else
            28
        #endif
    }
}

private struct ChatPlan: View {
    @Environment(\.theme) private var theme
    @Environment(\.verticalSizeClass) private var height
    let chat: SessionChat
    let ask: ChatAsk
    let agent: AgentKind
    let text: String
    let choices: [PlanChoice]

    var body: some View {
        ViewThatFits(in: .vertical) {
            card(most: AskRoom.text)
            card(most: 120)
            card(most: 56)
            SteadyScrollView { card(most: AskRoom.text) }.hintsAtMore()
        }
    }

    private func card(most: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: AskRoom.gap) {
            AskHeader(agent: agent, sign: .hand) {
                HStack(spacing: 6) {
                    StepSymbol(kind: .plan)
                    Text(verbatim: ChatWords.mode(.plan)).appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                }
            }
            if !text.isEmpty {
                SteadyScrollView(upTo: most) {
                    AgentProse(text: text, live: false).frame(maxWidth: .infinity, alignment: .leading).padding(12)
                }
                .hintsAtMore()
                .background(theme.colors.surface, in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
            }
            keys
        }
    }

    /// A phone on its side is wide and low, so there the keys stand side by side as on the Mac.
    private var stacked: Bool {
        #if os(iOS)
            height != .compact
        #else
            false
        #endif
    }

    private var keys: some View {
        let layout = stacked ? AnyLayout(VStackLayout(spacing: 6)) : AnyLayout(FlowLayout(spacing: 6))
        return layout { choiceKeys(wide: stacked) }
    }

    @ContentBuilder
    private func choiceKeys(wide: Bool) -> some View {
        ForEach(choices.indices, id: \.self) { index in
            let choice = choices[index]
            AnswerKey(chat: chat, ask: ask, answer: .plan(choice), kind: index == 0 ? .primary : .secondary, label: Self.label(choice), wide: wide)
                .accessibilityIdentifier("chat.ask.plan.\(choice.rawValue)")
        }
        AnswerKey(chat: chat, ask: ask, answer: .deny(nil), kind: .secondary, label: Text("Keep planning", bundle: .module), wide: wide)
            .accessibilityIdentifier("chat.ask.deny")
    }

    private static func label(_ choice: PlanChoice) -> Text {
        switch choice {
        case .go: Text("Approve", bundle: .module)
        case .ask: Text("Approve and ask before each change", bundle: .module)
        case .edits: Text("Approve and allow edits", bundle: .module)
        case .auto: Text("Approve and use the safety check", bundle: .module)
        case .alone: Text("Approve without further prompts", bundle: .module)
        case .helpers: Text("Approve and let helpers work alone", bundle: .module)
        case .leave: Text("Leave plan mode", bundle: .module)
        }
    }
}
