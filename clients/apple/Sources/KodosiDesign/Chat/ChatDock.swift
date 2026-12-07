import KodosiBridge
import SwiftUI

public extension EnvironmentValues {
    @Entry var meetingUsesMicrophone = false
}

struct ChatDock<ModelKey: View>: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatTakesKeys) private var takesKeys
    @Environment(\.meetingUsesMicrophone) private var meetingUsesMicrophone
    @Bindable var chat: SessionChat
    let agent: AgentKind
    let names: [String]
    var focused: FocusState<Bool>.Binding
    let modelKey: (_ model: String, _ effort: String?, _ open: Binding<Bool>) -> ModelKey
    let goOn: (() -> Void)?
    let showTerminal: () -> Void
    let find: () -> Void
    let sent: () -> Void
    @State private var sends = 0
    @State private var selection: TextSelection?
    /// Words came into the draft from outside its field, and the person goes on after them.
    @State private var continues = false
    @State private var picked = 0
    @State private var modelOpen = false
    @State private var usageOpen = false
    @State private var settingsOpen = false
    @State private var talk = ChatTalk()
    @State private var mentioning = ProjectMentionCompletion()

    private var stops: Bool {
        chat.working && !chat.unsent
    }

    private var suggestions: [ChatCommand] {
        ChatCommandMatch.commands(chat.commands, for: chat.draft)
    }

    private var mentions: [ProjectMention] {
        guard suggestions.isEmpty else { return [] }
        return mentioning.suggestions(in: mentionPrefix, focused: focused.wrappedValue, targets: chat.peers.map(ProjectMention.init(peer:)))
    }

    private var mentionCaret: String.Index? {
        ProjectMentionCompletion.caret(in: chat.draft, selection: selection)
    }

    private var mentionPrefix: String {
        mentionCaret.map { String(chat.draft[..<$0]) } ?? ""
    }

    private var placeholder: String {
        chat.question != nil ? String(localized: "Or say what to do instead", bundle: .module)
            : String(localized: "Message \(agent.label)", bundle: .module)
    }

    var body: some View {
        let ask = chat.asks.first
        let away = chat.chat != nil && chat.state == .away
        let tasks = chat.tasks.contains { $0.state != .done } ? chat.tasks : []
        let helpers = chat.items.workingHelpers
        let waiting = chat.queued.filter { !$0.starting }
        VStack(alignment: .leading, spacing: 8) {
            if !tasks.isEmpty {
                ChatTasks(tasks: tasks).transition(AnyTransition.rise)
            }
            if !helpers.isEmpty {
                ChatHelpers(helpers: helpers, agent: agent).transition(AnyTransition.rise)
            }
            ForEach(waiting) { queued in
                ChatQueuedRow(chat: chat, queued: queued, agent: agent, showTerminal: showTerminal).transition(AnyTransition.rise)
            }
            if let ask {
                ChatAskCard(chat: chat, ask: ask, agent: agent).id(ask.id).transition(AnyTransition.rise)
                    .layoutPriority(1)
            } else if let goOn, !chat.working {
                Button(action: goOn) { Text("Continue", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("chat.continue")
                    .transition(AnyTransition.rise)
            }
            if let failure = chat.failure {
                ChatDockFailure(text: Text(failure))
            }
            DraftAttachmentError(chat.attachments).accessibilityIdentifier("chat.refusal")
            if away {
                Text("No agent runs in this session", bundle: .module)
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                    .frame(maxWidth: .infinity).padding(.vertical, 10)
                    .accessibilityIdentifier("chat.away")
                    .transition(.opacity)
            } else {
                let suggestions = suggestions
                let mentions = mentions
                if !suggestions.isEmpty {
                    ChatCommandList(commands: suggestions, picked: $picked, choose: choose)
                        .transition(AnyTransition.rise)
                } else if !mentions.isEmpty {
                    ProjectMentionSuggestions(
                        suggestions: mentions, highlighted: mentioning.current(in: mentions), identifier: "chat.mention",
                        pick: mention, handOff: handOff,
                    )
                    .transition(AnyTransition.rise)
                }
                ChatTalkArea(talk: talk, chat: chat, stop: stopTalking, edit: edit, send: send) { composer }
            }
        }
        .padding(.horizontal, 10).padding(.top, 4).padding(.bottom, 8)
        .chatColumn()
        .animation(theme.motion.spring, value: tasks.isEmpty)
        .animation(theme.motion.spring, value: helpers.map(\.id))
        .animation(theme.motion.spring, value: waiting.map(\.id))
        .animation(theme.motion.spring, value: ask?.id)
        .animation(theme.motion.fade, value: chat.state)
        .animation(theme.motion.fade, value: chat.failure)
        .animation(theme.motion.fade, value: chat.attachments.refusal)
        .animation(theme.motion.snappy, value: chat.attachments.pictures.map(\.id))
        .animation(theme.motion.snappy, value: chat.attachments.files.map(\.id))
        .animation(theme.motion.snappy, value: chat.attachments.preparing)
        .animation(theme.motion.snappy, value: stops)
        .animation(theme.motion.snappy, value: chat.unsent)
        .animation(theme.motion.hover, value: focused.wrappedValue)
        .animation(theme.motion.snappy, value: suggestions.isEmpty)
        .animation(theme.motion.snappy, value: mentions.map(\.id))
        .onChange(of: chat.draft) { _, _ in picked = 0 }
        .onChange(of: mentioning.query(in: mentionPrefix, focused: focused.wrappedValue)) { mentioning.queryChanged() }
        .onChange(of: chat.drafted) {
            if focused.wrappedValue {
                selection = TextSelection(insertionPoint: chat.draft.endIndex)
            } else {
                continues = true
                if takesKeys {
                    focused.wrappedValue = true
                }
            }
        }
        .onChange(of: focused.wrappedValue) { _, focused in
            guard focused, continues else { return }
            continues = false
            // AppKit selects the whole text of a field that it focuses, and the next key would replace it.
            Task { selection = TextSelection(insertionPoint: chat.draft.endIndex) }
        }
        .talking(talk, in: chat) {
            sends += 1
            sent()
        }
        .task { await talk.findAvailable() }
        #if os(iOS)
            .sensoryFeedback(.impact(weight: .light), trigger: sends)
            .onChange(of: ask?.id) { _, id in
                if id != nil, !chat.typed {
                    focused.wrappedValue = false
                }
            }
        #endif
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let quote = chat.quote {
                HStack(alignment: .top, spacing: 8) {
                    Image(icon: .quote).font(mac: 10, ios: .caption).foregroundStyle(theme.colors.accent)
                        .padding(.top, 2).accessibilityHidden(true)
                    Text(verbatim: quote).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(2)
                    Spacer(minLength: 4)
                    IconButton(title: "Remove", bundle: .module, symbol: .close, identifier: "chat.quote.remove", size: 22) {
                        chat.quote = nil
                    }
                }
                .padding(.horizontal, 9).padding(.vertical, 6)
                .well(Radius.sm)
                .overlay(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 1).fill(theme.colors.accent).frame(width: 2)
                        .padding(.vertical, 4)
                }
                .padding(.horizontal, 8).padding(.top, 7)
            }
            if !chat.attachments.isEmpty {
                ChatDraftFiles(chat.attachments, identifier: "chat").transition(AnyTransition.rise)
            }
            field
            keys
        }
        .composerField(focused: focused.wrappedValue)
        #if os(macOS)
            .dropDestination(for: String.self, isEnabled: chat.canWrite && !focused.wrappedValue) { words, _ in
                guard chat.canWrite, words.count == 1, let text = words.first, !text.isEmpty else { return }
                chat.write(text)
            }
        #endif
    }

    private var field: some View {
        TextField(placeholder, text: $chat.draft, selection: $selection, axis: .vertical)
            .textFieldStyle(.plain)
            .tint(theme.colors.accent)
            .lineLimit(1 ... 8)
        #if os(macOS)
            .appTextStyle(.callout)
        #else
            .appTextStyle(.body)
        #endif
            .foregroundStyle(theme.colors.ink)
            .focused(focused)
            .padding(.horizontal, 10).padding(.top, 7).padding(.bottom, 4)
            .disabled(!chat.canWrite)
            .onKeyPress(.return, phases: .down) { press in
                if press.modifiers.isDisjoint(with: [.shift, .option]) {
                    if !complete() {
                        send()
                    }
                } else {
                    breakLine()
                }
                return .handled
            }
            .onKeyPress(.tab) { complete() ? .handled : .ignored }
            .onKeyPress(.upArrow) { move(-1) }
            .onKeyPress(.downArrow) { move(1) }
            .onKeyPress(.escape) {
                mentioning.dismiss(in: mentionPrefix, focused: focused.wrappedValue) ? .handled : .ignored
            }
            .accessibilityIdentifier("chat.input")
        #if os(macOS)
            .pastesFiles(chat.attachments, focused: focused.wrappedValue && chat.canWrite)
        #endif
    }

    private var keys: some View {
        HStack(spacing: 4) {
            #if os(iOS)
                ChatAttachKey(chat.attachments, enabled: chat.canWrite, identifier: "chat.attach")
            #endif
            ChatFactKeys(facts: chat.facts, modelKey: modelKey, modelOpen: $modelOpen, usageOpen: $usageOpen,
                         settings: chat.commands.contains { $0.opens == .settings } ? chat : nil,
                         settingsOpen: $settingsOpen)
            if stops {
                StopKey { chat.stop() }
                    .tip(Text("Stop", bundle: .module))
                    .accessibilityIdentifier("chat.stop")
                    .transition(AnyTransition.pop)
            } else if !chat.unsent, talk.available {
                TalkKey(enabled: chat.canWrite && !meetingUsesMicrophone, action: startTalking)
                    .transition(AnyTransition.pop)
            } else {
                SendKey(enabled: chat.sendable, action: send)
                    .tip(Text("Send", bundle: .module))
                    .accessibilityLabel(Text("Send", bundle: .module))
                    .accessibilityIdentifier("chat.send")
                    .transition(AnyTransition.pop)
            }
        }
        .background {
            if !chat.items.isEmpty, takesKeys {
                Button(action: find) { EmptyView() }
                    .keyboardShortcut("f", modifiers: .command)
                    .hidden()
            }
        }
    }

    private func startTalking() {
        guard !meetingUsesMicrophone else { return }
        focused.wrappedValue = false
        talk.begin(in: chat, names: [agent.label] + names)
    }

    private func stopTalking() {
        talk.end()
        #if os(macOS)
            Task { focused.wrappedValue = true }
        #endif
    }

    private func edit() {
        talk.end()
        Task { focused.wrappedValue = true }
    }

    private func breakLine() {
        var draft = chat.draft
        let end = draft.endIndex ..< draft.endIndex
        let range = if case let .selection(range)? = selection?.indices, range.upperBound <= draft.endIndex {
            range
        } else {
            end
        }
        let offset = draft.distance(from: draft.startIndex, to: range.lowerBound)
        draft.replaceSubrange(range, with: "\n")
        chat.draft = draft
        selection = TextSelection(insertionPoint: draft.index(draft.startIndex, offsetBy: offset + 1))
    }

    private func send() {
        guard chat.sendable else { return }
        if chat.quote == nil, let control = chat.control(of: chat.draft) {
            chat.draft = ""
            open(control)
            return
        }
        guard chat.submit() else { return }
        mentioning.sent()
        sends += 1
        sent()
    }

    private func mention(_ target: ProjectMention) {
        guard let caret = mentionCaret else { return }
        let pick = ProjectMentions.completion(in: chat.draft, at: caret, with: target)
        chat.draft = pick.text
        selection = TextSelection(insertionPoint: chat.draft.index(chat.draft.startIndex, offsetBy: pick.offset))
        _ = mentioning.dismiss(in: String(chat.draft.prefix(pick.offset)), focused: focused.wrappedValue)
        focused.wrappedValue = true
    }

    private func handOff(_ target: ProjectMention) {
        guard let peer = chat.peers.first(where: { $0.terminal == target.id }), let caret = mentionCaret else { return }
        if let at = chat.draft[..<caret].lastIndex(of: "@") {
            chat.draft.removeSubrange(at ..< caret)
        }
        mentioning.sent()
        chat.handOff(peer)
        sends += 1
        sent()
    }

    private func open(_ control: ChatControl) {
        switch control {
        case .model: modelOpen = true
        case .usage: usageOpen = true
        case .settings: settingsOpen = true
        }
    }

    private func move(_ step: Int) -> KeyPress.Result {
        let count = suggestions.count
        guard count > 0 else {
            return mentioning.move(by: step, in: mentions) ? .handled : .ignored
        }
        picked = (min(picked, count - 1) + step + count) % count
        return .handled
    }

    private func complete() -> Bool {
        let suggestions = suggestions
        guard !suggestions.isEmpty else {
            guard let target = mentioning.current(in: mentions) else { return false }
            mention(target)
            return true
        }
        let command = suggestions[min(picked, suggestions.count - 1)]
        guard chat.draft != "/\(command.name)" else { return false }
        choose(command)
        return true
    }

    private func choose(_ command: ChatCommand) {
        picked = 0
        if let control = command.opens {
            chat.draft = ""
            open(control)
        } else {
            let draft = "/\(command.name) "
            chat.draft = draft
            selection = TextSelection(insertionPoint: draft.endIndex)
            focused.wrappedValue = true
        }
    }
}

