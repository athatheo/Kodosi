import KodosiBridge
import SwiftUI

struct AgentTurnPart<Content: View>: View {
    @Environment(\.theme) private var theme
    let agent: AgentKind
    let lead: Bool
    let time: Date?
    @ContentBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if lead {
                HStack(alignment: .center, spacing: 6) {
                    AgentMark(kind: agent, size: 17)
                        .accessibilityHidden(true)
                    Text(verbatim: agent.label).appTextStyle(.subhead).foregroundStyle(theme.colors.ink).lineLimit(1)
                    if let time {
                        MessageTime(date: time)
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
    @Environment(\.findTarget) private var findTarget
    @Environment(\.chatDraft) private var chat
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    let row: ChatRow
    let me: String?
    let peers: [ChatPeer]
    let latest: Bool
    let hold: () -> Void
    @Binding var openedThought: String?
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

    /// Who sent it, unless it was the person here.
    private func other(_ by: ChatPerson?) -> ChatPerson? {
        guard let by, let me, by.id != me else { return nil }
        return by
    }

    var body: some View {
        switch row.kind {
        case let .person(said, by):
            let content = PersonSaid(said, peers: peers, hold: hold)
            if let relay = said.relay {
                ChatRelayMessage(said: content, relay: relay, peers: peers, time: row.date)
                    .copiesMessage(said.text.isEmpty ? nil : said.text)
                    .padding(.top, 16)
            } else {
                PersonBubble(said: content, by: other(by), time: row.date, copies: true)
                    .padding(.top, 18)
            }
        case let .answer(text, live, end):
            VStack(alignment: .leading, spacing: 0) {
                AgentProse(text: text, live: live, writing: chat?.writing(row.id))
                    .transition(.identity)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .copiesMessage(live ? nil : text, report: .agentReply)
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
                    Label { Text(verbatim: ChatWords.mode(.plan)) } icon: { Image(icon: ChatToolKind.plan.symbol) }
                        .appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                    AgentProse(text: text, live: live, writing: chat?.writing(row.id))
                        .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                        .raised(Radius.lg, fill: theme.colors.raised)
                        .copiesMessage(live ? nil : text, report: .agentReply)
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
        case let .reasoning(text):
            ThinkingDisclosure(text: text, live: true, writing: chat?.writing(row.id), reveal: findTarget == row.id, hold: hold) { expanded in
                openedThought = expanded ? row.id : nil
            }
            .padding(.top, 5).accessibilityIdentifier("chat.reasoning")
        case let .canvasFile(key, name):
            ChatCanvasResult(key: key, name: name).padding(.top, 5)
        case let .sources(values):
            ChatSources(rowId: row.id, sources: values, hold: hold).padding(.top, 4)
        case let .work(items, trail):
            ChatWork(items: items, trail: trail, hold: hold, openedThought: $openedThought).padding(.top, 4)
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
