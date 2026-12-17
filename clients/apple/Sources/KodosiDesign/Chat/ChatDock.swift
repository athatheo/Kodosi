import KodosiBridge
import SwiftUI

public extension EnvironmentValues {
    @Entry var meetingUsesMicrophone = false
}

struct ChatDock<ModelKey: View>: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatTakesKeys) private var takesKeys
    @Environment(\.meetingUsesMicrophone) private var meetingUsesMicrophone
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.verticalSizeClass) private var height
    @Bindable var chat: SessionChat
    let agent: AgentKind
    let names: [String]
    let canChangeModel: Bool
    #if os(macOS)
        @Binding var focused: Bool
        @Binding var focusRequest: ComposerTextField.FocusRequest
    #else
        var focused: FocusState<Bool>.Binding
        @State private var editingReply: ChatTarget?
    #endif
    let modelKey: (_ model: String, _ effort: String?, _ open: Binding<Bool>) -> ModelKey
    let goOn: (() -> Void)?
    let showTerminal: () -> Void
    let find: () -> Void
    let sent: () -> Void
    @State private var sends = 0
    @State private var selection: TextSelection?
    #if os(macOS)
        @State private var caretUTF16: Int?
        @State private var caretRequest: (utf16: Int, token: Int)?
        @State private var caretToken = 0
    #endif
    @State private var continues = false
    @State private var picked: String?
    @State private var modelOpen = false
    @State private var usageOpen = false
    @State private var settingsOpen = false
    @State private var talk = ChatTalk()
    @State private var mentioning = ProjectMentionCompletion()

    private var stops: Bool {
        chat.working && (!chat.unsent || chat.question?.body == .terminal)
    }

    private var suggestions: [ChatCommand] {
        guard chat.question == nil, chat.quote == nil, !chat.literalDraft else { return [] }
        return ChatCommandMatch.commands(chat.commands, for: chat.draft)
    }

    private var mentionCaret: String.Index? {
        #if os(macOS)
            caretUTF16.flatMap { ProjectMentions.index(utf16Offset: $0, in: chat.draft) } ?? chat.draft.endIndex
        #else
            ProjectMentionCompletion.caret(in: chat.draft, selection: selection)
        #endif
    }

    private var isFieldFocused: Bool {
        #if os(macOS)
            focused
        #else
            focused.wrappedValue
        #endif
    }

    private var inline: Bool {
        height == .compact && isFieldFocused
    }

    private var mentionQuery: String? {
        #if os(macOS)
            mentioning.query(in: chat.draft, utf16Caret: caretUTF16 ?? chat.draft.utf16.count, focused: focused)
        #else
            mentioning.query(in: chat.draft, upTo: mentionCaret, focused: focused.wrappedValue)
        #endif
    }

    private func mentions(for query: String?) -> [ProjectMention] {
        guard let query else { return [] }
        return mentioning.suggestions(for: query, targets: chat.peers.map(ProjectMention.init(peer:)))
    }

    private var placeholder: String {
        if chat.question?.body == .terminal {
            return ""
        }
        return chat.question != nil ? String(localized: "Or say what to do instead", bundle: .module)
            : String(localized: "Message \(agent.label)", bundle: .module)
    }

    var body: some View {
        let ask = chat.displayedQuestion
        let away = chat.loaded && chat.state == .away
        let tasks = chat.tasks.contains { $0.state != .done } ? chat.tasks : []
        let helpers = chat.workingHelpers
        let waiting = chat.queued.filter { !$0.starting }
        let suggestions = suggestions
        let query = suggestions.isEmpty ? mentionQuery : nil
        let mentions = mentions(for: query)
        VStack(alignment: .leading, spacing: 8) {
            if !tasks.isEmpty || !helpers.isEmpty || !waiting.isEmpty {
                ChatDockActivity(chat: chat, agent: agent, tasks: tasks, helpers: helpers, waiting: waiting, showTerminal: showTerminal)
                    .frame(maxHeight: ask == nil ? 220 : 88)
                    .id(ObjectIdentifier(chat))
            }
            if let ask {
                ChatAskCard(chat: chat, ask: ask, agent: agent, showTerminal: showTerminal).id(ask.id).transition(AnyTransition.rise)
                    .disabled(!chat.canWrite)
                    .layoutPriority(1)
            } else if let goOn, !chat.working {
                Button(action: goOn) { Text("Continue", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("chat.continue")
                    .transition(AnyTransition.rise)
            }
            if let failure = chat.failure {
                HStack {
                    ChatDockFailure(text: Text(failure))
                    if chat.canReopen {
                        Button { chat.reopenIfNeeded() } label: { Text("Try again", bundle: .module) }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                    }
                }
            } else if let ask, chat.unconfirmedAnswer == ask {
                ChatDockFailure(text: chat.linked
                    ? Text("Your answer was not confirmed. Check before sending again.", bundle: .module)
                    : Text("Reconnecting", bundle: .module))
            }
            DraftAttachmentError(chat.attachments).accessibilityIdentifier("chat.refusal")
            if away {
                Text("No agent runs in this session", bundle: .module)
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                    .frame(maxWidth: .infinity).padding(.vertical, 10)
                    .accessibilityIdentifier("chat.away")
                    .transition(.opacity)
            } else {
                ComposerStack {
                    if !suggestions.isEmpty {
                        ChatCommandList(commands: suggestions, picked: $picked, choose: choose)
                            .transition(AnyTransition.rise.animation(theme.motion.snappy))
                    } else if !mentions.isEmpty {
                        ProjectMentionSuggestions(
                            suggestions: mentions, highlighted: mentioning.current(in: mentions), identifier: "chat.mention",
                            pick: mention, handOff: handOff,
                        )
                        .transition(AnyTransition.rise.animation(theme.motion.snappy))
                    }
                    ChatTalkArea(talk: talk, chat: chat, stop: stopTalking, edit: edit, send: send) { composer }
                }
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
        .onChange(of: chat.draft) { _, _ in picked = nil }
        .onChange(of: query) { mentioning.queryChanged() }
        .onChange(of: chat.drafted) {
            #if os(macOS)
                caretToken += 1
                caretRequest = (chat.draft.utf16.count, caretToken)
                requestFocus()
            #else
                if focused.wrappedValue {
                    selection = TextSelection(insertionPoint: chat.draft.endIndex)
                } else {
                    continues = true
                    if takesKeys {
                        focused.wrappedValue = true
                    }
                }
            #endif
        }
        #if !os(macOS)
        .onChange(of: focused.wrappedValue) { _, active in
            guard active, continues else { return }
            continues = false
            Task {
                if focused.wrappedValue { selection = TextSelection(insertionPoint: chat.draft.endIndex) }
            }
        }
        #endif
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
            #if os(iOS)
                let layout = inline ? AnyLayout(HStackLayout(alignment: .bottom, spacing: 4)) : AnyLayout(VStackLayout(spacing: 0))
                layout {
                    field
                    keys
                }
            #else
                field
                keys
            #endif
        }
        .composerField(focused: isFieldFocused)
        .animation(theme.motion.hover, value: isFieldFocused)
        #if os(macOS)
            .dropDestination(for: String.self, isEnabled: chat.canCompose && !focused) { words, _ in
                guard chat.canCompose, words.count == 1, let text = words.first, !text.isEmpty else { return }
                chat.write(text)
            }
        #endif
    }

    private var field: some View {
        #if os(macOS)
            ComposerTextField(
                text: $chat.draft,
                placeholder: placeholder,
                enabled: chat.canCompose,
                maxLines: 8,
                identifier: "chat.input",
                isFocused: focused,
                focusRequest: focusRequest,
                caretRequest: caretRequest,
                onFocusChange: { isFocused in
                    if focused != isFocused {
                        focused = isFocused
                    }
                },
                onCaretChange: { caretUTF16 = $0 },
                onSubmit: { [send] in
                    if !complete() {
                        send()
                    }
                },
                onTab: { complete() },
                onMove: { move($0) == .handled },
                onEscape: { mentioning.dismiss(query: mentionQuery) },
            )
            .padding(.horizontal, 10).padding(.top, 7).padding(.bottom, 4)
            .pastesFiles(chat.attachments, focused: focused && chat.canCompose)
        #else
            TextField(placeholder, text: $chat.draft, selection: $selection, axis: .vertical)
                .textFieldStyle(.plain)
                .tint(theme.colors.accent)
                .lineLimit(1 ... (inline ? 2 : 8))
                .appTextStyle(.body)
                .foregroundStyle(theme.colors.ink)
                .focused(focused)
                .task(id: editingReply) {
                    guard let reply = editingReply else { return }
                    editingReply = nil
                    if reply == chat.replyTarget { focused.wrappedValue = true }
                }
                .padding(.horizontal, 10).padding(.top, 7).padding(.bottom, 4)
                .disabled(!chat.canCompose)
                .onKeyPress(.return, phases: .down) { [send] press in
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
                    mentioning.dismiss(query: mentionQuery) ? .handled : .ignored
                }
                .accessibilityIdentifier("chat.input")
        #endif
    }

    private var keys: some View {
        HStack(spacing: 4) {
            ChatAttachKey(chat.attachments, enabled: chat.canCompose, identifier: "chat.attach")
                .id(ObjectIdentifier(chat.attachments))
            ChatFactKeys(facts: chat.facts, modelKey: modelKey, modelOpen: $modelOpen, usageOpen: $usageOpen,
                         settings: chat.commands.contains { $0.opens == .settings } ? chat : nil,
                         settingsOpen: $settingsOpen)
                .frame(maxWidth: inline ? nil : .infinity, alignment: .leading)
            if stops {
                if talk.available {
                    TalkKey(enabled: chat.canCompose && !meetingUsesMicrophone, action: startTalking)
                        .transition(AnyTransition.pop)
                }
                StopKey { chat.stop() }
                    .disabled(!chat.canWrite)
                    .tip(Text("Stop", bundle: .module))
                    .accessibilityIdentifier("chat.stop")
                    .transition(AnyTransition.pop)
            } else {
                if talk.available {
                    TalkKey(enabled: chat.canCompose && !meetingUsesMicrophone, action: startTalking)
                        .transition(AnyTransition.pop)
                }
                if chat.unsent || !talk.available {
                    SendKey(enabled: chat.sendable, action: send)
                        .tip(Text("Send", bundle: .module))
                        .accessibilityLabel(Text("Send", bundle: .module))
                        .accessibilityIdentifier("chat.send")
                        .transition(AnyTransition.pop)
                }
            }
        }
        .animation(theme.motion.snappy, value: stops)
        .animation(theme.motion.snappy, value: chat.unsent)
        .background {
            if !chat.isEmpty, takesKeys {
                Button(action: find) { EmptyView() }
                    .keyboardShortcut("f", modifiers: .command)
                    .hidden()
            }
        }
    }

    private func startTalking() {
        guard !meetingUsesMicrophone else { return }
        #if os(macOS)
            focusRequest.request(false)
        #else
            focused.wrappedValue = false
        #endif
        talk.begin(in: chat, names: [agent.label] + names)
    }

    private func stopTalking() {
        talk.end()
        #if os(macOS)
            requestFocus()
        #endif
    }

    #if os(macOS)
        private func requestFocus() {
            if takesKeys { focusRequest.request(true) }
        }
    #endif

    private func edit() {
        talk.end()
        #if os(macOS)
            requestFocus()
        #else
            editingReply = chat.replyTarget
        #endif
    }

    private func breakLine() {
        var draft = chat.draft
        let range = ProjectMentionCompletion.bounds(in: draft, selection: selection)
        let offset = draft.distance(from: draft.startIndex, to: range.lowerBound)
        draft.replaceSubrange(range, with: "\n")
        chat.draft = draft
        selection = TextSelection(insertionPoint: draft.index(draft.startIndex, offsetBy: offset + 1))
    }

    private var send: () -> Void {
        let target = chat.replyTarget
        return {
            guard let target, target == chat.replyTarget, chat.sendable else { return }
            submit()
        }
    }

    private func submit() {
        if let control = chat.control(of: chat.draft), open(control) {
            selection = nil
            chat.draft = ""
            return
        }
        selection = nil
        guard chat.submit() else { return }
        mentioning.sent()
        sends += 1
        sent()
        if width == .compact {
            #if os(macOS)
                focusRequest.request(false)
            #else
                focused.wrappedValue = false
            #endif
        }
    }

    private func mention(_ target: ProjectMention) {
        guard let caret = mentionCaret else { return }
        let pick = ProjectMentions.completion(in: chat.draft, at: caret, with: target)
        chat.draft = pick.text
        #if os(macOS)
            caretToken += 1
            caretRequest = (pick.utf16Offset, caretToken)
            requestFocus()
        #else
            selection = TextSelection(insertionPoint: chat.draft.index(chat.draft.startIndex, offsetBy: pick.offset))
            focused.wrappedValue = true
        #endif
        let pickedIndex = chat.draft.index(chat.draft.startIndex, offsetBy: pick.offset)
        _ = mentioning.dismiss(query: ProjectMentions.query(in: chat.draft, upTo: pickedIndex))
    }

    private func handOff(_ target: ProjectMention) {
        guard let peer = chat.peers.first(where: { $0.terminal == target.id }),
              let caret = mentionCaret, chat.handOff(peer) else { return }
        let lower = chat.draft.index(caret, offsetBy: -42, limitedBy: chat.draft.startIndex) ?? chat.draft.startIndex
        if let at = chat.draft[lower ..< caret].lastIndex(of: "@") {
            chat.draft.removeSubrange(at ..< caret)
        }
        mentioning.sent()
        sends += 1
        sent()
    }

    private func open(_ control: ChatControl) -> Bool {
        switch control {
        case .model:
            guard canChangeModel, chat.facts.model != nil else { return false }
            modelOpen = true
        case .usage:
            guard chat.facts.hasUsage else { return false }
            usageOpen = true
        case .settings: settingsOpen = true
        }
        return true
    }

    private func move(_ step: Int) -> KeyPress.Result {
        let suggestions = suggestions
        let count = suggestions.count
        guard count > 0 else {
            return mentioning.move(by: step, in: mentions(for: mentionQuery)) ? .handled : .ignored
        }
        let index = suggestions.firstIndex { $0.id == picked } ?? 0
        picked = suggestions[(index + step + count) % count].id
        return .handled
    }

    private func complete() -> Bool {
        let suggestions = suggestions
        guard !suggestions.isEmpty else {
            guard let target = mentioning.current(in: mentions(for: mentionQuery)) else { return false }
            mention(target)
            return true
        }
        let command = suggestions.first { $0.id == picked } ?? suggestions[0]
        guard chat.draft != "/\(command.name)" else { return false }
        choose(command)
        return true
    }

    private func choose(_ command: ChatCommand) {
        guard chat.canCompose, chat.question == nil, chat.quote == nil, !chat.literalDraft, chat.commands.contains(command) else { return }
        picked = nil
        if let control = command.opens, chat.attachments.isEmpty, open(control) {
            chat.draft = ""
        } else {
            let draft = "/\(command.name) "
            chat.draft = draft
            #if os(macOS)
                caretToken += 1
                caretRequest = (draft.utf16.count, caretToken)
                requestFocus()
            #else
                selection = TextSelection(insertionPoint: draft.endIndex)
                focused.wrappedValue = true
            #endif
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

private struct ChatDockActivity: View {
    let chat: SessionChat
    let agent: AgentKind
    let tasks: [ChatTask]
    let helpers: [ChatHelper]
    let waiting: [ChatQueued]
    let showTerminal: () -> Void

    @State private var reading: String?
    @State private var tasksOpen = false
    @State private var helpersOpen = false
    @State private var saying: Set<String> = []

    var body: some View {
        ViewThatFits(in: .vertical) {
            rows.fixedSize(horizontal: false, vertical: true)
            SteadyScrollView { rows.scrollTargetLayout() }
                .scrollPosition(id: $reading)
                .defaultScrollAnchor(waiting.isEmpty ? .top : .bottom)
        }
    }

    private var rows: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !tasks.isEmpty {
                ChatTasks(tasks: tasks, open: $tasksOpen).transition(AnyTransition.rise)
            }
            if !helpers.isEmpty {
                ChatHelpers(helpers: helpers, agent: agent, open: $helpersOpen, saying: $saying).transition(AnyTransition.rise)
            }
            ForEach(waiting) { queued in
                ChatQueuedRow(chat: chat, queued: queued, agent: agent, showTerminal: showTerminal).transition(AnyTransition.rise)
            }
        }
    }
}

private struct ChatHelpers: View {
    @Environment(\.theme) private var theme
    let helpers: [ChatHelper]
    let agent: AgentKind
    @Binding var open: Bool
    @Binding var saying: Set<String>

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
        if helper.said.isEmpty {
            content.accessibilityElement(children: .combine)
        } else {
            Button(action: press) { content }
                .buttonStyle(.plain)
                .help(says ? Text("Hide what the helper said", bundle: .module) : Text("Show what the helper said", bundle: .module))
                .accessibilityElement(children: .combine)
                .accessibilityHint(says ? Text("Hide what the helper said", bundle: .module) : Text("Show what the helper said", bundle: .module))
        }
    }

    private var content: some View {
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
                        if helper.steps > 0 {
                            Text("\(helper.steps) steps", bundle: .module).appTextStyle(.caption).fontWeight(.regular)
                                .foregroundStyle(theme.colors.inkFaint).monospacedDigit().fixedSize()
                        }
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

    private var title: some View {
        HStack(spacing: 0) {
            if !helper.name.isEmpty {
                Text(verbatim: helper.name).fontWeight(.semibold).foregroundStyle(theme.colors.ink).layoutPriority(1)
            }
            if !helper.task.isEmpty {
                Text(verbatim: helper.name.isEmpty ? helper.task : " \(helper.task)")
                    .foregroundStyle(helper.name.isEmpty ? theme.colors.ink : theme.colors.inkMuted)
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

private extension ChatFacts {
    var hasUsage: Bool {
        context != nil || !limits.isEmpty || (cost ?? 0) > 0 || credits != nil
    }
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
        .lineLimit(1)
        .monospacedDigit()
        #if os(iOS)
            .factSheet(Text("Usage", bundle: .module), isPresented: $usageOpen, detents: [.medium], identifier: "chat.usage") {
                ChatUsage(facts: facts).padding(20)
            }
            .factSheet(Text("Settings", bundle: .module), isPresented: $settingsOpen, detents: [.medium, .large], identifier: "chat.settings") {
                if let settings {
                    ChatSettings(chat: settings)
                }
            }
        #endif
    }

    private func keys(_ form: ChatFactsForm) -> some View {
        HStack(spacing: 0) {
            model(form)
            if facts.hasUsage {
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

    private var singleRing: (used: Int, level: UsageLevel)? {
        let limit = UsageLimit.nearest(of: facts.limits)
        switch (facts.context, limit) {
        case let (ctx?, lim?):
            let rank: (UsageLevel) -> Int = { $0 == .reached ? 2 : $0 == .near ? 1 : 0 }
            if rank(lim.level) > rank(ctx.level) || (rank(lim.level) == rank(ctx.level) && lim.used > ctx.used) {
                return (lim.used, lim.level)
            }
            return (ctx.used, ctx.level)
        case let (ctx?, nil):
            return (ctx.used, ctx.level)
        case let (nil, lim?):
            return (lim.used, lim.level)
        case (nil, nil):
            return nil
        }
    }

    var body: some View {
        Button { open.toggle() } label: {
            HStack(spacing: form == .least ? 5 : 8) {
                #if os(iOS)
                    if form == .tight || form == .least, let ring = singleRing {
                        UsageRing(used: ring.used, level: ring.level, lineWidth: 2)
                            .frame(width: Self.ring, height: Self.ring)
                    } else {
                        fullMeters
                    }
                #else
                    fullMeters
                #endif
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
        #if !os(iOS)
            .kodosiPopover(isPresented: $open, arrowEdge: .top, alignment: .leading) {
                ChatUsage(facts: facts)
            }
        #endif
            .help(Text("Usage", bundle: .module))
            .accessibilityLabel(Text("Usage", bundle: .module))
            .accessibilityValue(Text(verbatim: credits ?? ""))
            .accessibilityIdentifier("chat.usage.key")
    }

    @ContentBuilder private var fullMeters: some View {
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
