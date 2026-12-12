import KodosiBridge
import SwiftUI

private enum WorkMark: Int {
    case done, quiet, failed, asking

    init(_ state: ChatToolState) {
        self = switch state {
        case .done: .done
        case .asking: .asking
        case .failed: .failed
        default: .quiet
        }
    }

    init(_ tool: ChatTool) {
        self.init(tool.state)
        if case let .agent(_, _, _, _, children)? = tool.detail {
            for child in children {
                self = including(WorkMark(child.state))
            }
        }
    }

    func including(_ other: Self) -> Self {
        rawValue >= other.rawValue ? self : other
    }

    var sign: StatusSign.Form? {
        switch self {
        case .failed: .failed
        case .asking: .question
        case .done, .quiet: nil
        }
    }
}

struct ChangedFileEntry: Identifiable, Equatable {
    let id: String
    let path: String
    let displayPath: String
    let added: Int
    let removed: Int
    let lines: [ChangeLine]

    var topDirectory: String {
        let trimmed = displayPath.hasPrefix("/") ? String(displayPath.dropFirst()) : displayPath
        guard let slash = trimmed.firstIndex(of: "/") else { return "" }
        return String(trimmed[...slash])
    }

    var parentPath: String {
        guard let slash = displayPath.lastIndex(of: "/") else { return "" }
        return String(displayPath[...slash])
    }

    var fileName: String {
        HostPath.folderName(displayPath)
    }

    static func relative(_ path: String, to folder: String?) -> String {
        guard let folder, !folder.isEmpty else { return path }
        let prefix = folder.hasSuffix("/") ? folder : "\(folder)/"
        guard path.hasPrefix(prefix) else { return path }
        return String(path.dropFirst(prefix.count))
    }

    static let maxShownLines = 40

    static func merged(_ entries: [ChangedFileEntry]) -> [ChangedFileEntry] {
        var order: [String] = []
        var byPath: [String: ChangedFileEntry] = [:]
        for entry in entries {
            if let existing = byPath[entry.path] {
                let combined = existing.lines.count < maxShownLines
                    ? existing.lines + entry.lines.prefix(maxShownLines - existing.lines.count)
                    : existing.lines
                byPath[entry.path] = ChangedFileEntry(
                    id: existing.id,
                    path: existing.path,
                    displayPath: existing.displayPath,
                    added: existing.added + entry.added,
                    removed: existing.removed + entry.removed,
                    lines: combined,
                )
            } else {
                order.append(entry.path)
                byPath[entry.path] = ChangedFileEntry(
                    id: entry.id,
                    path: entry.path,
                    displayPath: entry.displayPath,
                    added: entry.added,
                    removed: entry.removed,
                    lines: Array(entry.lines.prefix(maxShownLines)),
                )
            }
        }
        return order.compactMap { byPath[$0] }
    }
}

enum TrailRailEntry: Identifiable, Equatable {
    case item(ChatItem)
    case fileBatch(id: String, items: [ChatItem], files: [ChangedFileEntry])

    var id: String {
        switch self {
        case let .item(item): item.id
        case let .fileBatch(id, _, _): id
        }
    }

    var added: Int {
        guard case let .fileBatch(_, _, files) = self else { return 0 }
        return files.reduce(0) { $0 + $1.added }
    }

    var removed: Int {
        guard case let .fileBatch(_, _, files) = self else { return 0 }
        return files.reduce(0) { $0 + $1.removed }
    }

    private static let batchThreshold = 4

