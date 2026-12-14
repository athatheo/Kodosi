import KodosiBridge
import SwiftUI

public struct ProjectMessageText: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatFindQuery) private var query
    let text: String
    let targets: [ProjectMention]
    @State private var expanded = false

    private static let maxInlineBytes = 1800
    private static let maxInlineLines = 24
    private static let previewLines = 16
    private static let previewBytes = 1400
    private static let plainThresholdBytes = 8192

    public init(text: String, targets: [ProjectMention]) {
        self.text = text
        self.targets = targets
    }

    @MainActor
    public static func plain(_ text: String) -> String {
        if text.utf8.count > plainThresholdBytes {
            return text
        }
        return PersonWords.runs(of: text).plain
    }

    public var body: some View {
        if Self.isLong(text) {
            longBody
                .onChange(of: query, initial: true) { _, query in
                    if let query, text.localizedCaseInsensitiveContains(query) {
                        expanded = true
                    }
                }
        } else {
            inlineBody(text)
        }
    }

    private var longBody: some View {
        VStack(alignment: .leading, spacing: 6) {
            if expanded {
                let chunks = TextChunks.split(text)
                if chunks.count > 3 {
                    MessageChunks(chunks: chunks, content: inlineBody)
                        .frame(height: 520)
                } else {
                    inlineBody(text).fixedSize(horizontal: false, vertical: true)
                }
            } else {
                inlineBody(Self.preview(of: text))
            }
            Button {
                withTransaction(\.disablesAnimations, true) { expanded.toggle() }
            } label: {
                Text(expanded ? "Show less" : "Show more", bundle: .module)
            }
            .buttonStyle(.kodosi(.ghost, size: .small))
            .accessibilityIdentifier(expanded ? "message.showLess" : "message.showMore")
        }
    }

    @ContentBuilder
    private func inlineBody(_ segment: String) -> some View {
        if text.utf8.count > Self.plainThresholdBytes {
            ChatFindText(words: AttributedString(segment))
        } else {
            let named = ProjectMentions.Named(targets)
            let runs = PersonWords.runs(of: segment, names: named.names)
            let code = theme.colors.ink.opacity(0.08)
            if runs.allSatisfy({ named.target(of: $0) == nil }) {
                ChatFindText(words: runs.marked(code: code))
            } else {
                words(runs, named: named, code: code).textRenderer(MentionRenderer())
            }
        }
    }

    private static func isLong(_ text: String) -> Bool {
        TextChunks.exceeds(text, lines: maxInlineLines, bytes: maxInlineBytes)
    }

    private static func preview(of text: String) -> String {
        var index = text.startIndex
        var lines = 0
        var bytes = 0
        while index < text.endIndex {
            let next = text.index(after: index)
            let char = text[index]
            bytes += char.utf8.count
            if char == "\n" {
                lines += 1
                if lines >= previewLines {
                    break
                }
            }
            if bytes >= previewBytes {
                break
            }
            index = next
        }
        let head = text[..<index].trimmingCharacters(in: .newlines)
        return head.isEmpty ? "…" : "\(head)\n…"
    }

    private func words(_ runs: [ProseRun], named: ProjectMentions.Named, code: Color) -> Text {
        var parts: [Text] = []
        var words: [ProseRun] = []
        for run in runs {
            guard let target = named.target(of: run) else {
                words.append(run)
                continue
            }
            parts.append(Text(words.marked(code: code)))
            parts.append(chip(run.text, target))
            words = []
        }
        parts.append(Text(words.marked(code: code)))
        return joined(parts[...])
    }

    private func joined(_ parts: ArraySlice<Text>) -> Text {
        guard parts.count > 1 else { return parts.first ?? Text(verbatim: "") }
        let middle = parts.startIndex + parts.count / 2
        return Text("\(joined(parts[..<middle]))\(joined(parts[middle...]))")
    }

    private func chip(_ words: String, _ target: ProjectMention) -> Text {
        let color = color(target)
        var label = AttributedString(words)
        label.swiftUI.foregroundColor = color
        #if os(iOS)
            label.swiftUI.font = .system(.body, weight: .semibold)
        #else
            label.swiftUI.font = .system(size: theme.scaled(13), weight: .semibold)
        #endif
        if let link = target.link {
            label.link = link
        }
        return Text(label).customAttribute(MentionChip(color: color))
    }

    private func color(_ target: ProjectMention) -> Color {
        switch target.kind {
        case let .person(isSelf):
            isSelf ? theme.colors.accentStrong : PersonTint.color(for: target.id).mix(with: theme.colors.ink, by: 0.25)
        case let .terminal(kind):
            kind.isAgent ? kind.tint.mix(with: theme.colors.ink, by: 0.2) : theme.colors.accentStrong
        }
    }
}

