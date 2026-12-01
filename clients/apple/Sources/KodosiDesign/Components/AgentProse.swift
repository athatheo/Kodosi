import KodosiBridge
import KodosiLinks
import SwiftUI

struct AgentProse: View {
    @Environment(\.theme) private var theme
    @Environment(\.proseFolder) private var folder
    @Environment(\.proseShown) private var shown
    let text: String
    let live: Bool
    @State private var reading = ProseReading()

    var body: some View {
        let words = ProseReading.Words(text: text, folder: folder, shown: shown)
        let blocks = reading.blocks(of: words)
        LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(blocks.indices, id: \.self) { index in
                ProseRow(
                    block: blocks[index], before: index > 0 ? blocks[index - 1] : nil,
                    live: live && index == blocks.count - 1,
                )
            }
            // A table or code that the agent still writes has no words for the cursor to follow.
            if live, let last = blocks.last, !last.holdsCursor {
                CursorBlock(width: 6, height: 14, blink: .typing).padding(.top, 8).transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: live)
        .task(id: words) { await reading.read(words) }
    }
}

/// An agent's words in a few lines of small text, as the runtime reads them, such as what a helper
/// said.
struct AgentLines: View {
    @Environment(\.theme) private var theme
    @Environment(\.proseFolder) private var folder
    @Environment(\.proseShown) private var shown
    let text: String
    @State private var reading = ProseReading()

    var body: some View {
        let words = ProseReading.Words(text: text, folder: folder, shown: shown)
        Text(reading.blocks(of: words).lines(code: theme.colors.ink.opacity(0.08)))
            .tint(theme.colors.accentStrong)
            .task(id: words) { await reading.read(words) }
    }
}

/// The blocks of the words that a view shows, read once and not each time that the view draws.
/// Long words that change, as an answer that streams, read again off the main thread, and the
/// blocks of their last reading show meanwhile.
@MainActor @Observable
final class ProseReading {
    struct Words: Equatable, Sendable {
        let text: String
        let folder: String?
        let shown: [String]
    }

    private static let long = 4096

    @ObservationIgnored private var last: (words: Words, blocks: [ProseBlock])?
    private var readings = 0

    func blocks(of words: Words) -> [ProseBlock] {
        _ = readings
        if let last, last.words == words || words.text.utf8.count > Self.long {
            return last.blocks
        }
        let blocks = Self.blocksOf(words)
        last = (words, blocks)
        return blocks
    }

    func read(_ words: Words) async {
        guard last?.words != words else { return }
        let blocks = await Task.detached(priority: .userInitiated) { Self.blocksOf(words) }.value
        guard !Task.isCancelled else { return }
        last = (words, blocks)
        readings += 1
    }

    private nonisolated static func blocksOf(_ words: Words) -> [ProseBlock] {
        ProseBlock.blocks(of: words.text, folder: words.folder, shown: words.shown)
    }
}

extension [ProseBlock] {
    /// The words of the blocks as the lines of one text, each item of a list with its sign.
    func lines(code: Color) -> AttributedString {
        var lines = AttributedString()
        for block in self {
            var line: AttributedString
            switch block.body {
            case let .text(runs), let .heading(_, runs): line = runs.marked(code: code)
            case let .code(_, text):
                line = AttributedString(text)
                line.inlinePresentationIntent = .code
            case let .table(table):
                line = AttributedString(([table.header] + table.rows).map { $0.map(\.plain).joined(separator: ", ") }
                    .joined(separator: "\n"))
            case .rule: continue
            }
            guard !line.characters.isEmpty else { continue }
            switch block.mark {
            case .bullet, .todo: line.insert(AttributedString("• "), at: line.startIndex)
            case let .number(number): line.insert(AttributedString("\(number). "), at: line.startIndex)
            case .done: line.insert(AttributedString("✓ "), at: line.startIndex)
            case nil: break
            }
            if !lines.characters.isEmpty {
                lines.append(AttributedString("\n"))
            }
            lines.append(line)
        }
        return lines
    }

