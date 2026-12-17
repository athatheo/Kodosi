import KodosiBridge
import SwiftUI

struct ChatLine: Identifiable, Equatable {
    enum Kind: Equatable {
        case day(Date)
        case row(ChatRow, lead: Bool)
        case now(lead: Bool)
    }

    let id: String
    let kind: Kind

    var person: (id: String, by: ChatPerson?)? {
        guard case let .row(row, _) = kind, case let .person(_, by) = row.kind else { return nil }
        return (id, by)
    }

    var lead: Bool {
        switch kind {
        case let .row(_, lead), let .now(lead): lead
        case .day: false
        }
    }
}

private struct ChatTurn: Identifiable {
    let id: String
    var lines: [ChatLine]

    static func turns(_ rows: [ChatRow], now: Bool) -> [ChatTurn] {
        var turns: [ChatTurn] = []
        var day: Date?
        var agentBefore = false
        func append(_ line: ChatLine) {
            if line.person != nil || turns.isEmpty {
                turns.append(ChatTurn(id: line.id, lines: []))
            }
            turns[turns.count - 1].lines.append(line)
        }
        for row in rows {
            if let date = row.date {
                if let day, !Calendar.current.isDate(day, inSameDayAs: date) {
                    append(ChatLine(id: "day.\(row.id)", kind: .day(date)))
                    agentBefore = false
                }
                day = date
            }
            let agent = row.isAgents
            append(ChatLine(id: row.id, kind: .row(row, lead: agent && !agentBefore)))
            agentBefore = agent
        }
        if now {
            append(ChatLine(id: "now", kind: .now(lead: !agentBefore)))
        }
        return turns
    }
}

extension ChatRow {
    var date: Date? {
        at > 0 ? Date(timeIntervalSince1970: TimeInterval(at) / 1000) : nil
    }

    var isAgents: Bool {
        switch kind {
        case .person: false
        case let .note(note): note != .compacted && note != .reverted
        case .answer, .plan, .work, .pictures, .end, .reasoning, .canvasFile, .sources: true
        }
    }
}

struct ChatThread: View {
    let chat: SessionChat
    let agent: AgentKind
    let me: String?
    @Binding var wantsNextTurn: Bool
    @Binding var finding: Bool
    @State private var query = ""

    var body: some View {
        let starting = chat.queued.first(where: \.starting)
        let rows = ChatRow.rows(chat.items, live: chat.working, starting: starting)
        let candidates = finding && !query.isEmpty ? rows.flatMap { $0.findCandidates(query) } : []
        ChatTranscript(chat: chat, agent: agent, me: me,
                       turns: ChatTurn.turns(rows, now: chat.now != nil), starting: starting?.id,
                       candidates: candidates, wantsNextTurn: $wantsNextTurn, finding: $finding, query: $query)
    }
}

private struct ChatTranscript: View {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    let chat: SessionChat
    let agent: AgentKind
    let me: String?
    let turns: [ChatTurn]
    let starting: String?
    let candidates: [ChatFindHit]
    @Binding var wantsNextTurn: Bool
    @Binding var finding: Bool
    @Binding var query: String
    @State private var match: ChatFindSelection?
    @State private var following = true
    @State private var endShown = true
    @State private var position = ScrollPosition(edge: .bottom)

