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
        case let .note(note): note != .compacted
        case .answer, .plan, .work, .pictures, .end: true
        }
    }
}

struct ChatThread: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat
    let agent: AgentKind
    let me: String?
    @Binding var wantsNextTurn: Bool
    @State private var following = true
    @State private var endShown = true
    @State private var position = ScrollPosition(id: "latest", anchor: .bottom)

    var body: some View {
        GeometryReader { area in thread(viewport: area.size.height) }
    }

    private func thread(viewport: CGFloat) -> some View {
        let starting = chat.queued.first(where: \.starting)
        let rows = ChatRow.rows(chat.items, live: chat.working, starting: starting)
        let turns = ChatTurn.turns(rows, now: showsNow(rows))
        let newest = turns.last?.lines.first?.person
        let working = chat.state == .working ? turns.last?.lines.last(where: \.lead)?.id : nil
        return SteadyScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(turns) { turn in
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(turn.lines) { line in
                            lineView(line, working: line.id == working, waiting: line.id == starting?.id)
                        }
                        if turn.id == turns.last?.id {
                            Color.clear.frame(height: 1).onScrollVisibilityChange(threshold: 0.5) { endShown = $0 }
                        }
                    }
                    .frame(minHeight: turn.id == newest?.id ? viewport : nil, alignment: .top)
                }
                Color.clear.frame(height: 12).id("latest")
            }
            .scrollTargetLayout()
            .environment(\.measuresProseBlocks, true)
            .padding(.horizontal, 14).padding(.top, 6)
            .chatColumn()
        }
        .defaultScrollAnchor(following ? .bottom : nil, for: .sizeChanges)
        .followsEnd($following, position: $position)
        .scrollIndicators(.automatic)
        .scrollDismissesKeyboard(.interactively)
        .overlay {
            let empty = chat.chat != nil && rows.isEmpty && !chat.working
            ZStack {
                if empty {
                    AgentMark(kind: agent, size: 40).accessibilityHidden(true).transition(.opacity)
                }
            }
            .animation(theme.motion.fade, value: empty)
        }
        .overlay(alignment: .bottom) {
            ZStack {
                if !following, !endShown {
                    LatestKey(action: toEnd)
                }
            }
            .animation(theme.motion.spring, value: !following && !endShown)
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
        .onChange(of: newest?.id) {
            let own = newest?.by == nil || me == nil || newest?.by?.id == me
            if newest != nil, following || (wantsNextTurn && own) || endShown {
                toEnd()
            }
            if own || newest == nil {
                wantsNextTurn = false
            }
        }
    }

    private func showsNow(_ rows: [ChatRow]) -> Bool {
        guard chat.working, chat.asks.isEmpty else { return false }
        switch rows.last?.kind {
        case let .answer(_, live, _), let .plan(_, live, _): return !live
        default: return true
        }
    }

    @ContentBuilder
    private func lineView(_ line: ChatLine, working: Bool, waiting: Bool) -> some View {
        switch line.kind {
        case let .day(date):
            ProjectDayDivider(date: date)
        case let .row(row, lead):
            if row.isAgents {
                AgentTurnPart(agent: agent, lead: lead, time: row.date, working: working) {
                    ChatRowView(row: row, me: me, peers: chat.peers, hold: hold)
                }
            } else {
                let other = line.person?.by.map { me != nil && $0.id != me } ?? false
                ChatRowView(row: row, me: me, peers: chat.peers, hold: hold)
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
        position.scrollTo(id: "latest", anchor: .bottom)
    }

    private func hold() {
        following = false
    }
}

private struct AgentTurnPart<Content: View>: View {
    #if os(iOS)
        private static var face: CGFloat {
            28
        }
    #else
        private static var face: CGFloat {
            26
        }
    #endif
    private static var gap: CGFloat {
        10
    }

    @Environment(\.theme) private var theme
    let agent: AgentKind
    let lead: Bool
    let time: Date?
    let working: Bool
    @ContentBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if lead {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(verbatim: agent.label).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
                    if let time {
                        ProjectMessageTime(date: time)
                    }
                }
                .padding(.top, 4)
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isHeader)
            }
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.leading, Self.face + Self.gap)
        .overlay(alignment: .topLeading) {
            if lead {
                AgentMark(kind: agent, size: Self.face, activity: working ? .working : .awake)
                    .padding(.top, 2)
                    .accessibilityHidden(true)
            }
        }
        .padding(.top, lead ? 16 : 0)
    }
}

struct ChatRowView: View {
    @Environment(\.theme) private var theme
    let row: ChatRow
    let me: String?
    let peers: [ChatPeer]
    let hold: () -> Void

    var body: some View {
        switch row.kind {
        case let .person(said, by):
            let targets = said.targets(in: peers)
            if let by, let me, by.id != me {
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
            VStack(alignment: .leading, spacing: 2) {
                AgentProse(text: text, live: live).frame(maxWidth: .infinity, alignment: .leading)
                    .copiesMessage(live ? nil : text)
                if let end {
                    ChatTurnFoot(end: end, row: row.id, words: text)
                }
            }
            .animation(theme.motion.fade, value: end)
            .padding(.top, 6)
        case let .plan(text, live, end):
            VStack(alignment: .leading, spacing: 6) {
                Label { Text(verbatim: ChatWords.mode(.plan)) } icon: { Image(icon: ChatWords.symbol(.plan)) }
                    .appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                AgentProse(text: text, live: live).padding(12).frame(maxWidth: .infinity, alignment: .leading)
                    .raised(Radius.lg, fill: theme.colors.raised)
                    .copiesMessage(live ? nil : text)
                if let end {
                    ChatTurnFoot(end: end, row: row.id, words: text)
                }
            }
            .animation(theme.motion.fade, value: end)
            .padding(.top, 8)
        case let .work(items):
            ChatWork(items: items, hold: hold).padding(.top, 4)
        case let .pictures(pictures, text):
            ChatShownPictures(pictures: pictures, text: text).padding(.top, 8).padding(.bottom, 4)
        case let .end(end):
            ChatTurnFoot(end: end, row: row.id).padding(.top, 8)
        case let .note(note):
            ChatNoteView(note: note).padding(.top, 10)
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
        HStack(alignment: .top, spacing: 10) {
            PersonAvatar(name: person.name, key: person.id, size: 28).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(verbatim: person.name).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
                    if let time {
                        ProjectMessageTime(date: time)
                    }
                }
                if !said.pictures.isEmpty {
                    MessagePictures(pictures: said.pictures)
                }
                Group {
                    if let handoff = said.handoff {
                        ChatHandOffLine(handoff: handoff)
                    } else if !said.text.isEmpty {
                        ProjectMessageText(text: said.text, targets: targets)
                            .appTextStyle(.body).lineSpacing(2).foregroundStyle(theme.colors.ink).messageTextSelection()
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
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

    var body: some View {
        HStack(spacing: 8) {
            if let words {
                MessageKeys(text: words, row: row)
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