public struct DraftAttachmentError: View {
    let attachments: DraftAttachments

    public init(_ attachments: DraftAttachments) {
        self.attachments = attachments
    }

    public var body: some View {
        if let refusal = attachments.refusal {
            let words = switch refusal {
            case .unreadable: Text("Kodosi cannot read this picture.", bundle: .module)
            case .full: Text("A message takes up to \(DraftAttachments.mostFiles) files, \(DraftAttachments.mostBytes >> 20) MB in all.", bundle: .module)
            case let .said(words): Text(verbatim: words)
            }
            ChatDockFailure(text: words)
        }
    }
}

private struct ChatDockFailure: View {
    @Environment(\.theme) private var theme
    let text: Text

    var body: some View {
        HStack(spacing: 7) {
            Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
            text.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(2)
        }
        .padding(.leading, 6)
        .transition(.opacity)
    }
}

struct ChatHelper: Identifiable, Equatable {
    let id: String
    let kind: String
    let task: String
    let steps: Int
    let doing: ChatStep?
    let said: String
}

extension [ChatItem] {
    var workingHelpers: [ChatHelper] {
        compactMap { item in
            guard case let .tool(tool) = item.body, tool.kind == .agent, tool.state == .running else { return nil }
            guard case let .agent(kind, steps, doing, said, _)? = tool.detail else {
                return ChatHelper(id: item.id, kind: "", task: tool.target, steps: 0, doing: nil, said: "")
            }
            return ChatHelper(id: item.id, kind: kind, task: tool.target, steps: steps, doing: doing, said: said)
        }
    }
}