    var body: some View {
        let newest = turns.last?.lines.first?.person
        let working = chat.state == .working ? turns.last?.lines.last(where: \.lead)?.id : nil
        let hits = onScreen ? candidates.filter { $0.matches(query, in: chat) } : []
        let hit = ChatFindSelection(hits, query: query, keeping: match)?.hit
        return VStack(spacing: 0) {
            if finding {
                ChatFindBar(query: $query, hits: hits, selection: $match, close: { finding = false })
            }
            ScrollViewReader { reader in
                SteadyScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(turns) { turn in
                            VStack(alignment: .leading, spacing: 0) {
                                ForEach(turn.lines) { line in
                                    lineView(line, working: line.id == working, waiting: line.id == starting, latest: turn.id == turns.last?.id)
                                        .environment(\.chatFindQuery, hit?.row == line.id ? query : nil)
                                        .overlay {
                                            if hit?.row == line.id {
                                                RoundedRectangle(cornerRadius: Radius.sm).strokeBorder(theme.colors.accent, lineWidth: 1)
                                                    .anchorPreference(key: ChatFindLine.self, value: .center) { $0 }
                                                    .allowsHitTesting(false)
                                            }
                                        }
                                }
                            }
                            .id(turn.id)
                        }
                        Color.clear.frame(height: 16).id("latest")
                    }
                    .environment(\.measuresProseBlocks, true)
                    .padding(.horizontal, 14).padding(.top, 6)
                    .chatColumn()
                    .scrollToChatLine($position, token: hit.map { "\($0.row):\($0.target):\(query)" })
                }
                .followsEnd($following, position: $position, atEnd: $endShown, holding: $finding)
                .defaultScrollAnchor(following && !finding ? .bottomLeading : nil, for: .sizeChanges)
                .environment(\.chatFindTarget, hit?.target)
                .scrollIndicators(.automatic)
                .scrollDismissesKeyboard(.interactively)
                .overlay {
                    let empty = chat.loaded && turns.isEmpty && !chat.working
                    ZStack {
                        if empty {
                            AgentMark(kind: agent, size: 40).accessibilityHidden(true).transition(.opacity)
                        }
                    }
                    .animation(theme.motion.fade, value: empty)
                }
                .onChange(of: onScreen) { _, shown in
                    if shown, following, !finding, !turns.isEmpty {
                        snapToEnd(reader)
                    }
                }
                .onChange(of: scenePhase) { _, phase in
                    if phase == .active, onScreen, following, !finding, !turns.isEmpty {
                        snapToEnd(reader)
                    }
                }
                .onChange(of: turns.isEmpty) { wasEmpty, isEmpty in
                    if wasEmpty, !isEmpty, following, !finding {
                        snapToEnd(reader)
                    }
                }
                .onChange(of: starting == nil && !chat.queued.isEmpty) { _, waiting in
                    if waiting {
                        wantsNextTurn = false
                    }
                }
                .onChange(of: chat.attachments.refusal) {
                    if chat.attachments.refusal != nil {
                        wantsNextTurn = false
                    }
                }
                .onChange(of: hit) { _, selected in
                    if let selected, let turn = turns.first(where: { $0.lines.contains { $0.id == selected.row } }) {
                        following = false
                        reader.scrollTo(turn.id, anchor: .top)
                    }
                }
                .onChange(of: newest?.id) { _, id in
                    let own = newest?.by == nil || me == nil || newest?.by?.id == me
                    if id != nil, !finding, following || (wantsNextTurn && own) || endShown {
                        toEnd()
                    }
                    if own || newest == nil {
                        wantsNextTurn = false
                    }
                }
            }
            ZStack {
                if !following, !endShown {
                    LatestKey(action: toEnd)
                }
            }
            .animation(theme.motion.spring, value: !following && !endShown)
        }
    }

    @ContentBuilder
    private func lineView(_ line: ChatLine, working: Bool, waiting: Bool, latest: Bool) -> some View {
        switch line.kind {
        case let .day(date):
            ProjectDayDivider(date: date)
        case let .row(row, lead):
            if row.isAgents {
                AgentTurnPart(agent: agent, lead: lead, time: row.date, working: working) {
                    ChatRowView(row: row, me: me, peers: chat.peers, latest: latest, hold: hold).equatable()
                }
            } else {
                let other = line.person?.by.map { me != nil && $0.id != me } ?? false
                ChatRowView(row: row, me: me, peers: chat.peers, latest: latest, hold: hold).equatable()
                    .overlay(alignment: other ? .bottomLeading : .bottomTrailing) {
                        if waiting {
                            let status = Text("Waiting for \(agent.label)", bundle: .module)
                            Image(icon: .clock).font(mac: 9, ios: .caption2).foregroundStyle(theme.colors.inkFaint)
                                .help(status).accessibilityLabel(status)
                                .visualEffect { mark, proxy in mark.offset(y: proxy.size.height + 2) }
                        }
                    }
            }
        case let .now(lead):
            AgentTurnPart(agent: agent, lead: lead, time: .now, working: true) {
                ChatNowLine(chat: chat).padding(.top, lead ? 2 : 8)
            }
        }
    }

    private func toEnd() {
        following = true
        position.scrollTo(edge: .bottom)
    }

    private func snapToEnd(_ reader: ScrollViewProxy) {
        Task { @MainActor in
            guard following, !finding else { return }
            withTransaction(\.disablesAnimations, true) {
                reader.scrollTo("latest", anchor: .bottom)
                position.scrollTo(edge: .bottom)
            }
        }
    }

    private func hold() {
        following = false
    }
}