private struct MessageChunks<Content: View>: View {
    @Environment(\.chatFindQuery) private var query
    @State private var position = ScrollPosition(idType: Int.self)
    let chunks: [String]
    @ContentBuilder let content: (String) -> Content

    var body: some View {
        let match = query.flatMap { query in chunks.firstIndex { $0.localizedCaseInsensitiveContains(query) } }
        let findToken = match.map { "\($0):\(query ?? "")" }
        SteadyScrollView {
            LazyVStack(alignment: .leading, spacing: 2) {
                ForEach(chunks.indices, id: \.self) { index in
                    content(chunks[index]).environment(\.chatFindQuery, index == match ? query : nil)
                }
            }
            .scrollTargetLayout()
            .frame(maxWidth: .infinity, alignment: .leading)
            .scrollToChatLine($position, token: findToken)
        }
        .scrollPosition($position)
        .preference(key: ChatFindLine.self, value: nil)
        .onChange(of: match, initial: true) { _, index in
            if let index { position.scrollTo(id: index, anchor: .center) }
        }
    }
}

@MainActor
enum PersonWords {
    private struct Words: Hashable {
        let text: String
        let names: [[String]]
    }

    private struct Kept {
        let runs: [ProseRun]
        let cost: Int
    }

    private static let room = 1 << 21
    private static let run = 64
    private static var read: [Words: Kept] = [:]
    private static var order: [Words] = []
    private static var spent = 0

    static func runs(of text: String, names: [[String]] = []) -> [ProseRun] {
        let words = Words(text: text, names: names)
        if let kept = read[words] {
            return kept.runs
        }
        let runs = ProseRun.runs(of: text, names: names)
        let cost = names.joined().reduce(text.utf16.count) { $0 + $1.utf16.count } + run * runs.count
        guard cost <= room else {
            return runs
        }
        var dropped = 0
        while spent + cost > room {
            spent -= read.removeValue(forKey: order[dropped])?.cost ?? 0
            dropped += 1
        }
        order.removeFirst(dropped)
        read[words] = Kept(runs: runs, cost: cost)
        order.append(words)
        spent += cost
        return runs
    }
}

private struct MentionChip: TextAttribute {
    let color: Color
}

private struct MentionRenderer: TextRenderer {
    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        for line in layout {
            for run in line {
                if let chip = run[MentionChip.self] {
                    let rect = run.typographicBounds.rect.insetBy(dx: -3, dy: 0)
                    context.fill(
                        RoundedRectangle(cornerRadius: 5, style: .continuous).path(in: rect),
                        with: .color(chip.color.opacity(0.18)),
                    )
                }
                context.draw(run)
            }
        }
    }
}

enum TextChunks {
    static let maxChunkLines = 40
    static let maxChunkBytes = 2400

    static func exceeds(_ text: String, lines maxLines: Int, bytes maxBytes: Int) -> Bool {
        if text.utf8.count > maxBytes {
            return true
        }
        var lines = 1
        for byte in text.utf8 where byte == 0x0A {
            lines += 1
            if lines > maxLines {
                return true
            }
        }
        return false
    }

    static func cappedHead(_ text: String, maxBytes: Int) -> (text: String, truncated: Bool) {
        guard text.utf8.count > maxBytes else { return (text, false) }
        var index = text.startIndex
        var bytes = 0
        while index < text.endIndex {
            let next = text.index(after: index)
            bytes += text[index].utf8.count
            if bytes >= maxBytes {
                break
            }
            index = next
        }
        return (String(text[..<index]), true)
    }

    static func cappedTail(_ text: String, maxBytes: Int) -> (text: String, truncated: Bool) {
        guard text.utf8.count > maxBytes else { return (text, false) }
        var index = text.endIndex
        var bytes = 0
        while index > text.startIndex {
            let prev = text.index(before: index)
            bytes += text[prev].utf8.count
            if bytes >= maxBytes {
                break
            }
            index = prev
        }
        if let newline = text[index...].firstIndex(of: "\n"), text.distance(from: index, to: newline) < 200 {
            let after = text.index(after: newline)
            if after < text.endIndex {
                index = after
            }
        }
        return (String(text[index...]), true)
    }

    static func split(_ text: String, chunkLines: Int = maxChunkLines, chunkBytes: Int = maxChunkBytes) -> [String] {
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
                if lines >= chunkLines || bytes >= chunkBytes {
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