private struct ChatHelpers: View {
    @Environment(\.theme) private var theme
    let helpers: [ChatHelper]
    let agent: AgentKind
    @State private var open = true
    @State private var saying: Set<String> = []

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button { open.toggle() } label: {
                HStack(spacing: 7) {
                    Image(icon: .agents).font(mac: 10, ios: .caption, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
                    Text("\(helpers.count) helpers work", bundle: .module).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
                }
                .controlHeight(22).touchTarget(Rectangle())
            }
            .buttonStyle(.plain)
            .help(open ? Text("Hide the helpers", bundle: .module) : Text("Show the helpers", bundle: .module))
            .accessibilityHint(open ? Text("Hide the helpers", bundle: .module) : Text("Show the helpers", bundle: .module))
            .accessibilityIdentifier("chat.helpers")
            if open {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(helpers) { helper in
                        ChatHelperLine(helper: helper, agent: agent, says: saying.contains(helper.id)) {
                            if saying.remove(helper.id) == nil {
                                saying.insert(helper.id)
                            }
                        }
                    }
                }
                .padding(.leading, 2).padding(.bottom, 6)
                .transition(AnyTransition.unfold)
            }
        }
        .padding(.horizontal, 10).padding(.vertical, 2)
        .background { BezelBackground(shape: RoundedRectangle(cornerRadius: 13, style: .continuous), fill: theme.colors.raised, bezel: .quiet) }
        .animation(theme.motion.snappy, value: open)
        .animation(theme.motion.snappy, value: saying)
    }
}