    static func coalesce(_ items: [ChatItem], folder: String? = nil) -> [TrailRailEntry] {
        var result: [TrailRailEntry] = []
        var pendingItems: [ChatItem] = []
        var pendingFiles: [ChangedFileEntry] = []
        func flush() {
            guard !pendingItems.isEmpty else { return }
            if pendingFiles.count >= batchThreshold {
                let firstId = pendingItems[0].id
                let merged = ChangedFileEntry.merged(pendingFiles)
                result.append(.fileBatch(id: "files.\(firstId)", items: pendingItems, files: merged))
            } else {
                for item in pendingItems {
                    result.append(.item(item))
                }
            }
            pendingItems = []
            pendingFiles = []
        }
        for item in items {
            if case let .tool(tool) = item.body,
               tool.state == .done,
               [.edit, .write].contains(tool.kind),
               case let .change(path, added, removed, lines, files)? = tool.detail
            {
                pendingItems.append(item)
                if files.isEmpty {
                    let display = ChangedFileEntry.relative(path, to: folder)
                    pendingFiles.append(ChangedFileEntry(id: item.id, path: path, displayPath: display, added: added, removed: removed, lines: lines))
                } else {
                    for (offset, file) in files.enumerated() {
                        let display = ChangedFileEntry.relative(file.path, to: folder)
                        pendingFiles.append(ChangedFileEntry(id: "\(item.id).\(offset)", path: file.path, displayPath: display, added: file.added, removed: file.removed, lines: file.lines))
                    }
                }
            } else {
                flush()
                if case .reasoning = item.body {
                    continue
                }
                result.append(.item(item))
            }
        }
        flush()
        return result
    }
}

