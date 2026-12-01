import KodosiBridge
import SwiftUI

/// A person's words as the runtime reads them for every app, with each person and session that
/// they mention as a chip in its tint.
public struct ProjectMessageText: View {
    @Environment(\.theme) private var theme
    let text: String
    let targets: [ProjectMention]

    public init(text: String, targets: [ProjectMention]) {
        self.text = text
        self.targets = targets
    }

    /// The words of a person's message without the signs of their Markdown, as a preview of the
    /// message shows them.
    @MainActor
    public static func plain(_ text: String) -> String {
        PersonWords.runs(of: text).plain
    }

    public var body: some View {
        let named = ProjectMentions.Named(targets)
        let runs = PersonWords.runs(of: text, names: named.names)
        let code = theme.colors.ink.opacity(0.08)
        if runs.allSatisfy({ named.target(of: $0) == nil }) {
            Text(runs.marked(code: code))
        } else {
            words(runs, named: named, code: code).textRenderer(MentionRenderer())
        }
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

    /// Joins the parts in halves, so that words with many mentions nest a few texts deep.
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

/// The runs of the words that people write, read once for each text and the names that it can
/// mention, and not each time that a view draws them. As in every app, the readings that it keeps
/// cost at most `room`: a reading costs the length of its text and names and `run` for each run,
/// which also bounds the memory of hostile words that read as many runs.
@MainActor
enum PersonWords {
    private struct Words: Hashable {
        let text: String
        let names: [String]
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

    static func runs(of text: String, names: [String] = []) -> [ProseRun] {
        let words = Words(text: text, names: names)
        if let kept = read[words] {
            return kept.runs
        }
        let runs = ProseRun.runs(of: text, names: names)
        let cost = names.reduce(text.utf16.count) { $0 + $1.utf16.count } + run * runs.count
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