private struct AgentTurnPart<Content: View>: View {
    @Environment(\.theme) private var theme
    let agent: AgentKind
    let lead: Bool
    let time: Date?
    let working: Bool
    @ContentBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if lead {
                HStack(alignment: .center, spacing: 6) {
                    AgentMark(kind: agent, size: 17, activity: working ? .working : .awake)
                        .accessibilityHidden(true)
                    Text(verbatim: agent.label).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
                    if let time {
                        ProjectMessageTime(date: time)
                    }
                }
                .padding(.top, 2)
                .padding(.bottom, 2)
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isHeader)
            }
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.top, lead ? 16 : 0)
    }
}

struct ChatRowView: View, Equatable {
    @Environment(\.theme) private var theme
    @Environment(\.chatFindTarget) private var findTarget
    @Environment(\.chatDraft) private var chat
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    let row: ChatRow
    let me: String?
    let peers: [ChatPeer]
    let latest: Bool
    let hold: () -> Void
    @State private var hovered = false
    @FocusState private var actionsFocused: Bool

    nonisolated static func == (lhs: ChatRowView, rhs: ChatRowView) -> Bool {
        lhs.latest == rhs.latest && lhs.me == rhs.me && lhs.row == rhs.row && lhs.peers == rhs.peers
    }

    private var showKeys: Bool {
        #if os(macOS)
            latest || hovered || actionsFocused || voiceOver
        #else
            latest || voiceOver
        #endif
    }

    var body: some View {
        switch row.kind {
        case let .person(said, by):
            let targets = said.targets(in: peers)
            if let relay = said.relay {
                ChatRelayMessage(said: said, relay: relay, targets: targets, peers: peers, time: row.date)
                    .copiesMessage(said.text.isEmpty ? nil : said.text)
                    .padding(.top, 16)
            } else if let by, let me, by.id != me {
                ChatOtherPerson(said: said, targets: targets, person: by, time: row.date)
                    .copiesMessage(said.handoff == nil ? said.text : nil).padding(.top, 16)
            } else if let handoff = said.handoff {
                HStack(spacing: 0) {
                    Spacer(minLength: 56)
                    ChatHandOffLine(handoff: handoff).projectBubble()
                }
                .padding(.top, 18)
            } else {
                PersonBubble(text: said.text, targets: targets, pictures: said.pictures, files: said.files.map(\.name),
                             copies: true)
                    .padding(.top, 18)
            }
        case let .answer(text, live, end):
            VStack(alignment: .leading, spacing: 0) {
                AgentProse(text: text, live: live, writing: chat?.writing(row.id))
                    .transition(.identity)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .copiesMessage(live ? nil : text)
                ZStack(alignment: .leading) {
                    if let end {
                        ChatTurnFoot(end: end, row: row.id, words: text, showKeys: showKeys)
                            .focused($actionsFocused)
                            .padding(.top, 2)
                            .transition(.opacity)
                    }
                }
                .animation(theme.motion.fade, value: end)
            }
            .padding(.top, 6)
            .onHover { hovered = $0 }
        case let .plan(text, live, end):
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 6) {
                    Label { Text(verbatim: ChatWords.mode(.plan)) } icon: { Image(icon: ChatWords.symbol(.plan)) }
                        .appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                    AgentProse(text: text, live: live, writing: chat?.writing(row.id))
                        .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                        .raised(Radius.lg, fill: theme.colors.raised)
                        .copiesMessage(live ? nil : text)
                }
                ZStack(alignment: .leading) {
                    if let end {
                        ChatTurnFoot(end: end, row: row.id, words: text, showKeys: showKeys)
                            .focused($actionsFocused)
                            .padding(.top, 6)
                            .transition(.opacity)
                    }
                }
                .animation(theme.motion.fade, value: end)
            }
            .padding(.top, 8)
            .onHover { hovered = $0 }
        case let .reasoning(text, live):
            ThinkingDisclosure(text: text, live: live, writing: live ? chat?.writing(row.id) : nil, reveal: findTarget == row.id,
                               hold: hold)
                .padding(.top, 5).accessibilityIdentifier("chat.reasoning")
        case let .canvasFile(key, name):
            ChatCanvasResult(key: key, name: name).padding(.top, 5)
        case let .sources(values):
            ChatSources(rowId: row.id, sources: values, hold: hold).padding(.top, 4)
        case let .work(items, ms):
            ChatWork(items: items, ms: ms, hold: hold).padding(.top, 4)
        case let .pictures(pictures, text):
            ChatShownPictures(pictures: pictures, text: text).padding(.top, 8).padding(.bottom, 4)
        case let .end(end, words):
            ChatTurnFoot(end: end, row: row.id, words: words, showKeys: showKeys)
                .focused($actionsFocused)
                .padding(.top, words == nil ? 8 : 4)
                .onHover { hovered = $0 }
        case let .note(note):
            ChatNoteView(note: note).padding(.top, 10)
        }
    }
}