private struct ChatHelperLine: View {
    @Environment(\.theme) private var theme
    let helper: ChatHelper
    let agent: AgentKind
    let says: Bool
    let press: () -> Void

    var body: some View {
        Button(action: press) {
            HStack(alignment: .top, spacing: 8) {
                AgentMark(kind: agent, size: 18, activity: .working).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    title
                    if helper.doing != nil || helper.steps > 0 {
                        HStack(spacing: 6) {
                            if let doing = helper.doing {
                                StepSymbol(kind: doing.kind)
                                Text(verbatim: doing.target).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted)
                                    .lineLimit(1).truncationMode(.middle)
                            }
                            Text("\(helper.steps) steps", bundle: .module).appTextStyle(.caption).fontWeight(.regular)
                                .foregroundStyle(theme.colors.inkFaint).monospacedDigit().fixedSize()
                        }
                    }
                    if says, !helper.said.isEmpty {
                        AgentLines(text: helper.said).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                            .lineLimit(6).padding(.top, 2)
                            .transition(.opacity)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(says ? Text("Hide what the helper said", bundle: .module) : Text("Show what the helper said", bundle: .module))
        .accessibilityElement(children: .combine)
        .accessibilityHint(says ? Text("Hide what the helper said", bundle: .module) : Text("Show what the helper said", bundle: .module))
    }

    private var title: some View {
        HStack(spacing: 0) {
            if !helper.kind.isEmpty {
                Text(verbatim: helper.kind).fontWeight(.semibold).foregroundStyle(theme.colors.ink).fixedSize()
            }
            if !helper.task.isEmpty {
                Text(verbatim: helper.kind.isEmpty ? helper.task : " \(helper.task)")
                    .foregroundStyle(helper.kind.isEmpty ? theme.colors.ink : theme.colors.inkMuted)
                    .truncationMode(.tail)
            }
        }
        .appTextStyle(.footnote)
        .lineLimit(1)
    }
}

enum ChatFactsForm {
    case whole
    case short
    case tight
    case least
}

private struct ChatFactKeys<ModelKey: View>: View {
    @Environment(\.theme) private var theme
    let facts: ChatFacts
    let modelKey: (_ model: String, _ effort: String?, _ open: Binding<Bool>) -> ModelKey
    @Binding var modelOpen: Bool
    @Binding var usageOpen: Bool
    let settings: SessionChat?
    @Binding var settingsOpen: Bool

    var body: some View {
        ViewThatFits(in: .horizontal) {
            keys(.whole).fixedSize()
            keys(.short).fixedSize()
            keys(.tight).fixedSize()
            keys(.least)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .lineLimit(1)
        .monospacedDigit()
    }

    private var hasUsage: Bool {
        facts.context != nil || !facts.limits.isEmpty || (facts.cost ?? 0) > 0 || facts.credits != nil
    }

    private var usageAlert: UsageLevel {
        let levels = [facts.context?.level, facts.credits?.level].compactMap(\.self) + facts.limits.map(\.level)
        if levels.contains(.reached) {
            return .reached
        }
        return levels.contains(.near) ? .near : .normal
    }

    private func keys(_ form: ChatFactsForm) -> some View {
        HStack(spacing: 0) {
            model(form)
            #if os(iOS)
                if form == .tight || form == .least {
                    if hasUsage || settings != nil {
                        compactControls
                    }
                } else {
                    if hasUsage {
                        ChatUsageKey(facts: facts, open: $usageOpen, form: form).fixedSize().layoutPriority(1)
                    }
                    if let settings {
                        ChatSettingsKey(chat: settings, open: $settingsOpen).fixedSize().layoutPriority(1)
                    }
                }
            #else
                if hasUsage {
                    ChatUsageKey(facts: facts, open: $usageOpen, form: form).fixedSize().layoutPriority(1)
                }
                if let settings {
                    ChatSettingsKey(chat: settings, open: $settingsOpen).fixedSize().layoutPriority(1)
                }
            #endif
            if facts.background > 0 {
                background.fixedSize().layoutPriority(1)
            }
        }
    }

    #if os(iOS)
        @ContentBuilder
        private var compactControls: some View {
            let alert = usageAlert
            Menu {
                if hasUsage {
                    Button { usageOpen = true } label: {
                        Label { Text("Usage", bundle: .module) } icon: { Image(icon: .cost) }
                    }
                }
                if let settings {
                    Button {
                        settings.askSettings()
                        settingsOpen = true
                    } label: {
                        Label { Text("Settings", bundle: .module) } icon: { Image(icon: .settings) }
                    }
                }
            } label: {
                Image(icon: .menu).font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(theme.colors.inkMuted)
                    .frame(width: 28, height: 28)
                    .overlay(alignment: .topTrailing) {
                        if alert != .normal {
                            Circle().fill(alert.color(theme.colors)).frame(width: 6, height: 6)
                                .offset(x: -3, y: 4).allowsHitTesting(false)
                        }
                    }
                    .touchTarget()
            }
            .menuStyle(.button)
            .buttonStyle(PressScaleStyle())
            .accessibilityLabel(Text("More", bundle: .module))
            .factSheet(Text("Usage", bundle: .module), isPresented: $usageOpen, detents: [.medium], identifier: "chat.usage") {
                ChatUsage(facts: facts).padding(16)
            }
            .factSheet(Text("Settings", bundle: .module), isPresented: $settingsOpen, detents: [.medium, .large], identifier: "chat.settings") {
                if let settings {
                    ChatSettings(chat: settings)
                }
            }
            .fixedSize().layoutPriority(1)
        }
    #endif

    @ContentBuilder private func model(_ form: ChatFactsForm) -> some View {
        if let model = facts.model {
            modelKey(model, facts.effort, $modelOpen)
                .environment(\.chatMode, facts.mode)
                .environment(\.chatFactsForm, form)
                .environment(\.chatModelOpen, modelOpen)
        } else if let mode = facts.mode {
            ChatModeLabel(mode: mode, named: form == .whole)
                .appTextStyle(.footnote).fontWeight(.medium)
                .foregroundStyle(theme.colors.inkMuted)
                .factKey()
        }
    }

    private var background: some View {
        Label { Text(verbatim: "\(facts.background)") } icon: { Image(icon: .sync) }
            .labelStyle(.titleAndIcon)
            .appTextStyle(.footnote).fontWeight(.medium)
            .foregroundStyle(theme.colors.inkMuted)
            .factKey()
            .tip(Text("\(facts.background) commands run in the background", bundle: .module))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text("\(facts.background) commands run in the background", bundle: .module))
    }
}

struct ChatModeLabel: View {
    let mode: ChatMode
    var named = true

    var body: some View {
        HStack(spacing: 4) {
            Image(icon: Self.symbol(mode)).font(mac: 11, ios: .footnote, weight: .semibold)
            if named {
                Text(verbatim: ChatWords.mode(mode))
            }
        }
        .help(Text(verbatim: ChatWords.mode(mode)))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: ChatWords.mode(mode)))
    }

