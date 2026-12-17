import KodosiBridge
import SwiftUI

enum ChatCommandMatch {
    static func commands(_ commands: [ChatCommand], for draft: String) -> [ChatCommand] {
        guard draft.first == "/", draft.utf8.count <= 64, !draft.contains(where: \.isWhitespace) else { return [] }
        let typed = draft.dropFirst().lowercased()
        guard !typed.isEmpty else { return commands }
        var exact: [ChatCommand] = []
        var starting: [ChatCommand] = []
        var named: [ChatCommand] = []
        var described: [ChatCommand] = []
        for command in commands {
            let name = command.name.lowercased()
            if name == typed {
                exact.append(command)
            } else if name.hasPrefix(typed) {
                starting.append(command)
            } else if name.contains(typed) {
                named.append(command)
            } else if command.description.localizedCaseInsensitiveContains(typed) {
                described.append(command)
            }
        }
        return exact + starting + named + described
    }
}

struct ChatCommandList: View {
    @Environment(\.theme) private var theme
    @Namespace private var pill
    let commands: [ChatCommand]
    @Binding var picked: String?
    let choose: (ChatCommand) -> Void
    @State private var fromHover = false

    private static let rowHeight: CGFloat = 30

    var body: some View {
        let selected = commands.first { $0.id == picked }?.id ?? commands.first?.id
        ScrollViewReader { proxy in
            ComposerChoices {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(commands) { command in
                        row(command, picked: command.id == selected)
                    }
                }
                .animation(fromHover ? theme.motion.snappy : nil, value: selected)
                .padding(4)
            }
            .onChange(of: selected) { _, selected in
                if fromHover {
                    fromHover = false
                } else if let selected {
                    proxy.scrollTo(selected)
                }
            }
        }
        .raised(Radius.lg, fill: theme.colors.raised)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text("Commands", bundle: .module))
        .accessibilityIdentifier("chat.commands")
    }

    private func row(_ command: ChatCommand, picked: Bool) -> some View {
        let twoLine = !command.hint.isEmpty || !command.origin.isEmpty
        return Button { choose(command) } label: {
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(verbatim: "/\(command.name)").appTextStyle(.mono).foregroundStyle(theme.colors.ink)
                        .lineLimit(1).fixedSize()
                    if !command.hint.isEmpty {
                        Text(verbatim: command.hint).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
                    }
                    if !twoLine {
                        commandDetail(command)
                    }
                    Spacer(minLength: 0)
                    if !command.origin.isEmpty {
                        Text(verbatim: command.origin).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
                    }
                }
                if twoLine {
                    commandDetail(command)
                }
            }
            .padding(.horizontal, 10).padding(.vertical, twoLine ? 5 : 0)
            .frame(minHeight: twoLine ? 42 : Self.rowHeight)
            .background {
                if picked {
                    SelectionPill(namespace: pill, radius: Radius.md)
                }
            }
            .touchTarget(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { inside in
            if inside, !picked {
                fromHover = true
                self.picked = command.id
            }
        }
        .accessibilityIdentifier("chat.command.\(command.name)")
    }

    @ContentBuilder
    private func commandDetail(_ command: ChatCommand) -> some View {
        if command.terminal {
            Tag(text: String(localized: "Command needs terminal view", bundle: .module), symbol: .terminal, tone: .accent)
                .accessibilityHint(Text(verbatim: command.description))
        } else if !command.description.isEmpty {
            Text(verbatim: command.description).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                .lineLimit(1).truncationMode(.tail)
        }
    }
}

struct ChatUsage: View {
    @Environment(\.theme) private var theme
    let facts: ChatFacts

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let context = facts.context {
                let percent = context.used
                line {
                    UsageRing(used: percent, level: context.level, lineWidth: 2.5).frame(width: 20, height: 20)
                } title: {
                    Text("Context: \(percent)% used", bundle: .module)
                } detail: {
                    Text("\(Self.count(context.tokens)) of \(Self.count(context.window)) tokens", bundle: .module)
                }
            }
            ForEach(facts.limits) { limit in
                line {
                    UsageDial(limit: limit, size: 22)
                } title: {
                    Text(verbatim: limit.spoken)
                } detail: {
                    if let left = ResetTime.left(limit) {
                        Text("Resets in \(ResetTime.spoken(left))", bundle: .module)
                    }
                }
            }
            if let credits = facts.credits {
                line {
                    if let share = credits.share {
                        UsageRing(used: share, level: credits.level, lineWidth: 2.5).frame(width: 20, height: 20)
                    } else {
                        Image(icon: .cost).font(scaled: 18, weight: .regular)
                            .foregroundStyle(theme.colors.inkMuted).frame(width: 22)
                    }
                } title: {
                    Text("AI credits: \(ChatWords.credits(credits.used))", bundle: .module)
                } detail: {
                    if let limit = credits.limit {
                        Text("Limit for this conversation: \(ChatWords.credits(limit))", bundle: .module)
                    } else {
                        Text("This conversation", bundle: .module)
                    }
                }
            }
            if let cost = facts.cost, cost > 0 {
                line {
                    Image(icon: .cost).font(scaled: 18, weight: .regular)
                        .foregroundStyle(theme.colors.inkMuted).frame(width: 22)
                } title: {
                    Text("This conversation", bundle: .module)
                } detail: {
                    Text(verbatim: ChatWords.cost(cost)).monospacedDigit()
                }
            }
        }
        .padding(14)
        .frame(minWidth: 240, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("chat.usage")
    }

    private func line(
        @ContentBuilder sign: () -> some View, @ContentBuilder title: () -> some View, @ContentBuilder detail: () -> some View,
    ) -> some View {
        HStack(alignment: .center, spacing: 10) {
            sign().accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                title().appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                detail().appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
            }
        }
    }

    private static func count(_ tokens: UInt64) -> String {
        Int(clamping: tokens).formatted(.number.notation(.compactName))
    }
}

#if os(iOS)
    public extension View {
        func factSheet(
            _ title: Text, isPresented: Binding<Bool>, detents: Set<PresentationDetent>, identifier: String,
            @ContentBuilder content: @escaping () -> some View,
        ) -> some View {
            sheet(isPresented: isPresented) {
                FactSheet(title: title, identifier: identifier, content: content)
                    .presentationDetents(detents)
                    .kodosiSheet()
            }
        }
    }

    private struct FactSheet<Content: View>: View {
        @Environment(\.theme) private var theme
        @Environment(\.dismiss) private var dismiss
        let title: Text
        let identifier: String
        @ContentBuilder let content: () -> Content

        var body: some View {
            NavigationStack {
                content()
                    .lineLimit(nil)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .background(theme.colors.surface)
                    .navigationTitle(title)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            IconButton(title: "Done", bundle: .module, symbol: .close, identifier: "\(identifier).done", size: 32) {
                                dismiss()
                            }
                        }
                        .sharedBackgroundVisibility(.hidden)
                    }
            }
        }
    }
#endif
