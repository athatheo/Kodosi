import KodosiBridge
import KodosiLinks
import SwiftUI

struct AgentProse: View {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    @Environment(\.proseFolder) private var folder
    @Environment(\.proseShown) private var shown
    @Environment(\.measuresProseBlocks) private var measuresBlocks
    let text: String
    let live: Bool
    var writing: ChatWriting?
    @State private var reading = ProseReading()

    var body: some View {
        let words = ProseReading.Words(text: text, folder: folder, shown: shown)
        let written = live ? writing : nil
        let blocks = if let written {
            reading.written.rows(of: written, folder: folder, shown: shown)
        } else {
            reading.blocks(of: words, cacheable: !live)
        }
        let rows = Group {
            ProseRows(blocks: blocks, live: live, ink: written == nil ? nil : reading.written)
            if live, let last = blocks.last, !last.holdsCursor {
                CursorBlock(width: 6, height: 14, blink: .typing).padding(.top, 8).transition(.opacity)
            }
        }
        Group {
            if measuresBlocks {
                VStack(alignment: .leading, spacing: 0) { rows }
            } else {
                LazyVStack(alignment: .leading, spacing: 0) { rows }
            }
        }
        .animation(theme.motion.fade, value: live)
        .onChange(of: written == nil ? nil : onScreen, initial: true) { _, visible in
            if let visible {
                reading.written.setVisible(visible)
            }
        }
        .onChange(of: words, initial: true) { _, next in
            if written == nil {
                reading.read(next, cacheable: !live)
            }
        }
        .onChange(of: written == nil) { _, done in
            if done {
                reading.written.stop()
                reading.read(words, cacheable: !live)
            }
        }
        .onChange(of: live) { _, nowLive in
            if !nowLive {
                reading.read(words, cacheable: true)
            }
        }
        .onAppear {
            if let written {
                reading.written.resume(of: written, folder: folder, shown: shown)
            } else {
                reading.read(words, cacheable: !live)
            }
        }
        .onDisappear { reading.stop() }
    }
}

struct AgentLines: View {
    @Environment(\.theme) private var theme
    @Environment(\.proseFolder) private var folder
    @Environment(\.proseShown) private var shown
    let text: String
    @State private var reading = ProseReading()

    var body: some View {
        let words = ProseReading.Words(text: text, folder: folder, shown: shown)
        Text(reading.blocks(of: words, cacheable: false).lines(code: theme.colors.ink.opacity(0.08)))
            .tint(theme.colors.accentStrong)
            .onChange(of: words, initial: true) { _, next in reading.read(next, cacheable: false) }
            .onAppear { reading.read(words, cacheable: false) }
            .onDisappear { reading.stop() }
    }
}

struct LiveLines: View {
    @Environment(\.onScreen) private var onScreen
    @Environment(\.proseFolder) private var folder
    @Environment(\.proseShown) private var shown
    let writing: ChatWriting
    @State private var reading = LiveReading()

    var body: some View {
        let _ = reading.rows(of: writing, folder: folder, shown: shown)
        LiveText(reading: reading, part: .lines, look: .thought)
            .onChange(of: onScreen, initial: true) { _, visible in reading.setVisible(visible) }
            .onAppear { reading.resume(of: writing, folder: folder, shown: shown) }
            .onDisappear { reading.stop() }
    }
}

@MainActor @Observable
final class ProseReading {
    struct Words: Hashable, Sendable {
        let text: String
        let folder: String?
        let shown: [String]
    }

    private static let long = 16384
    private static let cacheLimit = 64
    private static var cache: [Words: [ProseBlock]] = [:]
    private static var order: [Words] = []

    @ObservationIgnored private var live: LiveReading?
    @ObservationIgnored private var last: (words: Words, blocks: [ProseBlock])?
    @ObservationIgnored private var pending: (words: Words, cacheable: Bool)?
    @ObservationIgnored private var worker: Task<Void, Never>?
    @ObservationIgnored private var generation = 0
    private var readings = 0

    func blocks(of words: Words, cacheable: Bool) -> [ProseBlock] {
        _ = readings
        if let last, last.words == words {
            return last.blocks
        }
        if let cached = Self.cached(words) {
            last = (words, cached)
            return cached
        }
        if let last, words.text.utf8.count > Self.long {
            return last.blocks
        }
        let blocks = Self.blocksOf(words)
        last = (words, blocks)
        if cacheable {
            Self.remember(words, blocks: blocks)
        }
        return blocks
    }

