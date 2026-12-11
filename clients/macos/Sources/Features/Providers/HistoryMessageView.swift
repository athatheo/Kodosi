import KodosiDesign
import SwiftUI

struct HistoryMessageView: View {
    @Environment(\.theme) private var theme
    let entry: ConversationEntry
    let agent: AgentKind
    @State private var expanded = false
    @State private var toolFull = false

    private static let previewLimit = 2000
    private static let toolPreviewLimit = 4000
    private static let chunkBytes = 2400

    private var isLarge: Bool {
        entry.content.utf8.count > Self.previewLimit
    }

    private var isToolLarge: Bool {
        entry.content.utf8.count > Self.toolPreviewLimit
    }

    private var isTool: Bool {
        entry.toolName != nil
    }

    private var isUser: Bool {
        entry.role == "user"
    }

    var body: some View {
        if isTool {
            tool
        } else if isUser {
            HStack {
                Spacer(minLength: 60)
                text.padding(.horizontal, 13).padding(.vertical, 9)
                    .background {
                        UnevenRoundedRectangle(
                            topLeadingRadius: 16, bottomLeadingRadius: 16, bottomTrailingRadius: 6, topTrailingRadius: 16, style: .continuous,
                        )
                        .fill(theme.colors.accentSoft)
                    }
            }
        } else {
            HStack(alignment: .top, spacing: 10) {
                AgentMark(kind: agent, size: 24)
                text.frame(maxWidth: .infinity, alignment: .leading).padding(.top, 3)
            }
        }
    }

    private var text: some View {
        VStack(alignment: .leading, spacing: 6) {
            if expanded, isLarge {
                let chunks = Self.chunks(of: entry.content)
                let body = LazyVStack(alignment: .leading, spacing: 2) {
                    ForEach(chunks.indices, id: \.self) { index in
                        Text(verbatim: chunks[index])
                            .appTextStyle(.body).lineSpacing(3).foregroundStyle(theme.colors.ink).textSelection(.enabled)
                    }
                }
                if chunks.count > 3 {
                    SteadyScrollView {
                        body.frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(maxHeight: 520)
                } else {
                    body
                }
            } else {
                Text(isLarge ? Self.prefix(entry.content, maxBytes: Self.previewLimit) + "…" : entry.content)
                    .appTextStyle(.body).lineSpacing(3).foregroundStyle(theme.colors.ink).textSelection(.enabled)
            }
            if isLarge {
                Button(expanded ? "Show less" : "Show all") { expanded.toggle() }.buttonStyle(.kodosi(.ghost, size: .small))
            }
        }
    }

    private var tool: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button { withAnimation(theme.motion.spring) { expanded.toggle() } } label: {
                HStack(spacing: 6) {
                    Image(icon: .tools).font(scaled: 9, weight: .semibold)
                    Text(entry.toolName ?? String(localized: "Tool")).lineLimit(1)
                    Image(icon: .disclosure).font(scaled: 7, weight: .bold).rotationEffect(.degrees(expanded ? 90 : 0))
                }
                .appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                .padding(.horizontal, 9).frame(height: 22).background(theme.colors.ink.opacity(0.07), in: Capsule())
            }
            .buttonStyle(.plain)
            if expanded {
                VStack(alignment: .leading, spacing: 6) {
                    if toolFull, isToolLarge {
                        let chunks = Self.chunks(of: entry.content)
                        SteadyScrollView {
                            LazyVStack(alignment: .leading, spacing: 2) {
                                ForEach(chunks.indices, id: \.self) { index in
                                    Text(verbatim: chunks[index])
                                        .appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted).textSelection(.enabled)
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(maxHeight: 420)
                    } else {
                        Text(isToolLarge ? Self.prefix(entry.content, maxBytes: Self.toolPreviewLimit) + "…" : entry.content)
                            .appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted).textSelection(.enabled)
                    }
                    if isToolLarge {
                        Button(toolFull ? "Show less" : "Show all") { toolFull.toggle() }
                            .buttonStyle(.kodosi(.ghost, size: .small))
                    }
                }
                .padding(10).frame(maxWidth: .infinity, alignment: .leading).well(Radius.md)
                .transition(AnyTransition.unfold)
            }
        }
        .padding(.leading, 34)
    }

    private static func prefix(_ text: String, maxBytes: Int) -> String {
        var index = text.startIndex
        var bytes = 0
        while index < text.endIndex {
            let char = text[index]
            if bytes + char.utf8.count > maxBytes {
                break
            }
            bytes += char.utf8.count
            index = text.index(after: index)
        }
        return String(text[..<index])
    }

    private static func chunks(of text: String) -> [String] {
        var result: [String] = []
        var chunkStart = text.startIndex
        var cursor = text.startIndex
        var lines = 0
        var bytes = 0
        while cursor < text.endIndex {
            let next = text.index(after: cursor)
            let char = text[cursor]
            bytes += char.utf8.count
            if char == "\n" {
                lines += 1
                if lines >= 40 || bytes >= chunkBytes {
                    result.append(String(text[chunkStart ..< cursor]))
                    chunkStart = next
                    lines = 0
                    bytes = 0
                }
            } else if bytes >= chunkBytes {
                result.append(String(text[chunkStart ..< next]))
                chunkStart = next
                lines = 0
                bytes = 0
            }
            cursor = next
        }
        if chunkStart < text.endIndex {
            result.append(String(text[chunkStart...]))
        }
        return result
    }
}
