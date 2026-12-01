import KodosiBridge
import SwiftUI

/// What sits below the conversation: the agent's task list, the subagents working for it, queued
/// messages, the agent's question, and the composer, which holds the facts of the session beside
/// its keys. A person can also talk in place of the composer; `names` are the words that talking
/// should spell right.
struct ChatDock<ModelKey: View>: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatTakesKeys) private var takesKeys
    @Bindable var chat: SessionChat
    let agent: AgentKind
    let names: [String]
    var focused: FocusState<Bool>.Binding
    let modelKey: (_ model: String, _ effort: String?, _ open: Binding<Bool>) -> ModelKey
    let goOn: (() -> Void)?
    let showTerminal: () -> Void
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
    @State private var canTalk = ChatTalk.available ?? false
    @State private var mentioning = ProjectMentionCompletion()

    private var stops: Bool {
        chat.working && !chat.unsent
    }

    private var suggestions: [ChatCommand] {
        ChatCommandMatch.commands(chat.commands, for: chat.draft)
    }

    /// The agents of other terminals that fit the name after an `@` in the draft, unless a command
    /// fits the draft.
    private var mentions: [ProjectMention] {
        guard suggestions.isEmpty else { return [] }
        return mentioning.suggestions(in: chat.draft, focused: focused.wrappedValue, targets: chat.peers.map(ProjectMention.init(peer:)))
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
        VStack(alignment: .leading, spacing: 8) {
            if !tasks.isEmpty {
                ChatTasks(tasks: tasks).transition(AnyTransition.rise)
            }
            if !helpers.isEmpty {
                ChatHelpers(helpers: helpers, agent: agent).transition(AnyTransition.rise)
            }
            ForEach(chat.queued) { queued in
                ChatQueuedRow(chat: chat, queued: queued, agent: agent, showTerminal: showTerminal).transition(AnyTransition.rise)
            }
            if let ask {
                // Give the prompt card layout priority so a growing composer does not squeeze it.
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
            if let refusal = chat.refusal {
                ChatDockFailure(text: Self.words(of: refusal))
                    .accessibilityIdentifier("chat.picture.refusal")
            }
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
        .animation(theme.motion.spring, value: chat.queued.map(\.id))
        .animation(theme.motion.spring, value: ask?.id)
        .animation(theme.motion.fade, value: chat.state)
        .animation(theme.motion.fade, value: chat.failure)
        .animation(theme.motion.fade, value: chat.refusal)
        .animation(theme.motion.snappy, value: chat.pictures.map(\.id))
        .animation(theme.motion.snappy, value: chat.preparing)
        .animation(theme.motion.snappy, value: stops)
        .animation(theme.motion.snappy, value: chat.unsent)
        .animation(theme.motion.hover, value: focused.wrappedValue)
        .animation(theme.motion.snappy, value: suggestions.isEmpty)
        .animation(theme.motion.snappy, value: mentions.map(\.id))
        .onChange(of: chat.draft) { _, _ in picked = 0 }
        .onChange(of: mentioning.query(in: chat.draft, focused: focused.wrappedValue)) { mentioning.queryChanged() }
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
        .task { canTalk = await ChatTalk.findAvailable() }
        #if os(iOS)
            .sensoryFeedback(.impact(weight: .light), trigger: sends)
            // Dismiss the keyboard when a new prompt arrives so it stays visible.
            .onChange(of: ask?.id) { _, id in
                if id != nil, !chat.typed {
                    focused.wrappedValue = false
                }
            }
        #endif
    }

    /// One object: the pictures of the next message, its words, and a row of keys under them, with
    /// the facts of the session at the start and what sends the message at the end.
    private var composer: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !chat.pictures.isEmpty || chat.preparing > 0 {
                ChatDraftPictures(chat: chat).transition(AnyTransition.rise)
            }
            field
            keys
        }
        .composerField(focused: focused.wrappedValue)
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
                _ = mentioning.dismiss(in: chat.draft, focused: focused.wrappedValue)
                return .handled
            }
            .accessibilityIdentifier("chat.input")
        #if os(macOS)
            .modifier(ChatPicturePaste(chat: chat, focused: focused.wrappedValue))
        #endif
    }

    private var keys: some View {
        HStack(spacing: 6) {
            ChatFactKeys(facts: chat.facts, modelKey: modelKey, modelOpen: $modelOpen, usageOpen: $usageOpen,
                         settings: chat.commands.contains { $0.opens == .settings } ? chat : nil,
                         settingsOpen: $settingsOpen)
            #if os(iOS)
                ChatPictureKey(chat: chat)
            #endif
            if canTalk {
                TalkKey(enabled: chat.canWrite, action: startTalking)
                    .transition(AnyTransition.pop)
            }
            if stops {
                StopKey { chat.stop() }
                    .tip(Text("Stop", bundle: .module))
                    .accessibilityIdentifier("chat.stop")
                    .transition(AnyTransition.pop)
            } else {
                SendKey(enabled: chat.sendable, action: send)
                    .tip(Text("Send", bundle: .module))
                    .accessibilityLabel(Text("Send", bundle: .module))
                    .accessibilityIdentifier("chat.send")
                    .transition(AnyTransition.pop)
            }
        }
    }

    private static func words(of refusal: ChatDraftPicture.Refusal) -> Text {
        switch refusal {
        case .unreadable: Text("Kodosi cannot read this picture.", bundle: .module)
        case .full: Text("A message takes up to \(ChatDraftPicture.most) pictures, \(ChatDraftPicture.mostBytes >> 20) MB in all.",
                         bundle: .module)
        case let .unsent(words): Text(words)
        }
    }

    /// Talking continues the words that the person typed, which go out with the first message.
    private func startTalking() {
        focused.wrappedValue = false
        talk.begin(in: chat, names: [agent.label] + names)
    }

    /// Ends talking; the words that did not go out wait in the composer. On the Mac, typing goes on
    /// from them at once, as there is no keyboard to open.
    private func stopTalking() {
        talk.end()
        #if os(macOS)
            Task { focused.wrappedValue = true }
        #endif
    }

    /// Ends talking and opens the words that did not go out for typing.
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
        if let control = chat.control(of: chat.draft) {
            chat.draft = ""
            open(control)
            return
        }
        guard chat.submit() else { return }
        mentioning.sent()
        sends += 1
        sent()
    }

    /// Names the agent in the draft in place of the words after its `@`.
    private func mention(_ target: ProjectMention) {
        mentioning.pick(target, in: &chat.draft)
        selection = TextSelection(insertionPoint: chat.draft.endIndex)
        focused.wrappedValue = true
    }

    /// Hands the agent's work over in place of naming it: the words after its `@` go.
    private func handOff(_ target: ProjectMention) {
        guard let peer = chat.peers.first(where: { $0.terminal == target.id }) else { return }
        if let at = chat.draft.lastIndex(of: "@") {
            chat.draft = String(chat.draft[..<at])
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

    /// Return and Tab take the picked command while the draft is a part of its name, or the
    /// highlighted agent after an `@`.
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

    /// A command that a control of the chat does opens that control, and another goes into the
    /// draft, where a person adds what it takes.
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

/// A line under the conversation that says what went wrong, by a caution dot.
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

/// A helper that the agent started for a part of its work and that works now.
struct ChatHelper: Identifiable, Equatable {
    let id: String
    /// The helper's kind, as the agent names it.
    let kind: String
    let task: String
    let steps: Int
    let doing: ChatStep?
    let said: String
}

extension [ChatItem] {
    /// The helpers that work now, in the order that the agent started them. A helper that goes on
    /// after its turn is here until it ends.
    var workingHelpers: [ChatHelper] {
        compactMap { item in
            guard case let .tool(tool) = item.body, tool.kind == .agent, tool.state == .running else { return nil }
            guard case let .agent(kind, steps, doing, said)? = tool.detail else {
                return ChatHelper(id: item.id, kind: "", task: tool.target, steps: 0, doing: nil, said: "")
            }
            return ChatHelper(id: item.id, kind: kind, task: tool.target, steps: steps, doing: doing, said: said)
        }
    }
}

/// The helpers that work for the agent: each one's task, the step that it takes and how many it
/// took. A helper's row shows what it said last at a press.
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
                    Image(icon: .friends).font(mac: 10, ios: .caption, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
                    Text("\(helpers.count) helpers work", bundle: .module).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Image(icon: .chevronUp).font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(open ? 180 : 0)).foregroundStyle(theme.colors.inkFaint)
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
                Text(verbatim: helper.kind.isEmpty ? helper.task : " · \(helper.task)")
                    .foregroundStyle(helper.kind.isEmpty ? theme.colors.ink : theme.colors.inkMuted)
                    .truncationMode(.tail)
            }
        }
        .appTextStyle(.footnote)
        .lineLimit(1)
    }
}