    func read(_ words: Words, cacheable: Bool) {
        if last?.words == words {
            pending = nil
            if cacheable, let blocks = last?.blocks {
                Self.remember(words, blocks: blocks)
            }
            return
        }
        if let cached = Self.cached(words) {
            pending = nil
            last = (words, cached)
            readings += 1
            return
        }
        pending = (words, cacheable)
        guard worker == nil else { return }
        let mine = generation
        worker = Task(priority: .userInitiated) { [weak self] in
            await self?.drain(mine)
        }
    }

    var written: LiveReading {
        if let live {
            return live
        }
        let made = LiveReading()
        live = made
        return made
    }

    func stop() {
        generation &+= 1
        pending = nil
        worker?.cancel()
        worker = nil
        live?.stop()
    }

    private func drain(_ mine: Int) async {
        defer {
            if generation == mine {
                worker = nil
            }
        }
        while generation == mine, let next = pending {
            pending = nil
            let blocks = await Self.parseOffMain(next.words)
            guard generation == mine else { return }
            last = (next.words, blocks)
            if next.cacheable {
                Self.remember(next.words, blocks: blocks)
            }
            readings += 1
        }
    }

    private static func cached(_ words: Words) -> [ProseBlock]? {
        guard let blocks = cache[words] else { return nil }
        if order.last != words, let index = order.firstIndex(of: words) {
            order.remove(at: index)
            order.append(words)
        }
        return blocks
    }

    private static func remember(_ words: Words, blocks: [ProseBlock]) {
        if cache.updateValue(blocks, forKey: words) == nil {
            order.append(words)
            if order.count > cacheLimit {
                cache.removeValue(forKey: order.removeFirst())
            }
        }
    }

    @concurrent
    private static func parseOffMain(_ words: Words) async -> [ProseBlock] {
        blocksOf(words)
    }

    private nonisolated static func blocksOf(_ words: Words) -> [ProseBlock] {
        ProseBlock.blocks(of: words.text, folder: words.folder, shown: words.shown)
    }
}

extension [ProseBlock] {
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
    var target: URL? {
        if let link {
            return URL(string: link)
        }
        return file.map { URL(fromHome: $0) ?? URL(filePath: $0) }
    }
}

extension [ProseRun] {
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

enum ProseSpace {
    static let quote: CGFloat = 14
    static let markGap: CGFloat = 6

    static func markSample(_ digits: Int) -> String {
        String(repeating: "0", count: max(digits, 1)) + "."
    }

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

extension ProseBlock {
    func listIndent(continuing: Bool = false) -> String {
        let levels = continuing || mark == nil ? lists.count : max(0, lists.count - 1)
        return String(repeating: "    ", count: levels)
    }

    var textRuns: [ProseRun]? {
        switch body {
        case let .text(runs), let .heading(_, runs): runs
        case .code, .table, .rule: nil
        }
    }
}

extension ProseBlock.Mark {
    func label(at level: Int) -> String {
        switch self {
        case .bullet: level.isMultiple(of: 2) ? "•" : "◦"
        case let .number(number): "\(number)."
        case .done: "☑"
        case .todo: "☐"
        }
    }
}

private extension ProseBlock {
    var holdsCursor: Bool {
        if case .text = body {
            return true
        }
        return false
    }

    func continues(_ before: ProseBlock) -> Bool {
        guard let list = lists.first, let listBefore = before.lists.first else { return false }
        return (list > 0) == (listBefore > 0)
    }
}

struct ProseRows: View {
    let blocks: [ProseBlock]
    let live: Bool
    let ink: LiveReading?
    #if os(macOS)
        @Environment(\.theme) private var theme
    #endif

    var body: some View {
        #if os(macOS)
            let passages = live ? blocks.indices.map { blocks[$0 ... $0] } : blocks.passages
            ForEach(passages, id: \.startIndex) { passage in
                let index = passage.startIndex
                if !live, blocks[index].textRuns != nil {
                    ProsePassage(blocks: passage, theme: theme)
                        .equatable()
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .modifier(ProseIndent(block: blocks[index], before: before(index)))
                        .accessibilityRepresentation {
                            VStack(alignment: .leading, spacing: 0) {
                                ForEach(passage.indices, id: \.self) { row(at: $0) }
                            }
                        }
                } else {
                    row(at: index)
                }
            }
        #else
            ForEach(blocks.indices, id: \.self) { row(at: $0) }
        #endif
    }