    /// The words as a voice reads them, without the signs of their Markdown.
    var spoken: String {
        map { block in
            switch block.body {
            case let .text(runs), let .heading(_, runs): runs.plain
            case let .code(_, text): text
            case let .table(table):
                ([table.header] + table.rows).map { $0.map(\.plain).joined(separator: ", ") }.joined(separator: "\n")
            case .rule: ""
            }
        }
        .filter { !$0.isEmpty }.joined(separator: "\n\n")
    }
}

extension ProseRun {
    /// A path names a file of the session's computer. A path from its home stays as written, as only
    /// the runtime knows the home of the session's computer.
    var target: URL? {
        if let link {
            return URL(string: link)
        }
        return file.map { URL(fromHome: $0) ?? URL(filePath: $0) }
    }
}

extension [ProseRun] {
    /// Inline code stands out as it does in the agent's terminal.
    func marked(code: Color) -> AttributedString {
        var marked = AttributedString()
        for run in self {
            var part = AttributedString(run.text)
            var intent: InlinePresentationIntent = []
            if run.strong {
                intent.insert(.stronglyEmphasized)
            }
            if run.emphasis {
                intent.insert(.emphasized)
            }
            if run.struck {
                intent.insert(.strikethrough)
            }
            if run.code {
                intent.insert(.code)
                part.backgroundColor = code
            }
            if !intent.isEmpty {
                part.inlinePresentationIntent = intent
            }
            part.link = run.target
            marked.append(part)
        }
        return marked
    }
}

private enum ProseSpace {
    static let quote: CGFloat = 14

    /// A heading starts a part, the items of a list stay together, and other blocks stand apart.
    static func above(_ block: ProseBlock, after before: ProseBlock?) -> CGFloat {
        guard let before else { return 0 }
        if case let .heading(level, _) = block.body {
            return level < 3 ? 18 : 14
        }
        if case .heading = before.body {
            return 6
        }
        return block.continues(before) ? 5 : 10
    }
}

private extension ProseBlock {
    var holdsCursor: Bool {
        if case .text = body {
            return true
        }
        return false
    }

    /// A list of numbers that follows a list of bullets is another list.
    func continues(_ before: ProseBlock) -> Bool {
        guard let list = lists.first, let listBefore = before.lists.first else { return false }
        return (list > 0) == (listBefore > 0)
    }
}

private struct ProseRow: View {
    @Environment(\.theme) private var theme
    let block: ProseBlock
    let before: ProseBlock?
    let live: Bool

    var body: some View {
        let above = ProseSpace.above(block, after: before)
        HStack(alignment: words ? .firstTextBaseline : .top, spacing: 0) {
            ForEach(block.lists.indices, id: \.self) { level in
                ProseMark(
                    mark: level == block.lists.count - 1 ? block.mark : nil, digits: block.lists[level], level: level,
                )
            }
            content.frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.leading, CGFloat(block.quote) * ProseSpace.quote)
        .padding(.top, above)
        .overlay(alignment: .topLeading) {
            HStack(spacing: ProseSpace.quote - 2) {
                ForEach(0 ..< block.quote, id: \.self) { level in
                    // The bar of a quote goes on through the space between its blocks.
                    Capsule().fill(theme.colors.hairline).frame(width: 2)
                        .padding(.top, (before?.quote ?? 0) > level ? 0 : above)
                }
            }
            .accessibilityHidden(true)
        }
    }

    private var words: Bool {
        switch block.body {
        case .text, .heading: true
        case .code, .table, .rule: false
        }
    }

    @ContentBuilder
    private var content: some View {
        let code = theme.colors.ink.opacity(0.08)
        switch block.body {
        case let .text(runs):
            HStack(alignment: .lastTextBaseline, spacing: 3) {
                Text(runs.marked(code: code))
                    .appTextStyle(.body).lineSpacing(3)
                    .foregroundStyle(block.quote > 0 ? theme.colors.inkMuted : theme.colors.ink)
                    .messageTextSelection().tint(theme.colors.accentStrong)
                if live {
                    CursorBlock(width: 6, height: 14, blink: .typing).transition(.opacity)
                }
            }
        case let .heading(level, runs):
            Text(runs.marked(code: code))
                .proseHeading(level).foregroundStyle(theme.colors.ink)
                .messageTextSelection().tint(theme.colors.accentStrong)
                .accessibilityAddTraits(.isHeader)
        case let .code(language, text):
            ProseCode(language: language, text: text)
        case let .table(table):
            ProseTableView(table: table)
        case .rule:
            Rectangle().fill(theme.colors.hairline).frame(height: 1).padding(.vertical, 4).accessibilityHidden(true)
        }
    }
}