private struct ChatRelayMessage: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatSessionOpener) private var opener
    let said: ChatSaid
    let relay: ChatRelay
    let targets: [ProjectMention]
    let peers: [ChatPeer]
    let time: Date?

    private var isAgent: Bool {
        !relay.agentLabel.isEmpty || !relay.agent.isEmpty
    }

    private var agentKind: AgentKind {
        AgentKind(program: relay.agent.isEmpty ? relay.agentLabel : relay.agent)
    }

    private var matchedPeer: ChatPeer? {
        guard !relay.session.isEmpty else { return nil }
        return peers.first { $0.name == relay.session }
            ?? peers.first { $0.name.caseInsensitiveCompare(relay.session) == .orderedSame }
    }

    private var stripeColor: Color {
        if isAgent {
            return agentKind.tint(account: nil)
        }
        if !relay.project.isEmpty {
            return theme.colors.accent
        }
        return theme.colors.hairline
    }

    var body: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 36)
            VStack(alignment: .trailing, spacing: 5) {
                eyebrow
                card
                if !said.pictures.isEmpty {
                    MessagePictures(pictures: said.pictures)
                }
                if !said.files.isEmpty {
                    MessageFiles(files: said.files.map(\.name))
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat.relay")
    }

    private var eyebrow: some View {
        FlowLayout(spacing: 6, trailing: true) {
            if isAgent {
                Text(
                    relay.person.isEmpty
                        ? String(localized: "Sent by your", bundle: .module)
                        : String(localized: "Sent by \(relay.person)’s", bundle: .module),
                )
                .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                if !relay.session.isEmpty {
                    sessionChip
                } else {
                    HStack(spacing: 5) {
                        AgentMark(kind: agentKind, size: 13)
                        Text(verbatim: relay.agentLabel.isEmpty ? agentKind.label : relay.agentLabel)
                            .appTextStyle(.caption).fontWeight(.semibold).foregroundStyle(theme.colors.ink).lineLimit(1)
                    }
                    .padding(.horizontal, 8).controlHeight(22)
                    .raisedCapsule(fill: theme.colors.raised)
                }
            } else if relay.count <= 1 {
                Text("Sent by", bundle: .module)
                    .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                HStack(spacing: 5) {
                    PersonAvatar(name: relay.person, key: relay.person, size: 15).accessibilityHidden(true)
                    Text(verbatim: relay.person).appTextStyle(.caption).fontWeight(.semibold)
                        .foregroundStyle(theme.colors.ink).lineLimit(1)
                }
            } else {
                Text("Sent by", bundle: .module)
                    .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
            }
            if !relay.project.isEmpty {
                HStack(spacing: 5) {
                    ProjectSigil(key: relay.project, size: 13)
                    Text(verbatim: relay.project).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(1)
                }
                .padding(.horizontal, 8).controlHeight(22)
                .raisedCapsule(fill: theme.colors.raised)
            }
            if let time {
                ProjectMessageTime(date: time)
            }
        }
    }

    @ContentBuilder
    private var sessionChip: some View {
        let content = HStack(spacing: 5) {
            AgentMark(kind: agentKind, size: 13)
            Text(verbatim: relay.session).appTextStyle(.caption).fontWeight(.semibold)
                .foregroundStyle(theme.colors.ink).lineLimit(1)
            if matchedPeer != nil, opener != nil {
                Image(icon: .open).font(mac: 8.5, ios: .caption2).foregroundStyle(theme.colors.inkFaint)
            }
        }
        .padding(.horizontal, 8).controlHeight(22)
        .raisedCapsule(fill: theme.colors.raised)
        if let peer = matchedPeer, let opener {
            Button { opener.open(peer.terminal) } label: { content.touchTarget(Capsule()) }
                .buttonStyle(.plain)
                .accessibilityIdentifier("chat.relay.session")
        } else {
            content
        }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 4) {
            if relay.count > 1 {
                Text("\(relay.count) messages in \(relay.project)", bundle: .module)
                    .appTextStyle(.body).fontWeight(.medium).foregroundStyle(theme.colors.ink)
                if !relay.person.isEmpty {
                    Text(verbatim: relay.person).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            } else if !said.text.isEmpty {
                ProjectMessageText(text: said.text, targets: targets)
                    .appTextStyle(.body).lineSpacing(2).foregroundStyle(theme.colors.ink).messageTextSelection()
            }
        }
        .padding(.leading, 12).padding(.trailing, 15).padding(.vertical, 8)
        .background { RaisedBackground(shape: ProjectBubble(), fill: theme.colors.raised, elevation: .resting) }
        .overlay(alignment: .trailing) {
            RoundedRectangle(cornerRadius: 1.5, style: .continuous)
                .fill(stripeColor)
                .frame(width: 3)
                .padding(.vertical, 8)
                .padding(.trailing, 4)
        }
    }
}