    static func symbol(_ mode: ChatMode) -> KodosiIcon {
        switch mode {
        case .ask: AgentPermissions.ask.symbol
        case .auto: AgentPermissions.auto.symbol
        case .unrestricted: AgentPermissions.unrestricted.symbol
        case .edits: .edit
        case .plan: ChatWords.symbol(.plan)
        case .rules: .lock
        }
    }
}

public extension EnvironmentValues {
    /// The chat's message field may take the keyboard: on a Mac, while its tile is in view and not
    /// under the canvas.
    @Entry var chatTakesKeys = true
}

extension EnvironmentValues {
    @Entry var chatMode: ChatMode?
    @Entry var chatFactsForm = ChatFactsForm.whole
    @Entry var chatModelOpen = false
}

private struct ChatUsageKey: View {
    @Environment(\.theme) private var theme
    let facts: ChatFacts
    @Binding var open: Bool
    let form: ChatFactsForm

    #if os(iOS)
        private static let ring: CGFloat = 14
    #else
        private static let ring: CGFloat = 12
    #endif

    private var credits: String? {
        guard facts.context == nil, facts.limits.isEmpty, (facts.cost ?? 0) <= 0, let used = facts.credits?.used else { return nil }
        return String(localized: "AI credits: \(ChatWords.credits(used))", bundle: .module)
    }