private extension View {
    @ContentBuilder
    func proseHeading(_ level: Int) -> some View {
        switch level {
        case 1: font(mac: 17, ios: .title2, weight: .semibold).tracking(-0.3)
        case 2: font(mac: 15, ios: .title3, weight: .semibold).tracking(-0.2)
        default: font(mac: 13, ios: .headline, weight: .semibold)
        }
    }
}

/// The sign of an item, in a column as wide as the longest number of its list, so that the words
/// of every item start at one line.
private struct ProseMark: View {
    @Environment(\.theme) private var theme
    let mark: ProseBlock.Mark?
    let digits: Int
    let level: Int

    var body: some View {
        Text(verbatim: String(repeating: "0", count: max(digits, 1)) + ".")
            .appTextStyle(.body).monospacedDigit().hidden()
            .overlay(alignment: .trailing) { sign.fixedSize() }
            .padding(.trailing, 6)
    }

    @ContentBuilder
    private var sign: some View {
        switch mark {
        case .bullet:
            Text(verbatim: level.isMultiple(of: 2) ? "•" : "◦").appTextStyle(.body).foregroundStyle(theme.colors.inkFaint)
                .accessibilityHidden(true)
        case let .number(number):
            Text(verbatim: "\(number).").appTextStyle(.body).monospacedDigit().foregroundStyle(theme.colors.inkMuted)
        case .done:
            Image(icon: .checked.fill).font(mac: 12, ios: .subheadline, weight: .medium)
                .foregroundStyle(theme.colors.inkMuted)
                .accessibilityLabel(Text("Completed", bundle: .module))
        case .todo:
            Image(icon: .checkbox).font(mac: 12, ios: .subheadline, weight: .medium)
                .foregroundStyle(theme.colors.inkFaint)
                .accessibilityLabel(Text("Not completed", bundle: .module))
        case nil:
            EmptyView()
        }
    }
}

private struct ProseCode: View {
    @Environment(\.theme) private var theme
    let language: String
    let text: String

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Text(verbatim: language).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
                Spacer(minLength: 0)
                CopyKey(text: text, identifier: "chat.code.copy", size: 22)
            }
            .padding(.leading, 10).padding(.trailing, 4).controlHeight(28, holdsWords: false)
            Rectangle().fill(theme.colors.hairline.opacity(theme.isDark ? 0.35 : 0.45)).frame(height: 0.5)
                .accessibilityHidden(true)
            SteadyScrollView(.horizontal) {
                Text(verbatim: text).appTextStyle(.monoCaption).lineSpacing(2).foregroundStyle(theme.colors.ink)
                    .messageTextSelection().fixedSize().padding(.horizontal, 10).padding(.vertical, 9)
            }
            .scrollIndicators(.never)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .well(Radius.md)
    }
}

private struct ProseTableView: View {
    @Environment(\.theme) private var theme
    let table: ProseTable
    /// The width that the table has in the message.
    @State private var room: CGFloat = 0