/// How much of the facts shows in the room that they have.
enum ChatFactsForm {
    /// Each fact with its words.
    case whole
    /// The numbers without their words, and the mode as its sign.
    case short
    /// As short, with a long name of the model cut.
    case tight
    /// The meters without their numbers, and of the model's name what fits.
    case least
}

/// The facts of the session at the start of the composer's keys: the model with its effort and
/// mode, the use of the context and of the plan, the agent's own settings and the commands that
/// run in the background. They are quiet words on the composer's face, and a fact that opens
/// something is a key.
private struct ChatFactKeys<ModelKey: View>: View {
    @Environment(\.theme) private var theme
    let facts: ChatFacts
    let modelKey: (_ model: String, _ effort: String?, _ open: Binding<Bool>) -> ModelKey
    @Binding var modelOpen: Bool
    @Binding var usageOpen: Bool
    /// The chat whose agent has its own settings, which a key opens.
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

    private func keys(_ form: ChatFactsForm) -> some View {
        HStack(spacing: 0) {
            model(form)
            if facts.context != nil || !facts.limits.isEmpty || (facts.cost ?? 0) > 0 {
                ChatUsageKey(facts: facts, open: $usageOpen, form: form).fixedSize().layoutPriority(1)
            }
            if let settings {
                ChatSettingsKey(chat: settings, open: $settingsOpen).fixedSize().layoutPriority(1)
            }
            if facts.background > 0 {
                background.fixedSize().layoutPriority(1)
            }
        }
    }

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

/// The permission mode of the agent: its symbol and, where there is room, its word.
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
        case .rules: .tasks
        }
    }
}

