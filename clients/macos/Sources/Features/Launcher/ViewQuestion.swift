import KodosiBridge
import KodosiDesign
import SwiftUI

/// Asks whether an agent opens in its terminal or its chat before it starts. Picking a view
/// starts it there.
struct ViewQuestion: View {
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var closePanel
    @Namespace private var thumb
    let agent: AgentInfo
    let answer: (_ chat: Bool, _ always: Bool) -> Void
    @State private var face: SessionFace
    @State private var always = true
    @State private var onTick = false
    /// A key meant for the prompt a moment ago, such as a repeated Return, does not answer.
    @State private var settled = false
    @FocusState private var focused: Bool

    init(agent: AgentInfo, chat: Bool, answer: @escaping (_ chat: Bool, _ always: Bool) -> Void) {
        self.agent = agent
        self.answer = answer
        _face = State(initialValue: SessionFace(chat: chat))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 3) {
                Text("Terminal or chat?").appTextStyle(.headline).foregroundStyle(theme.colors.ink)
                    .accessibilityAddTraits(.isHeader)
                Text("Choose how \(agent.kind.label) opens.").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 3) {
                option(.terminal)
                option(.chat)
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(3)
            .well(Radius.md)
            .animation(theme.motion.snappy, value: face)
            VStack(alignment: .leading, spacing: 6) {
                Toggle(isOn: $always) { Text("Make this my default for every agent") }
                    .toggleStyle(TickStyle())
                    .padding(.horizontal, 6).padding(.vertical, 5)
                    .background {
                        RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
                            .fill(theme.colors.ink.opacity(onTick ? 0.06 : 0))
                    }
                    .padding(.horizontal, -6)
                    .animation(theme.motion.hover, value: onTick)
                    .accessibilityIdentifier("launcher.question.always")
                Text("You can change it later in Settings.").appTextStyle(.caption).fontWeight(.regular)
                    .foregroundStyle(theme.colors.inkFaint)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(16)
        .frame(width: 400, alignment: .leading)
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(.leftArrow) { highlight(.terminal) }
        .onKeyPress(.rightArrow) { highlight(.chat) }
        .onKeyPress(.upArrow) { highlight(face) }
        .onKeyPress(.downArrow) {
            onTick = true
            return .handled
        }
        .onKeyPress(.return, phases: .down) { _ in
            guard settled else { return .handled }
            if onTick {
                always.toggle()
            } else {
                answer(face == .chat, always)
            }
            return .handled
        }
        .onKeyPress(.space, phases: .down) { _ in
            guard onTick else { return .ignored }
            always.toggle()
            return .handled
        }
        .onAppear { focused = true }
        .task {
            try? await Task.sleep(for: .milliseconds(400))
            settled = true
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Terminal or chat?"))
        .accessibilityAction(.escape) { closePanel() }
        .accessibilityIdentifier("launcher.question")
    }

    private func highlight(_ face: SessionFace) -> KeyPress.Result {
        onTick = false
        self.face = face
        return .handled
    }

    private func option(_ face: SessionFace) -> some View {
        let lit = face == self.face
        let shape = RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
        return Button { answer(face == .chat, always) } label: {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 7) {
                    Image(icon: face.symbol).font(scaled: 12, weight: .semibold)
                        .foregroundStyle(lit ? agent.kind.tint : theme.colors.inkFaint)
                    Text(verbatim: face.label).appTextStyle(.subhead)
                        .foregroundStyle(lit ? theme.colors.ink : theme.colors.inkMuted)
                    Spacer(minLength: 4)
                    Image(icon: .return).font(scaled: 10, weight: .bold).foregroundStyle(theme.colors.inkFaint)
                        .opacity(lit && !onTick ? 1 : 0)
                }
                Text(verbatim: face.opening(ownChat: agent.ownChat)).appTextStyle(.footnote)
                    .foregroundStyle(lit ? theme.colors.inkMuted : theme.colors.inkFaint)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 11).padding(.vertical, 9)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background {
                if lit {
                    RaisedBackground(shape: shape, fill: theme.colors.raised, elevation: .resting)
                        .matchedGeometryEffect(id: "thumb", in: thumb)
                }
            }
            .contentShape(shape)
        }
        .buttonStyle(PressScaleStyle(scale: 0.98))
        .onHover { inside in
            if inside {
                onTick = false
                self.face = face
            }
        }
        .accessibilityLabel(Text(verbatim: face.label))
        .accessibilityHint(Text(verbatim: face.opening(ownChat: agent.ownChat)))
        .accessibilityAddTraits(lit ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier("launcher.question.\(face.rawValue)")
    }
}
