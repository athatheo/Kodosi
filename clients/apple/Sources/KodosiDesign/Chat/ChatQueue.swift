import KodosiBridge
import SwiftUI

struct ChatQueuedRow: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat
    let queued: ChatQueued
    let agent: AgentKind
    let showTerminal: () -> Void

    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            HStack(alignment: .center, spacing: 6) {
                Spacer(minLength: 40)
                if queued.given == nil {
                    IconButton(title: "Remove", bundle: .module, symbol: .close,
                               identifier: "chat.queued.remove.\(AccessibilityIdentifier.token(queued.id))", size: 22)
                    {
                        chat.unqueue(queued)
                    }
                }
                let bubble = HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Image(icon: sign)
                        .font(mac: 9, ios: .caption2, weight: .semibold)
                        .foregroundStyle(queued.refused != nil && !queued.terminal ? theme.colors.caution : theme.colors.inkFaint)
                        .accessibilityLabel(status)
                    if let handoff = queued.said.handoff {
                        ChatHandOffLine(handoff: handoff, style: .footnote)
                    } else {
                        if !queued.said.text.isEmpty {
                            Text(queued.said.text).appTextStyle(.footnote).foregroundStyle(theme.colors.ink).lineLimit(2)
                                .messageTextSelection()
                        }
                        if !queued.said.pictures.isEmpty {
                            HStack(spacing: 4) {
                                ForEach(Array(queued.said.pictures.enumerated()), id: \.offset) { _, picture in
                                    ChatPictureThumb(picture: picture, size: CGSize(width: 24, height: 24), radius: Radius.xs).fixedSize()
                                }
                            }
                            .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
                        }
                        if !queued.said.files.isEmpty {
                            MessageFiles(files: queued.said.files.map(\.name), size: 24)
                        }
                    }
                }
                .projectBubble()
                .help(status)
                if queued.said.handoff == nil, !queued.said.text.isEmpty {
                    bubble.copiesMessage(queued.said.text, preview: ProjectBubble())
                } else {
                    bubble
                }
            }
            if let refusal = queued.refused, !queued.terminal {
                Text(verbatim: refusal)
                    .appTextStyle(.caption)
                    .foregroundStyle(theme.colors.caution)
                    .multilineTextAlignment(.trailing)
                    .padding(.leading, 40)
                    .accessibilityHidden(true)
            }
            if queued.terminal {
                Button(action: showTerminal) {
                    Tag(text: String(localized: "Command needs terminal view", bundle: .module), symbol: .terminal, tone: .accent)
                        .touchTarget(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("chat.queued.terminal")
            }
        }
        .accessibilityElement(children: .contain)
    }

    private var sign: KodosiIcon {
        if queued.terminal {
            return .terminal
        }
        if queued.refused != nil {
            return .warning
        }
        return queued.given == nil ? .clock : .check
    }

    private var status: Text {
        if queued.terminal {
            return Text("Command needs terminal view", bundle: .module)
        }
        if let refused = queued.refused {
            return Text(verbatim: refused)
        }
        return switch queued.given {
        case .step: Text("\(agent.label) reads this before its next step.", bundle: .module)
        case .turn: Text("\(agent.label) reads this after its turn.", bundle: .module)
        case nil: Text("Waiting for \(agent.label)", bundle: .module)
        }
    }
}