    var body: some View {
        Button { open.toggle() } label: {
            HStack(spacing: form == .least ? 5 : 8) {
                if let context = facts.context {
                    let percent = context.used
                    meter(used: percent, level: context.level) {
                        form == .whole ? Text("\(percent)% context", bundle: .module) : Text(verbatim: "\(percent)%")
                    }
                    .animation(theme.motion.snappy, value: percent)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text("Context: \(percent)% used", bundle: .module))
                }
                if let limit = UsageLimit.nearest(of: facts.limits) {
                    meter(used: limit.used, level: limit.level) {
                        form == .whole ? Text("\(limit.window) \(limit.used)%", bundle: .module) : Text(verbatim: "\(limit.used)%")
                    }
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text(verbatim: limit.spoken))
                }
                if facts.context == nil, facts.limits.isEmpty, let cost = facts.cost, cost > 0 {
                    Text(verbatim: ChatWords.cost(cost))
                } else if let credits {
                    Text(verbatim: credits)
                }
            }
            .appTextStyle(.footnote)
            .fontWeight(.medium)
        }
        .buttonStyle(.factKey(open: open))
        #if os(iOS)
            .factSheet(Text("Usage", bundle: .module), isPresented: $open, detents: [.medium], identifier: "chat.usage") {
                ChatUsage(facts: facts).padding(20)
            }
        #else
            .kodosiPopover(isPresented: $open, arrowEdge: .top, alignment: .leading) {
                ChatUsage(facts: facts)
            }
        #endif
            .help(Text("Usage", bundle: .module))
            .accessibilityLabel(Text("Usage", bundle: .module))
            .accessibilityValue(Text(verbatim: credits ?? ""))
            .accessibilityIdentifier("chat.usage.key")
    }

    private func meter(used: Int, level: UsageLevel, words: () -> Text) -> some View {
        HStack(spacing: 4) {
            UsageRing(used: used, level: level, lineWidth: 2).frame(width: Self.ring, height: Self.ring)
            if form != .least {
                words().foregroundStyle(level == .normal ? AnyShapeStyle(.primary) : AnyShapeStyle(level.color(theme.colors)))
            }
        }
    }
}