    private func row(at index: Int) -> some View {
        let last = index == blocks.count - 1
        return ProseRow(
            block: blocks[index], before: before(index), live: live && last,
            ink: last && blocks[index].inked ? ink : nil, row: index,
        )
        .equatable()
    }

    private func before(_ index: Int) -> ProseBlock? {
        index > 0 ? blocks[index - 1] : nil
    }
}

private struct ProseIndent: ViewModifier {
    @Environment(\.theme) private var theme
    let block: ProseBlock
    let before: ProseBlock?

    func body(content: Content) -> some View {
        let above = ProseSpace.above(block, after: before)
        content
            .padding(.leading, CGFloat(block.quote) * ProseSpace.quote)
            .padding(.top, above)
            .overlay(alignment: .topLeading) {
                HStack(spacing: ProseSpace.quote - 2) {
                    ForEach(0 ..< block.quote, id: \.self) { level in
                        Capsule().fill(theme.colors.hairline).frame(width: 2)
                            .padding(.top, (before?.quote ?? 0) > level ? 0 : above)
                    }
                }
                .accessibilityHidden(true)
            }
    }
}

private struct ProseRow: View, Equatable {
    @Environment(\.theme) private var theme
    let block: ProseBlock
    let before: ProseBlock?
    let live: Bool
    let ink: LiveReading?
    let row: Int

    nonisolated static func == (lhs: ProseRow, rhs: ProseRow) -> Bool {
        lhs.live == rhs.live && lhs.ink === rhs.ink && lhs.row == rhs.row && lhs.block == rhs.block && lhs.before == rhs.before
    }

    var body: some View {
        HStack(alignment: block.textRuns != nil ? .firstTextBaseline : .top, spacing: 0) {
            ForEach(block.lists.indices, id: \.self) { level in
                ProseMark(
                    mark: level == block.lists.count - 1 ? block.mark : nil, digits: block.lists[level], level: level,
                )
            }
            content.frame(maxWidth: .infinity, alignment: .leading)
        }
        .modifier(ProseIndent(block: block, before: before))
    }

    @ContentBuilder
    private var content: some View {
        let code = theme.colors.ink.opacity(0.08)
        switch block.body {
        case let .text(runs):
            if let ink {
                LiveText(reading: ink, part: .block(row), look: .body(quoted: block.quote > 0), caret: live)
            } else {
                ChatFindText(words: runs.marked(code: code))
                    .appTextStyle(.body).lineSpacing(3)
                    .foregroundStyle(block.quote > 0 ? theme.colors.inkMuted : theme.colors.ink)
                    .messageTextSelection().tint(theme.colors.accentStrong)
                    .cursorAfterLastLine(live)
            }
        case let .heading(level, runs):
            Group {
                if let ink {
                    LiveText(reading: ink, part: .block(row), look: .heading(level))
                } else {
                    ChatFindText(words: runs.marked(code: code))
                        .proseHeading(level).foregroundStyle(theme.colors.ink)
                        .messageTextSelection().tint(theme.colors.accentStrong)
                }
            }
            .accessibilityAddTraits(.isHeader)
        case let .code(language, text):
            ProseCode(language: language, text: text, ink: ink, row: row)
        case let .table(table):
            ProseTableView(table: table)
        case .rule:
            Rectangle().fill(theme.colors.hairline).frame(height: 1).padding(.vertical, 4).accessibilityHidden(true)
        }
    }
}

private extension View {
    @ContentBuilder
    func cursorAfterLastLine(_ shown: Bool) -> some View {
        if shown {
            overlayPreferenceValue(Text.LayoutKey.self) { texts in
                if let text = texts.last, let line = text.layout.last {
                    GeometryReader { proxy in
                        let origin = proxy[text.origin]
                        let end = line.typographicBounds
                        CursorBlock(width: 6, height: 14, blink: .typing)
                            .offset(x: origin.x + end.rect.maxX + 3, y: origin.y + end.origin.y - 14)
                    }
                    .allowsHitTesting(false)
                }
            }
            .transition(.identity)
        } else {
            transition(.identity)
        }
    }

    @ContentBuilder
    func proseHeading(_ level: Int) -> some View {
        switch level {
        case 1: font(mac: 17, ios: .title2, weight: .semibold).tracking(-0.3)
        case 2: font(mac: 15, ios: .title3, weight: .semibold).tracking(-0.2)
        default: font(mac: 13, ios: .headline, weight: .semibold)
        }
    }
}

private struct ProseMark: View {
    @Environment(\.theme) private var theme
    let mark: ProseBlock.Mark?
    let digits: Int
    let level: Int