    var body: some View {
        let rows = [table.header] + table.rows
        let frame = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        SteadyScrollView(.horizontal) {
            ProseTableLayout(columns: table.sides.count, room: room) {
                Rectangle().fill(theme.colors.band)
                ForEach(rows.indices.dropFirst(), id: \.self) { _ in
                    Rectangle().fill(theme.colors.hairline.opacity(theme.isDark ? 0.5 : 0.7))
                }
                ForEach(rows.indices, id: \.self) { row in
                    ForEach(table.sides.indices, id: \.self) { column in
                        cell(rows[row][column], side: table.sides[column], title: row == 0)
                    }
                }
            }
            .background(theme.colors.surface)
            .clipShape(frame)
            .overlay { frame.strokeBorder(theme.colors.hairline, lineWidth: 0.5) }
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { room = $0 }
    }

    private func cell(_ runs: [ProseRun], side: ProseTable.Side, title: Bool) -> some View {
        let alignment: Alignment = switch side {
        case .start: .leading
        case .center: .center
        case .end: .trailing
        }
        return Text(runs.marked(code: theme.colors.ink.opacity(0.08)))
            .font(mac: 13, ios: .subheadline, weight: title ? .semibold : .regular).lineSpacing(2)
            .foregroundStyle(theme.colors.ink).messageTextSelection().tint(theme.colors.accentStrong)
            .multilineTextAlignment(side == .end ? .trailing : side == .center ? .center : .leading)
            .frame(maxWidth: .infinity, alignment: alignment)
            .padding(.horizontal, 10).padding(.vertical, 6)
    }
}

/// Gives each column the width of its widest cell while the table fits in the message. A wider
/// table first wraps the words of its wide columns, and scrolls sideways only when its columns
/// would get too narrow to read. Its views are the band of the titles, a line for each later row,
/// and then the cells row by row.
private struct ProseTableLayout: Layout {
    private static let widest: CGFloat = 420
    private static let narrowest: CGFloat = 96
    private static let scrolled: CGFloat = 240

    let columns: Int
    let room: CGFloat

    private struct Frames {
        var widths: [CGFloat] = []
        var heights: [CGFloat] = []
    }

    func sizeThatFits(proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let frames = frames(subviews)
        return CGSize(width: frames.widths.reduce(0, +), height: frames.heights.reduce(0, +))
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let frames = frames(subviews)
        let cells = cells(subviews)
        let width = frames.widths.reduce(0, +)
        var marks = subviews.prefix(subviews.count - cells.count)
        var y = bounds.minY
        for (row, height) in frames.heights.enumerated() {
            // The band is as high as the row of titles, and each later row has a line above it.
            marks.popFirst()?.place(
                at: CGPoint(x: bounds.minX, y: y), proposal: ProposedViewSize(width: width, height: row == 0 ? height : 0.5),
            )
            var x = bounds.minX
            for column in 0 ..< columns {
                cells[cells.startIndex + row * columns + column].place(
                    at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: frames.widths[column], height: height),
                )
                x += frames.widths[column]
            }
            y += height
        }
    }

    private func cells(_ subviews: Subviews) -> Subviews.SubSequence {
        subviews.suffix(subviews.count / (columns + 1) * columns)
    }

    private func frames(_ subviews: Subviews) -> Frames {
        let cells = cells(subviews)
        guard columns > 0, !cells.isEmpty else { return Frames() }
        let rows = cells.count / columns
        func cell(_ row: Int, _ column: Int) -> LayoutSubview {
            cells[cells.startIndex + row * columns + column]
        }
        let ideal = (0 ..< columns).map { column in
            min(Self.widest, (0 ..< rows).map { cell($0, column).sizeThatFits(.unspecified).width }.max() ?? 0)
        }
        let widths = Self.widths(ideal, room: room)
        let heights = (0 ..< rows).map { row in
            (0 ..< columns).map { column in
                cell(row, column).sizeThatFits(ProposedViewSize(width: widths[column], height: nil)).height
            }
            .max() ?? 0
        }
        return Frames(widths: widths, heights: heights)
    }

    private static func widths(_ ideal: [CGFloat], room: CGFloat) -> [CGFloat] {
        guard room > 0, ideal.reduce(0, +) > room else { return ideal }
        var widths = ideal
        var left = room
        var waiting = ideal.count
        // The narrow columns keep their width, and the wide ones share what is left.
        for column in ideal.indices.sorted(by: { ideal[$0] < ideal[$1] }) {
            widths[column] = min(ideal[column], (left / CGFloat(waiting)).rounded(.down))
            left -= widths[column]
            waiting -= 1
        }
        let reads = zip(widths, ideal).allSatisfy { $0 >= min($1, narrowest) }
        return reads ? widths : ideal.map { min($0, scrolled) }
    }
}