struct ChatWork: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatFindTarget) private var findTarget
    @Environment(\.proseFolder) private var folder
    let items: [ChatItem]
    var ms: UInt64 = 0
    let hold: () -> Void
    @State private var open = false
    @State private var railOpen = false
    @State private var thoughtOpen = false
    @State private var filesOpen = false
    @State private var attention: String?

    var body: some View {
        let tools = items.tools
        let reasoningTexts = items.compactMap { item -> String? in
            if case let .reasoning(text, _) = item.body, !text.isEmpty {
                return text
            }
            return nil
        }
        let changedFiles = Self.changedFiles(in: items, folder: folder)
        let failedCount = tools.count { WorkMark($0) == .failed }
        let asking = tools.contains { WorkMark($0) == .asking }
        let decisions = tools.count { tool in
            if case let .question(_, answers)? = tool.detail {
                return !answers.isEmpty
            }
            return false
        }
        let helpersCount = tools.count { $0.kind == .agent }
        let railEntries = TrailRailEntry.coalesce(items, folder: folder)
        let hasChips = failedCount > 0 || !reasoningTexts.isEmpty || !changedFiles.isEmpty || helpersCount > 0
        let showRail = !hasChips || railOpen

        VStack(alignment: .leading, spacing: 6) {
            Button {
                hold()
                open.toggle()
            } label: {
                HStack(alignment: .center, spacing: 6) {
                    Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
                    if asking {
                        StatusSign(form: .question, size: 10).accessibilityHidden(true)
                        Text("Needs your answer", bundle: .module)
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.accent)
                            .lineLimit(1)
                    } else if tools.isEmpty, !reasoningTexts.isEmpty {
                        Text("Thought", bundle: .module)
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                            .lineLimit(1)
                    } else {
                        Text(verbatim: Self.headerSummary(steps: tools.isEmpty ? railEntries.count : tools.count, decisions: decisions))
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                            .lineLimit(1)
                    }
                    if failedCount > 0 {
                        Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
                        Text("\(failedCount) failed", bundle: .module)
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                            .lineLimit(1).fixedSize()
                    }
                    if ms >= 1000 {
                        Text(verbatim: ChatWords.duration(ms))
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                            .lineLimit(1).fixedSize()
                    }
                    Spacer(minLength: 0)
                }
                .controlHeight(26).touchTarget(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
            .help(open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module))
            .accessibilityHint(open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module))

            if open {
                VStack(alignment: .leading, spacing: 8) {
                    if hasChips {
                        FlowLayout(spacing: 5) {
                            if failedCount > 0 {
                                TrailChip(active: false, caution: true) {
                                    hold()
                                    attention = items.first {
                                        if case let .tool(tool) = $0.body {
                                            return WorkMark(tool) == .failed && ChatStepDetail.shows(tool)
                                        }
                                        return false
                                    }?.id
                                    railOpen = true
                                } label: {
                                    Circle().fill(theme.colors.caution).frame(width: 6, height: 6)
                                    Text("\(failedCount) failed", bundle: .module)
                                }
                            }
                            if !reasoningTexts.isEmpty {
                                TrailChip(active: thoughtOpen) {
                                    hold()
                                    thoughtOpen.toggle()
                                } label: {
                                    Text("Thought", bundle: .module)
                                }
                            }
                            if !changedFiles.isEmpty {
                                let added = changedFiles.reduce(0) { $0 + $1.added }
                                let removed = changedFiles.reduce(0) { $0 + $1.removed }
                                TrailChip(active: filesOpen) {
                                    hold()
                                    filesOpen.toggle()
                                } label: {
                                    if changedFiles.count == 1 {
                                        Text(verbatim: changedFiles[0].fileName)
                                    } else {
                                        Text("Changed \(changedFiles.count) files", bundle: .module)
                                    }
                                    Text(verbatim: "+\(added)").foregroundStyle(theme.colors.ready)
                                    Text(verbatim: "−\(removed)").foregroundStyle(theme.colors.danger)
                                }
                            }
                            if helpersCount > 0 {
                                TrailChip(active: false) {
                                    hold()
                                    attention = items.first {
                                        if case let .tool(tool) = $0.body {
                                            return tool.kind == .agent
                                        }
                                        return false
                                    }?.id
                                    railOpen = true
                                } label: {
                                    Text("\(helpersCount) helpers", bundle: .module)
                                }
                            }
                            if !railEntries.isEmpty {
                                Button {
                                    hold()
                                    railOpen.toggle()
                                } label: {
                                    HStack(spacing: 4) {
                                        Text(railOpen ? String(localized: "Hide steps", bundle: .module)
                                            : String(localized: "All \(tools.isEmpty ? railEntries.count : tools.count) steps", bundle: .module))
                                            .appTextStyle(.caption)
                                        Image(icon: .disclosure).font(mac: 7.5, ios: .caption2, weight: .bold)
                                            .rotationEffect(.degrees(railOpen ? 90 : 0))
                                    }
                                    .foregroundStyle(theme.colors.inkFaint)
                                    .padding(.horizontal, 8).controlHeight(26).touchTarget(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }

                    if thoughtOpen, !reasoningTexts.isEmpty {
                        ReasoningBox(texts: reasoningTexts)
                            .transition(.opacity)
                    }

                    if filesOpen, !changedFiles.isEmpty {
                        ChangedFilesExplorer(files: changedFiles, findTarget: findTarget, hold: hold)
                            .transition(.opacity)
                    }

                    if showRail, !railEntries.isEmpty {
                        VStack(alignment: .leading, spacing: 2) {
                            ForEach(railEntries) { entry in
                                switch entry {
                                case let .item(item):
                                    ChatStepLine(item: item, hold: hold, showAttention: item.id == attention)
                                case let .fileBatch(_, batchItems, batchFiles):
                                    ChatFileBatchLine(files: batchFiles, added: entry.added, removed: entry.removed,
                                                      matchedItem: batchItems.first { $0.id == findTarget }, hold: hold)
                                }
                            }
                        }
                        .padding(.leading, 15)
                        .background(alignment: .leading) {
                            Rectangle().fill(theme.colors.hairline).frame(width: 1)
                                .padding(.leading, 10)
                                .padding(.vertical, 14)
                        }
                        .padding(.bottom, 4)
                        .transition(.opacity)
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .animation(theme.motion.snappy, value: railOpen)
        .animation(theme.motion.snappy, value: thoughtOpen)
        .animation(theme.motion.snappy, value: filesOpen)
        .onChange(of: findTarget, initial: true) { _, target in
            guard let target, let matched = items.first(where: { $0.id == target }) else { return }
            attention = nil
            open = true
            if case .reasoning = matched.body {
                thoughtOpen = true
            } else {
                railOpen = true
            }
        }
    }

    static func headerSummary(steps: Int, decisions: Int, hasThought: Bool = false) -> String {
        if steps == 0, decisions == 0, hasThought {
            return String(localized: "Thought", bundle: .module)
        }
        if steps == 0, decisions > 0 {
            return String(localized: "\(decisions) decisions", bundle: .module)
        }
        let stepsWords = String(localized: "\(steps) steps", bundle: .module)
        guard decisions > 0 else { return stepsWords }
        let decWords = String(localized: "\(decisions) decisions", bundle: .module)
        return "\(stepsWords), \(decWords)"
    }

    private static func changedFiles(in items: [ChatItem], folder: String?) -> [ChangedFileEntry] {
        let entries = items.flatMap { item -> [ChangedFileEntry] in
            guard case let .tool(tool) = item.body,
                  tool.state == .done,
                  case let .change(path, added, removed, lines, files)? = tool.detail
            else { return [] }
            if files.isEmpty {
                let display = ChangedFileEntry.relative(path, to: folder)
                return [ChangedFileEntry(id: item.id, path: path, displayPath: display, added: added, removed: removed, lines: lines)]
            }
            return files.enumerated().map { offset, file in
                let display = ChangedFileEntry.relative(file.path, to: folder)
                return ChangedFileEntry(id: "\(item.id).\(offset)", path: file.path, displayPath: display, added: file.added, removed: file.removed, lines: file.lines)
            }
        }
        return ChangedFileEntry.merged(entries)
    }
}

struct TrailChip<Label: View>: View {
    @Environment(\.theme) private var theme
    let active: Bool
    var caution = false
    let action: () -> Void
    @ContentBuilder let label: () -> Label

    var body: some View {
        Button(action: action) {
            HStack(spacing: 5) {
                label()
            }
            .appTextStyle(.caption)
            .foregroundStyle(caution ? theme.colors.caution : active ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.horizontal, 10)
            .controlHeight(26)
            .raisedCapsule(fill: active ? theme.colors.lifted : theme.colors.raised)
            .touchTarget(Capsule())
        }
        .buttonStyle(.plain)
    }
}

private struct ChatFileBatchLine: View {
    @Environment(\.theme) private var theme
    let files: [ChangedFileEntry]
    let added: Int
    let removed: Int
    let matchedItem: ChatItem?
    let hold: () -> Void
    @State private var open = false

    private var matchedPath: String? {
        guard let item = matchedItem,
              case let .tool(tool) = item.body,
              case let .change(path, _, _, _, _)? = tool.detail
        else { return nil }
        return path
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button {
                hold()
                open.toggle()
            } label: {
                HStack(spacing: 8) {
                    RailIconBadge(symbol: ChatWords.symbol(.edit))
                    Text("Changed \(files.count) files", bundle: .module)
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    HStack(spacing: 4) {
                        Text(verbatim: "+\(added)").foregroundStyle(theme.colors.ready)
                        Text(verbatim: "−\(removed)").foregroundStyle(theme.colors.danger)
                    }
                    .appTextStyle(.monoCaption)
                    Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
                }
                #if os(iOS)
                .frame(minHeight: 38)
                #else
                .frame(minHeight: 28)
                #endif
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if open {
                ChangedFilesExplorer(files: files, findTarget: matchedPath, hold: hold).padding(.leading, 18).padding(.bottom, 6)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .onChange(of: matchedItem?.id, initial: true) { _, id in
            if id != nil {
                open = true
            }
        }
    }
}

private struct ChangedFilesExplorer: View {
    @Environment(\.theme) private var theme
    let files: [ChangedFileEntry]
    var findTarget: String?
    let hold: () -> Void
    @State private var filter = ""
    @State private var scope = ""
    @State private var openedId: String?

    var body: some View {
        if files.count == 1, let only = files.first {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(verbatim: only.displayPath).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 4)
                    Text(verbatim: "+\(only.added)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.ready)
                    Text(verbatim: "−\(only.removed)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.danger)
                }
                ChangeLines(lines: only.lines, most: 40)
            }
        } else {
            let dirs = Self.topDirectories(files)
            let filtered = files.filter { file in
                (scope.isEmpty || file.topDirectory == scope) &&
                    (filter.isEmpty || file.displayPath.localizedCaseInsensitiveContains(filter))
            }
            VStack(alignment: .leading, spacing: 6) {
                if files.count > 8 {
                    HStack(spacing: 6) {
                        Image(icon: .search).font(mac: 10, ios: .caption).foregroundStyle(theme.colors.inkFaint)
                        TextField(text: $filter) { Text("Filter \(files.count) files", bundle: .module) }
                            .textFieldStyle(.plain).appTextStyle(.footnote)
                        if !filter.isEmpty {
                            Button { filter = "" } label: { Image(icon: .close).font(mac: 9, ios: .caption2) }
                                .buttonStyle(.plain).foregroundStyle(theme.colors.inkFaint)
                        }
                    }
                    .padding(.horizontal, 8).padding(.vertical, 5)
                    .well(Radius.sm)
                }

                if dirs.count > 1 {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 2) {
                            scopeButton(title: String(localized: "All \(files.count)", bundle: .module), value: "")
                            ForEach(dirs, id: \.dir) { entry in
                                scopeButton(title: "\(entry.dir) (\(entry.count))", value: entry.dir)
                            }
                        }
                        .padding(3)
                        .background(theme.colors.well, in: Capsule())
                    }
                }

                SteadyScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        ForEach(filtered) { file in
                            let expanded = openedId == file.id
                            VStack(alignment: .leading, spacing: 4) {
                                Button {
                                    hold()
                                    openedId = expanded ? nil : file.id
                                } label: {
                                    HStack(spacing: 6) {
                                        HStack(spacing: 0) {
                                            if !file.parentPath.isEmpty {
                                                Text(verbatim: file.parentPath).foregroundStyle(theme.colors.inkFaint)
                                            }
                                            Text(verbatim: file.fileName).foregroundStyle(theme.colors.ink)
                                        }
                                        .appTextStyle(.monoCaption).lineLimit(1).truncationMode(.head)
                                        Spacer(minLength: 4)
                                        Text(verbatim: "+\(file.added)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.ready)
                                        Text(verbatim: "−\(file.removed)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.danger)
                                    }
                                    #if os(iOS)
                                    .frame(minHeight: 38)
                                    #else
                                    .frame(minHeight: 26)
                                    #endif
                                    .padding(.leading, 6).padding(.trailing, 12)
                                    .background(expanded ? theme.colors.raised : Color.clear, in: RoundedRectangle(cornerRadius: Radius.xs))
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                if expanded, !file.lines.isEmpty {
                                    ChangeLines(lines: file.lines, most: 40).padding(.bottom, 4)
                                }
                            }
                        }
                    }
                }
                .frame(maxHeight: 220).fixedSize(horizontal: false, vertical: true)
            }
            .padding(.leading, 10)
            .background(alignment: .leading) {
                Rectangle().fill(theme.colors.hairline).frame(width: 1).padding(.leading, 2)
            }
            .onChange(of: findTarget, initial: true) { _, target in
                guard let target else { return }
                if let hit = files.first(where: { $0.id == target || $0.path == target }) {
                    openedId = hit.id
                }
            }
        }
    }

    private func scopeButton(title: String, value: String) -> some View {
        let active = scope == value
        return Button {
            scope = value
        } label: {
            Text(verbatim: title).appTextStyle(.caption)
                .foregroundStyle(active ? theme.colors.ink : theme.colors.inkFaint)
                .padding(.horizontal, 9).controlHeight(22)
                .background {
                    if active {
                        RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                    }
                }
                .touchTarget(Capsule())
        }
        .buttonStyle(.plain)
    }

    private static func topDirectories(_ files: [ChangedFileEntry]) -> [(dir: String, count: Int)] {
        var order: [String] = []
        var counts: [String: Int] = [:]
        for file in files {
            let dir = file.topDirectory
            guard !dir.isEmpty else { continue }
            if counts[dir] == nil {
                order.append(dir)
            }
            counts[dir, default: 0] += 1
        }
        return order.prefix(6).map { ($0, counts[$0] ?? 0) }
    }
}

struct RailBadge<Content: View>: View {
    @Environment(\.theme) private var theme
    var halo: Color?
    @ContentBuilder let content: () -> Content

    var body: some View {
        content()
            .frame(width: 20, height: 20)
            .padding(2)
            .background(halo ?? theme.colors.chat, in: RoundedRectangle(cornerRadius: Radius.xs + 2, style: .continuous))
            .padding(.leading, -17)
    }
}

struct RailIconBadge: View {
    @Environment(\.theme) private var theme
    let symbol: KodosiIcon
    var sign: StatusSign.Form?
    var halo: Color?

    var body: some View {
        RailBadge(halo: halo) {
            Group {
                if let sign {
                    StatusSign(form: sign, size: 10)
                } else {
                    Image(icon: symbol).font(mac: 9.5, ios: .caption2, weight: .semibold)
                        .foregroundStyle(theme.colors.inkMuted).accessibilityHidden(true)
                }
            }
            .frame(width: 20, height: 20)
            .raised(Radius.xs, fill: theme.colors.raised)
        }
    }
}

struct StepSymbol: View {
    @Environment(\.theme) private var theme
    let kind: ChatToolKind
    var sign: StatusSign.Form?

    var body: some View {
        Group {
            if let sign {
                StatusSign(form: sign, size: 10)
            } else {
                Image(icon: ChatWords.symbol(kind)).font(mac: 10, ios: .caption, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint).accessibilityHidden(true)
            }
        }
        .frame(width: 15)
    }
}

struct ChatStepLine: View {
    @Environment(\.chatDraft) private var chat
    @Environment(\.theme) private var theme
    @Environment(\.chatFindTarget) private var findTarget
    let item: ChatItem
    let hold: () -> Void
    var showAttention = false
    @State private var open = false

    var body: some View {
        switch item.body {
        case let .tool(tool):
            VStack(alignment: .leading, spacing: 4) {
                if ChatStepDetail.shows(tool) {
                    Button {
                        hold()
                        open.toggle()
                    } label: {
                        line(tool, opens: true).touchTarget(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(tool.target)
                } else {
                    line(tool, opens: false).help(tool.target)
                }
                if open {
                    ChatStepDetail(tool: tool, writing: chat?.writing(item.id))
                        .padding(.leading, 18).padding(.bottom, 6).transition(AnyTransition.unfold)
                }
            }
            .animation(theme.motion.snappy, value: open)
            .onChange(of: showAttention, initial: true) { _, show in
                if show {
                    open = true
                }
            }
            .onChange(of: findTarget, initial: true) { _, target in
                if target == item.id {
                    open = true
                }
            }
        case let .text(text, _):
            Text(verbatim: text)
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                .textSelection(.enabled)
                .padding(.vertical, 4).padding(.leading, 4)
        default:
            EmptyView()
        }
    }

    private func line(_ tool: ChatTool, opens: Bool) -> some View {
        let sign = WorkMark(tool).sign
        let isFailed = sign == .failed
        return HStack(spacing: 8) {
            RailIconBadge(symbol: ChatWords.symbol(tool.kind), sign: sign)
            Text(verbatim: ChatWords.step(tool))
                .font(mac: Self.code(tool) ? 11.5 : 12.5, ios: .footnote, design: Self.code(tool) ? .monospaced : .default)
                .foregroundStyle(tool.state.isOpen || isFailed ? theme.colors.ink : theme.colors.inkMuted)
                .lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 4)
            if sign == nil {
                ChatStepState(state: tool.state)
            }
            if isFailed {
                Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
            }
            if opens {
                Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                    .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
            }
        }
        #if os(iOS)
        .frame(minHeight: 38)
        #else
        .frame(minHeight: 28)
        #endif
        .contentShape(Rectangle())
    }

    private static func code(_ tool: ChatTool) -> Bool {
        [.command, .read, .edit, .write, .search].contains(tool.kind)
    }
}

struct ChatStepState: View {
    @Environment(\.theme) private var theme
    let state: ChatToolState

    var body: some View {
        Group {
            switch state {
            case .denied: word(Text("denied", bundle: .module))
            case .stopped: word(Text("stopped", bundle: .module))
            default: EmptyView()
            }
        }
        .transition(AnyTransition.pop)
    }

    private func word(_ text: Text) -> some View {
        text.appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
    }
}

struct ChatStepDetail: View {
    @Environment(\.theme) private var theme
    let tool: ChatTool
    let writing: ChatWriting?

    static func shows(_ tool: ChatTool) -> Bool {
        guard tool.pictures.isEmpty else { return true }
        switch tool.detail {
        case let .command(command, output, background): return !output.isEmpty || background || command != tool.target
        case .change, .plan, .agent, .mcp: return true
        case let .output(text): return !text.isEmpty
        case let .question(questions, _): return !questions.isEmpty
        case nil: return false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            detail
            if !tool.pictures.isEmpty {
                ChatStepPictures(pictures: tool.pictures)
            }
        }
    }

    @ContentBuilder
    private var detail: some View {
        switch tool.detail {
        case let .command(command, output, background):
            let preview = writing?.text ?? output
            VStack(alignment: .leading, spacing: 6) {
                if command != tool.target || !preview.isEmpty {
                    CodeTile(text: command, output: preview)
                }
                if background {
                    Label { Text("in the background", bundle: .module) } icon: { Image(icon: .sync) }
                        .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                }
            }
        case let .change(path, added, removed, lines, files):
            if files.count > 1 {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(Array(files.enumerated()), id: \.offset) { _, file in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 6) {
                                Text(verbatim: HostPath.folderName(file.path)).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                                Text(verbatim: "+\(file.added)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.ready)
                                Text(verbatim: "−\(file.removed)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.danger)
                            }
                            .help(file.path)
                            ChangeLines(lines: file.lines, most: 40)
                        }
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Text(verbatim: HostPath.folderName(path)).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                        Text(verbatim: "+\(added)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.ready)
                        Text(verbatim: "−\(removed)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.danger)
                    }
                    .help(path)
                    ChangeLines(lines: lines, most: 40)
                }
            }
        case let .output(text):
            CodeTile(text: "", output: text)
        case let .mcp(call):
            VStack(alignment: .leading, spacing: 5) {
                if !call.input.isEmpty {
                    Text("Arguments", bundle: .module).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                    CodeTile(text: call.input)
                }
                if !call.output.isEmpty {
                    Text("Result", bundle: .module).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                    CodeTile(text: "", output: call.output)
                }
                if !call.error.isEmpty {
                    Text(verbatim: call.error).appTextStyle(.footnote).foregroundStyle(theme.colors.danger).textSelection(.enabled)
                }
                if let ms = call.ms {
                    Text(verbatim: ms < 1000 ? "\(ms) ms" : ChatWords.duration(ms))
                        .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                }
            }
        case let .question(questions, answers):
            VStack(alignment: .leading, spacing: 6) {
                ForEach(questions.indices, id: \.self) { index in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(questions[index].question).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        if index < answers.count {
                            Text(answers[index]).appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.ink)
                        }
                    }
                }
            }
            .textSelection(.enabled)
        case let .plan(text):
            AgentProse(text: text, live: writing != nil, writing: writing)
                .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                .raised(Radius.lg, fill: theme.colors.raised)
        case let .agent(name, steps, doing, said, children):
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    if !name.isEmpty {
                        Text(verbatim: name).appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.ink)
                    }
                    Text("\(steps) steps", bundle: .module).appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                }
                if let doing {
                    HStack(spacing: 6) {
                        StepSymbol(kind: doing.kind)
                        Text(verbatim: doing.target).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted)
                            .lineLimit(1).truncationMode(.middle)
                    }
                }
                if !said.isEmpty {
                    AgentLines(text: said).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .textSelection(.enabled)
                }
                ForEach(children) { child in
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 5) {
                            StepSymbol(kind: .agent, sign: WorkMark(child.state).sign)
                            Text(verbatim: child.name.isEmpty ? child.id : child.name).lineLimit(1)
                            if !child.model.isEmpty {
                                Text(verbatim: child.model).foregroundStyle(theme.colors.inkFaint)
                            }
                            switch child.state {
                            case .preparing: Text("Getting ready", bundle: .module).foregroundStyle(theme.colors.inkMuted)
                            case .running: Text("Working", bundle: .module).foregroundStyle(theme.colors.inkMuted)
                            default: ChatStepState(state: child.state)
                            }
                        }
                        if !child.text.isEmpty {
                            Text(verbatim: child.text).textSelection(.enabled)
                        }
                    }
                    .appTextStyle(.footnote)
                }
            }
        case nil:
            EmptyView()
        }
    }
}