private struct ChatOtherPerson: View {
    @Environment(\.theme) private var theme
    let said: ChatSaid
    let targets: [ProjectMention]
    let person: ChatPerson
    let time: Date?

    var body: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 48)
            VStack(alignment: .trailing, spacing: 5) {
                HStack(spacing: 5) {
                    Text("Sent by", bundle: .module).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                    PersonAvatar(name: person.name, key: person.id, size: 15).accessibilityHidden(true)
                    Text(verbatim: person.name).appTextStyle(.caption).fontWeight(.semibold)
                        .foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                    if let time {
                        ProjectMessageTime(date: time)
                    }
                }
                if !said.pictures.isEmpty {
                    MessagePictures(pictures: said.pictures)
                }
                if let handoff = said.handoff {
                    ChatHandOffLine(handoff: handoff)
                        .padding(.horizontal, 12).padding(.vertical, 8)
                        .background { RaisedBackground(shape: ProjectBubble(), fill: theme.colors.raised, elevation: .resting) }
                } else if !said.text.isEmpty {
                    ProjectMessageText(text: said.text, targets: targets)
                        .appTextStyle(.body).lineSpacing(2).foregroundStyle(theme.colors.ink).messageTextSelection()
                        .padding(.horizontal, 12).padding(.vertical, 8)
                        .background { RaisedBackground(shape: ProjectBubble(), fill: theme.colors.raised, elevation: .resting) }
                }
                if !said.files.isEmpty {
                    MessageFiles(files: said.files.map(\.name))
                }
            }
        }
    }
}

