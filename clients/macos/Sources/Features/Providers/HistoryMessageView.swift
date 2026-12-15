import KodosiDesign
import SwiftUI

struct HistoryMessageView: View {
    @Environment(\.theme) private var theme
    let entry: ConversationEntry
    let agent: AgentKind
    @State private var toolOpen = false
    @State private var expanded: (chunks: [String], truncated: Bool)?

    private var isTool: Bool {
        entry.toolName != nil
    }

    var body: some View {
        if isTool {
            tool
        } else if entry.role == "user" {
            HStack {
                Spacer(minLength: 60)
                text.projectBubble()
            }
        } else {
            HStack(alignment: .top, spacing: 10) {
                AgentMark(kind: agent, size: 24)
                text.frame(maxWidth: .infinity, alignment: .leading).padding(.top, 3)
            }
        }
    }

    private var text: some View {
        let preview = TextChunks.cappedHead(entry.content, maxBytes: isTool ? 4000 : 2000)
        return VStack(alignment: .leading, spacing: 6) {
            if let expanded {
                LazyVStack(alignment: .leading, spacing: 2) {
                    ForEach(expanded.chunks.indices, id: \.self) { index in
                        line(expanded.chunks[index])
                    }
                    if expanded.truncated {
                        Text(verbatim: "…").appTextStyle(isTool ? .monoCaption : .body).foregroundStyle(theme.colors.inkFaint)
                    }
                }
                .frame(maxWidth: isTool ? .infinity : nil, alignment: .leading)
            } else {
                line(preview.truncated ? preview.text + "…" : preview.text)
            }
            if preview.truncated {
                Button(expanded == nil ? "Show all" : "Show less") {
                    if expanded == nil {
                        let full = TextChunks.cappedHead(entry.content, maxBytes: 128_000)
                        expanded = (TextChunks.split(full.text), full.truncated)
                    } else {
                        expanded = nil
                    }
                }
                .buttonStyle(.kodosi(.ghost, size: .small))
            }
        }
    }

    private func line(_ words: String) -> some View {
        Text(verbatim: words)
            .appTextStyle(isTool ? .monoCaption : .body)
            .lineSpacing(isTool ? 0 : 3)
            .foregroundStyle(isTool ? theme.colors.inkMuted : theme.colors.ink)
            .textSelection(.enabled)
    }

    private var tool: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button { withAnimation(theme.motion.spring) { toolOpen.toggle() } } label: {
                HStack(spacing: 6) {
                    Image(icon: .tools).font(scaled: 9, weight: .semibold)
                    Text(entry.toolName ?? String(localized: "Tool")).lineLimit(1)
                    Image(icon: .disclosure).font(scaled: 7, weight: .bold).rotationEffect(.degrees(toolOpen ? 90 : 0))
                }
                .appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                .padding(.horizontal, 9).frame(height: 22).background(theme.colors.ink.opacity(0.07), in: Capsule())
            }
            .buttonStyle(.plain)
            if toolOpen {
                text
                    .padding(10).frame(maxWidth: .infinity, alignment: .leading).well(Radius.md)
                    .transition(AnyTransition.unfold)
            }
        }
        .padding(.leading, 34)
    }
}
