import KodosiBridge
import SwiftUI

struct DosiRowView: View, Equatable {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.lastDosiReply) private var lastReply
    let row: DosiRow
    let live: String?
    let deferFooter: Bool
    let find: () -> Void
    let hold: () -> Void

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.row == rhs.row && lhs.live == rhs.live && lhs.deferFooter == rhs.deferFooter
    }

    var body: some View {
        content.environment(\.openURL, OpenURLAction { url in
            place.follow(url, in: row)
            return .handled
        })
    }

    @ContentBuilder private var content: some View {
        switch row.kind {
        case let .divider(label):
            LabeledDivider(label: label).padding(.top, 14).padding(.bottom, 2)
        case let .item(item):
            if case let .person(text, note, attachments) = item.body {
                let waiting = place.dosi.waiting(item)
                let fromNote = note.map { FromNoteLine(note: $0, hold: hold) }
                VStack(alignment: .trailing, spacing: 4) {
                    PersonBubble(said: PersonSaid(text: text, fromNote: fromNote, files: attachments.map(\.name)))
                    if let waiting {
                        DosiWaiting(item: item, ask: waiting).transition(AnyTransition.rise)
                    }
                }
                .padding(.top, 12)
                .animation(theme.motion.snappy, value: waiting)
            } else {
                DosiTurnRow(turn: item.turn, starts: row.startsTurn, live: live) {
                    DosiItemContent(item: item, deferFooter: deferFooter, find: find, hold: hold)
                }
            }
        case let .work(items, work):
            DosiTurnRow(turn: items[0].turn, starts: row.startsTurn, live: live) {
                DosiWork(items: items, work: work, hold: hold)
            }
        case let .file(item, name, steps):
            DosiTurnRow(turn: item.turn, starts: row.startsTurn, live: live) {
                DosiCanvasResult(item: item, name: name, steps: steps, hold: hold)
            }
        case let .footer(text, itemId):
            if lastReply == itemId {
                DosiTurnRow(turn: "", starts: false, live: live) {
                    MessageKeys(text: text, row: itemId, scope: "dosi")
                }
            }
        }
    }
}

struct DosiTurnRow<Content: View>: View {
    @Environment(DosiPlace.self) private var place
    let turn: String
    let starts: Bool
    let live: String?
    @ContentBuilder let content: Content

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            ZStack {
                if starts {
                    DosiFace(mood: live == turn ? place.dosi.mood() : .resting, size: 20, still: true)
                }
            }
            .frame(width: 20)
            content.frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.top, starts ? 12 : 6)
    }
}

struct DosiItemContent: View {
    let item: DosiItem
    let deferFooter: Bool
    let find: () -> Void
    let hold: () -> Void
    @Environment(DosiPlace.self) private var place
    @Environment(\.findTarget) private var findTarget
    @Environment(\.lastDosiReply) private var lastReply

    var body: some View {
        switch item.body {
        case let .text(text, live):
            VStack(alignment: .leading, spacing: 2) {
                AgentProse(text: text, live: live, writing: place.dosi.writing(item.id))
                    .copiesMessage(live ? nil : text, find: find, report: .dosiReply)
                if !live, !text.isEmpty, !deferFooter, lastReply == item.id {
                    MessageKeys(text: text, row: item.id, scope: "dosi")
                }
            }
        case let .reasoning(text, live, seconds):
            ThinkingDisclosure(
                text: text, live: live, writing: live ? place.dosi.writing(item.id) : nil, seconds: seconds,
                reveal: findTarget == item.id, hold: hold,
            )
        case let .question(question):
            DosiQuestionCard(item: item, question: question).transition(AnyTransition.grow)
        case let .notice(notice):
            DosiNoticeView(notice: notice, currentHere: item.computer == nil && place.dosi.items.last?.id == item.id)
        case .person, .tool:
            EmptyView()
        }
    }
}

struct LabeledDivider: View {
    @Environment(\.theme) private var theme
    let label: String

    var body: some View {
        HStack(spacing: 8) {
            Rectangle().fill(theme.colors.hairline.mix(with: theme.colors.ground, by: 0.55)).frame(height: 1)
            Text(label).font(mac: 10, ios: .caption2, design: .monospaced).tracking(0.4).foregroundStyle(theme.colors.inkFaint)
                .fixedSize()
            Rectangle().fill(theme.colors.hairline.mix(with: theme.colors.ground, by: 0.55)).frame(height: 1)
        }
        .controlHeight(16)
        .accessibilityElement(children: .combine)
    }
}