struct ReasoningBox: View {
    @Environment(\.theme) private var theme
    let texts: [String]

    private static let maxBytes = 128_000

    var body: some View {
        let joined = texts.joined(separator: "\n\n")
        if TextChunks.exceeds(joined, lines: 12, bytes: 2000) {
            let capped = TextChunks.cappedHead(joined, maxBytes: Self.maxBytes)
            let chunks = TextChunks.split(capped.text)
            SteadyScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    ForEach(chunks.indices, id: \.self) { index in
                        Text(verbatim: chunks[index])
                    }
                    if capped.truncated {
                        Text(verbatim: "…").foregroundStyle(theme.colors.inkFaint)
                    }
                }
                .font(mac: 12, ios: .footnote).lineSpacing(2)
                .foregroundStyle(theme.colors.inkMuted)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(10)
            }
            .frame(height: 160)
            .well(Radius.sm)
        } else {
            SteadyScrollView {
                Text(verbatim: joined)
                    .font(mac: 12, ios: .footnote).lineSpacing(2)
                    .foregroundStyle(theme.colors.inkMuted)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
            }
            .frame(maxHeight: 160).fixedSize(horizontal: false, vertical: true)
            .well(Radius.sm)
        }
    }
}

struct CodeTile: View {
    @Environment(\.theme) private var theme
    let text: String
    var output = ""
    var most: CGFloat = 180