struct ChatNowLine: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat

    var body: some View {
        Text(verbatim: ChatWords.now(chat.now, in: chat)).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            .lineLimit(1).truncationMode(.middle)
            .frame(maxWidth: .infinity, alignment: .leading)
            .controlHeight(20)
            .accessibilityIdentifier("chat.live")
    }
}

struct ChatTurnFoot: View {
    @Environment(\.theme) private var theme
    let end: ChatRow.End
    let row: String
    var words: String?
    var showKeys = true

    var body: some View {
        HStack(spacing: 8) {
            if let words {
                MessageKeys(text: words, row: row)
                    .opacity(showKeys ? 1 : 0)
                    .allowsHitTesting(showKeys)
            }
            switch end.how {
            case .stopped: tag(Text("Stopped", bundle: .module))
            case .failed: tag(Text("Failed", bundle: .module))
            case .refused: tag(Text("Refused", bundle: .module))
            case .done: EmptyView()
            }
            if end.ms >= ChatRow.longTurn {
                Text("worked for \(ChatWords.duration(end.ms))", bundle: .module)
                    .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
            }
        }
        .transition(.opacity)
    }

    private func tag(_ text: Text) -> some View {
        text.appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
            .padding(.horizontal, 9).controlHeight(20)
            .raisedCapsule(fill: theme.colors.raised)
    }
}

struct ChatNoteView: View {
    @Environment(\.theme) private var theme
    let note: ChatNote

    var body: some View {
        switch note {
        case .reverted:
            Text("Chat rewound. File changes remain.", bundle: .module)
                .appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
        case .compacted:
            Text("compacted", bundle: .module)
                .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                .padding(.horizontal, 10).controlHeight(22)
                .raisedCapsule(fill: theme.colors.raised)
                .frame(maxWidth: .infinity)
        case .signedOut:
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                StatusSign(form: .key, size: 12)
                VStack(alignment: .leading, spacing: 4) {
                    Text("Needs you to sign in", bundle: .module).appTextStyle(.footnote).fontWeight(.semibold)
                        .foregroundStyle(theme.colors.ink)
                    Text("Sign in with its own steps in the terminal.", bundle: .module).appTextStyle(.footnote)
                        .foregroundStyle(theme.colors.inkMuted)
                }
            }
        case let .recap(text):
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(icon: .textAppend).font(mac: 11, ios: .footnote, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint)
                VStack(alignment: .leading, spacing: 3) {
                    Text("Recap", bundle: .module).appTextStyle(.footnote).fontWeight(.semibold)
                        .foregroundStyle(theme.colors.inkMuted)
                    Text(verbatim: text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .textSelection(.enabled)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
        case let .failed(error, text):
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                StatusSign(form: .failed, size: 12)
                VStack(alignment: .leading, spacing: 4) {
                    Text(verbatim: error).appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.ink)
                        .textSelection(.enabled)
                    if !text.isEmpty {
                        Text(text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).textSelection(.enabled)
                    }
                }
            }
        }
    }
}

extension View {
    func chatColumn() -> some View {
        frame(maxWidth: 760).frame(maxWidth: .infinity)
    }
}

struct ChatHandOffLine: View {
    @Environment(\.theme) private var theme
    let handoff: ChatMention
    var style: AppTextStyle = .body

    var body: some View {
        HStack(alignment: .center, spacing: 7) {
            AgentMark(kind: AgentKind(program: handoff.agent), size: style == .body ? 18 : 15).accessibilityHidden(true)
            Text("Hand-off from \(Text(verbatim: handoff.name).fontWeight(.semibold))", bundle: .module)
                .appTextStyle(style).foregroundStyle(theme.colors.ink).lineLimit(2)
        }
        .accessibilityElement(children: .combine)
    }
}

extension ChatSaid {
    func targets(in peers: [ChatPeer]) -> [ProjectMention] {
        mentions.map { mention in
            ProjectMention(
                id: peers.first { $0.name == mention.name }?.terminal ?? "", name: mention.name,
                kind: .terminal(AgentKind(program: mention.agent)),
            )
        }
    }
}
