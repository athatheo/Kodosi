import KodosiBridge
import KodosiDesign
import SwiftUI

struct ViewQuestion: View {
    private enum Focus: Hashable {
        case question, ask
    }

    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var closePanel
    let answer: (_ chat: Bool, _ always: Bool) -> Void
    @State private var face: SessionFace
    @State private var settled = false
    @FocusState private var focus: Focus?

    init(chat: Bool, answer: @escaping (_ chat: Bool, _ always: Bool) -> Void) {
        self.answer = answer
        _face = State(initialValue: SessionFace(chat: chat))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Terminal or chat?").appTextStyle(.headline).foregroundStyle(theme.colors.ink)
                .accessibilityAddTraits(.isHeader)
            SegmentedPill(
                selection: $face, options: [SessionFace.terminal, .chat].map { SegmentOption(value: $0, title: $0.label, symbol: $0.symbol) },
                identifier: "launcher.question",
            )
            HStack(spacing: 8) {
                Spacer(minLength: 0)
                Button("Ask me every time") { answer(face == .chat, false) }
                    .buttonStyle(.kodosi(.secondary))
                    .focused($focus, equals: .ask)
                    .accessibilityIdentifier("launcher.question.ask")
                Button { answer(face == .chat, true) } label: {
                    HStack(spacing: 8) {
                        Text("Set as default")
                        Image(icon: .return).font(scaled: 11, weight: .bold).opacity(focus == .ask ? 0 : 0.6)
                    }
                }
                .buttonStyle(.kodosi(.primary))
                .accessibilityIdentifier("launcher.question.default")
            }
            .padding(.top, 4)
        }
        .padding(16)
        .focusable()
        .focused($focus, equals: .question)
        .focusEffectDisabled(focus == .question)
        .onKeyPress(.leftArrow) { pick(.terminal) }
        .onKeyPress(.rightArrow) { pick(.chat) }
        .onKeyPress(.return, phases: .down) { _ in
            if settled {
                answer(face == .chat, focus != .ask)
            }
            return .handled
        }
        .onAppear { focus = .question }
        .task {
            try? await Task.sleep(for: .milliseconds(400))
            settled = true
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Terminal or chat?"))
        .accessibilityAction(.escape) { closePanel() }
        .accessibilityIdentifier("launcher.question")
    }

    private func pick(_ face: SessionFace) -> KeyPress.Result {
        self.face = face
        return .handled
    }
}