    var body: some View {
        Text(verbatim: ProseSpace.markSample(digits))
            .appTextStyle(.body).monospacedDigit().hidden()
            .overlay(alignment: .trailing) { sign.fixedSize() }
            .padding(.trailing, ProseSpace.markGap)
    }

    @ContentBuilder
    private var sign: some View {
        if let mark {
            switch mark {
            case .bullet, .number:
                Text(verbatim: mark.label(at: level)).appTextStyle(.body).monospacedDigit()
                    .foregroundStyle(mark == .bullet ? theme.colors.inkFaint : theme.colors.inkMuted)
                    .accessibilityHidden(mark == .bullet)
            case .done:
                taskMark(mark)
                    .foregroundStyle(theme.colors.inkMuted)
                    .accessibilityRepresentation { Text("Completed", bundle: .module) }
            case .todo:
                taskMark(mark)
                    .foregroundStyle(theme.colors.inkFaint)
                    .accessibilityRepresentation { Text("Not completed", bundle: .module) }
            }
        }
    }

    private func taskMark(_ mark: ProseBlock.Mark) -> some View {
        #if os(macOS)
            Text(verbatim: mark.label(at: level)).appTextStyle(.body)
        #else
            Image(icon: mark == .done ? .checked.fill : .checkbox).font(mac: 12, ios: .subheadline, weight: .medium)
        #endif
    }
}

private struct ProseCode: View {
    @Environment(\.theme) private var theme
    let language: String
    let text: String
    let ink: LiveReading?
    let row: Int

    private static let maxCodeBytes = 256_000

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Text(verbatim: language).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
                Spacer(minLength: 0)
                CopyKey(text: ink?.code(at: row) ?? text, identifier: "chat.code.copy", size: 22)
            }
            .padding(.leading, 10).padding(.trailing, 4).controlHeight(28, holdsWords: false)
            Rectangle().fill(theme.colors.hairline.opacity(theme.isDark ? 0.35 : 0.45)).frame(height: 0.5)
                .accessibilityHidden(true)
            if ink == nil, TextChunks.exceeds(text, lines: 40, bytes: 3200) {
                let capped = TextChunks.cappedHead(text, maxBytes: Self.maxCodeBytes)
                let chunks = TextChunks.split(capped.text)
                SteadyScrollView([.horizontal, .vertical]) {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(chunks.indices, id: \.self) { index in
                            Text(verbatim: chunks[index])
                                .appTextStyle(.monoCaption).lineSpacing(2).foregroundStyle(theme.colors.ink)
                                .messageTextSelection()
                                .fixedSize()
                        }
                        if capped.truncated {
                            Text(verbatim: "…").appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkFaint)
                        }
                    }
                    .padding(.horizontal, 10).padding(.vertical, 9)
                }
                .frame(height: 420)
            } else {
                SteadyScrollView(.horizontal) {
                    Group {
                        if let ink {
                            LiveText(reading: ink, part: .block(row), look: .code)
                        } else {
                            Text(verbatim: text).appTextStyle(.monoCaption).lineSpacing(2).foregroundStyle(theme.colors.ink)
                                .messageTextSelection()
                        }
                    }
                    .fixedSize().padding(.horizontal, 10).padding(.vertical, 9)
                }
                .scrollIndicators(.never)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .well(Radius.md)
    }
}

private struct ProseTableView: View {
    @Environment(\.theme) private var theme
    let table: ProseTable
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
        return ChatFindText(words: runs.marked(code: theme.colors.ink.opacity(0.08)))
            .font(mac: 13, ios: .subheadline, weight: title ? .semibold : .regular).lineSpacing(2)
            .foregroundStyle(theme.colors.ink).messageTextSelection().tint(theme.colors.accentStrong)
            .multilineTextAlignment(side == .end ? .trailing : side == .center ? .center : .leading)
            .frame(maxWidth: .infinity, alignment: alignment)
            .padding(.horizontal, 10).padding(.vertical, 6)
    }
}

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
        for column in ideal.indices.sorted(by: { ideal[$0] < ideal[$1] }) {
            widths[column] = min(ideal[column], (left / CGFloat(waiting)).rounded(.down))
            left -= widths[column]
            waiting -= 1
        }
        let reads = zip(widths, ideal).allSatisfy { $0 >= min($1, narrowest) }
        return reads ? widths : ideal.map { min($0, scrolled) }
    }
}