    private static let maxTextBytes = 64000
    private static let maxOutputBytes = 128_000

    private var isLong: Bool {
        TextChunks.exceeds(text, lines: 14, bytes: 2000) || TextChunks.exceeds(output, lines: 14, bytes: 2000)
    }

    var body: some View {
        if isLong {
            let cappedText = TextChunks.cappedHead(text, maxBytes: Self.maxTextBytes)
            let cappedOutput = TextChunks.cappedTail(output, maxBytes: Self.maxOutputBytes)
            let textChunks = cappedText.text.isEmpty ? [] : TextChunks.split(cappedText.text)
            let outputChunks = cappedOutput.text.isEmpty ? [] : TextChunks.split(cappedOutput.text)
            SteadyScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    if !textChunks.isEmpty {
                        ForEach(textChunks.indices, id: \.self) { index in
                            Text(verbatim: textChunks[index]).foregroundStyle(theme.colors.ink)
                        }
                        if cappedText.truncated {
                            Text(verbatim: "…").foregroundStyle(theme.colors.inkFaint)
                        }
                    }
                    if !outputChunks.isEmpty {
                        if !textChunks.isEmpty {
                            Spacer(minLength: 4)
                        }
                        if cappedOutput.truncated {
                            Text(verbatim: "…").foregroundStyle(theme.colors.inkFaint)
                        }
                        ForEach(outputChunks.indices, id: \.self) { index in
                            Text(verbatim: outputChunks[index]).foregroundStyle(theme.colors.inkMuted)
                        }
                    }
                }
                .appTextStyle(.monoCaption).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading).padding(10)
            }
            .defaultScrollAnchor(output.isEmpty ? .top : .bottom)
            .frame(height: most)
            .well(Radius.md)
        } else {
            SteadyScrollView {
                VStack(alignment: .leading, spacing: 6) {
                    if !text.isEmpty {
                        Text(verbatim: text).foregroundStyle(theme.colors.ink)
                    }
                    if !output.isEmpty {
                        Text(verbatim: output).foregroundStyle(theme.colors.inkMuted)
                    }
                }
                .appTextStyle(.monoCaption).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading).padding(10)
            }
            .defaultScrollAnchor(output.isEmpty ? .top : .bottom)
            .frame(maxHeight: most).fixedSize(horizontal: false, vertical: true)
            .well(Radius.md)
        }
    }
}

struct ChangeLines: View {
    @Environment(\.theme) private var theme
    let lines: [ChangeLine]
    let most: Int

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(lines.prefix(most).enumerated()), id: \.offset) { _, line in
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(verbatim: line.sign == .added ? "+" : line.sign == .removed ? "−" : " ")
                        .foregroundStyle(line.sign == .added ? theme.colors.ready : line.sign == .removed ? theme.colors.danger : theme.colors.inkFaint)
                    Text(verbatim: line.text).foregroundStyle(theme.colors.ink)
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 5)
                .background(line.sign == .added ? theme.colors.readySoft : line.sign == .removed ? theme.colors.dangerSoft : Color.clear)
            }
            if lines.count > most {
                Text(verbatim: "…").foregroundStyle(theme.colors.inkFaint)
            }
        }
        .appTextStyle(.monoCaption)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .well(Radius.md)
    }
}