public extension EnvironmentValues {
    /// The chat's message field may take the keyboard: on a Mac, while its tile is in view and not
    /// under the canvas.
    @Entry var chatTakesKeys = true
}

extension EnvironmentValues {
    /// The permission mode that the model key of a chat shows with the model.
    @Entry var chatMode: ChatMode?
    /// How much of the facts the composer has room for.
    @Entry var chatFactsForm = ChatFactsForm.whole
    /// The menu of the model key is open.
    @Entry var chatModelOpen = false
}

/// The context and the nearest limit of the agent's plan as two meters, which open all that the
/// agent reports of its use.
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
                if facts.context == nil, facts.limits.isEmpty, let cost = facts.cost {
                    Text(verbatim: ChatWords.cost(cost))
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
            .accessibilityIdentifier("chat.usage.key")
    }

    /// A ring that fills with the use and, while there is room, its number, which takes the color
    /// of a level that is near or reached.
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
    /// The face is the key of a menu that changes the model.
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
                Text(verbatim: "·").foregroundStyle(theme.colors.inkFaint).accessibilityHidden(true)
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

    /// Maps a full model ID (e.g. `claude-sonnet-4-5-20250929`) to a display name by matching
    /// a known short ID (e.g. `sonnet`) and joining 1-2 digit version segments (skipping dates).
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