public struct ChatModelFace: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatMode) private var mode
    @Environment(\.chatFactsForm) private var form
    @Environment(\.chatModelOpen) private var open
    let models: AgentModels?
    let model: String
    let effort: String?
    let opens: Bool

    public init(models: AgentModels?, model: String, effort: String?, opens: Bool = false) {
        self.models = models
        self.model = model
        self.effort = effort
        self.opens = opens
    }

    public var title: String {
        Self.name(of: model, in: models)
    }

    public var body: some View {
        let levels = models?.efforts(for: model) ?? []
        HStack(spacing: 6) {
            Text(verbatim: title).lineLimit(1).frame(maxWidth: form == .tight ? 96 : nil)
            if let effort {
                if let level = levels.firstIndex(where: { $0.id == effort }) {
                    EffortBars(level: level, count: levels.count, height: 10, width: 2)
                        .help(Text(verbatim: levels[level].label))
                } else if form != .least {
                    Text(verbatim: effort)
                }
            }
            if let mode {
                ChatModeLabel(mode: mode, named: form == .whole)
            }
            if opens {
                Image(icon: .chevronDown).font(scaled: 8, weight: .bold)
                    .foregroundStyle(open ? theme.colors.accentStrong : theme.colors.inkFaint)
                    .rotationEffect(.degrees(open ? 180 : 0))
            }
        }
        .appTextStyle(.footnote)
        .fontWeight(.medium)
    }

    static func name(of model: String, in models: AgentModels?) -> String {
        guard let models else { return model }
        if let known = models.models.first(where: { $0.id == model }) {
            return known.label
        }
        let parts = model.prefix { $0 != "[" }.split(separator: "-").map(String.init)
        for known in models.models {
            guard let at = parts.firstIndex(of: known.id) else { continue }
            let version = parts[(at + 1)...].prefix { $0.count <= 2 && $0.allSatisfy(\.isNumber) }
            return version.isEmpty ? known.label : "\(known.label) \(version.joined(separator: "."))"
        }
        return model
    }
}
