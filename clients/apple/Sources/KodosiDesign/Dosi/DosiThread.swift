import KodosiBridge
import KodosiLinks
import SwiftUI

public struct DosiRow: Identifiable, Equatable {
    public enum Kind: Equatable {
        case divider(String)
        case item(DosiItem)
        case tools([DosiItem])
    }

    public let id: String
    public let kind: Kind
    public let startsTurn: Bool

    var computer: String? {
        switch kind {
        case .divider: nil
        case let .item(item): item.computer
        case let .tools(items): items.first?.computer
        }
    }

    public static func rows(_ items: [DosiItem], now: Date = .now, calendar: Calendar = .current) -> [DosiRow] {
        var rows: [DosiRow] = []
        var previous: DosiItem?
        var shown: String?
        var index = items.startIndex
        while index < items.endIndex {
            let item = items[index]
            if let label = divider(after: previous, before: item, now: now, calendar: calendar), label != shown {
                rows.append(DosiRow(id: "divider.\(item.id)", kind: .divider(label), startsTurn: false))
                shown = label
            }
            let starts = startsTurn(item, after: previous)
            var run = [item]
            if case .tool = item.body {
                while index + 1 < items.endIndex, case .tool = items[index + 1].body, items[index + 1].turn == item.turn {
                    index += 1
                    run.append(items[index])
                }
            }
            rows.append(DosiRow(id: item.id, kind: run.count > 1 ? .tools(run) : .item(item), startsTurn: starts))
            previous = run.last
            index += 1
        }
        return rows
    }

    static func label(_ date: Date, now: Date, calendar: Calendar) -> String {
        if calendar.isDate(date, inSameDayAs: now) {
            let hour = calendar.component(.hour, from: date)
            if hour < 12 {
                return String(localized: "this morning", bundle: .module)
            }
            return hour < 17 ? String(localized: "this afternoon", bundle: .module) : String(localized: "this evening", bundle: .module)
        }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) {
            return String(localized: "yesterday", bundle: .module)
        }
        if let days = calendar.dateComponents([.day], from: date, to: now).day, days < 7 {
            let weekday = date.formatted(.dateTime.weekday(.wide))
            return Locale.current.language.languageCode == .english ? weekday.lowercased() : weekday
        }
        return date.formatted(.dateTime.day().month(.abbreviated))
    }

    private static func startsTurn(_ item: DosiItem, after previous: DosiItem?) -> Bool {
        guard let previous else { return true }
        if case .person = previous.body {
            return true
        }
        return previous.turn != item.turn
    }

    private static func divider(after previous: DosiItem?, before item: DosiItem, now: Date, calendar: Calendar) -> String? {
        if let previous, calendar.isDate(item.date, inSameDayAs: previous.date), item.date.timeIntervalSince(previous.date) < 3600 {
            return nil
        }
        return label(item.date, now: now, calendar: calendar)
    }
}

public struct DosiThread: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    let listening: Bool
    @State private var following = true
    @State private var viewport: CGFloat = 0
    @State private var position = ScrollPosition(edge: .bottom)
    @State private var thinking = false

    private static let row = AnyTransition.asymmetric(
        insertion: .opacity.combined(with: .offset(y: 8)).combined(with: .scale(scale: 0.97, anchor: .bottom)),
        removal: .opacity.combined(with: .offset(y: -12)),
    )

    public init(listening: Bool) {
        self.listening = listening
    }

    public var body: some View {
        let items = place.dosi.items
        let rows = DosiRow.rows(items)
        let live = place.dosi.busy ? items.last?.turn : nil
        let starts = items.last.map { last in
            if case .person = last.body {
                return true
            }
            return false
        } ?? true
        ScrollViewReader { proxy in
            SteadyScrollView {
                VStack(spacing: 0) {
                    VStack(alignment: .leading, spacing: 0) {
                        if place.dosi.earlier, let first = items.first {
                            Button {
                                let anchor = first.id
                                Task {
                                    try? await place.dosi.loadEarlier()
                                    let target = DosiRow.rows(place.dosi.items).first { row in
                                        switch row.kind {
                                        case .divider: false
                                        case let .item(item): item.id == anchor
                                        case let .tools(run): run.contains { $0.id == anchor }
                                        }
                                    }?.id ?? anchor
                                    proxy.scrollTo(target, anchor: .top)
                                }
                            } label: { Label { Text("Earlier", bundle: .module) } icon: { Image(icon: .arrowUp) } }
                                .buttonStyle(.kodosi(.ghost, size: .small)).frame(maxWidth: .infinity)
                                .disabled(place.dosi.loadingEarlier).padding(.bottom, 4)
                                .accessibilityIdentifier("dosi.earlier")
                        }
                        ForEach(rows) { row in
                            DosiRowView(row: row, live: live).id(row.id).transition(Self.row)
                        }
                        if thinking, place.dosi.pending {
                            DosiTurnRow(turn: "", starts: starts, live: "") { DosiThinking() }
                                .transition(.asymmetric(insertion: Self.row, removal: .opacity))
                        }
                        if let remote = place.dosi.snapshot?.remote, place.dosi.state == .working {
                            DosiAway(computer: remote.computer).padding(.top, 12).transition(AnyTransition.rise)
                        }
                    }
                    .padding(.horizontal, 14).padding(.top, 10).padding(.bottom, 8)
                    .frame(minHeight: max(viewport - 1, 0), alignment: .bottom)
                    .animation(theme.motion.spring, value: rows.map(\.id))
                    .animation(theme.motion.spring, value: place.dosi.pending)
                    Color.clear.frame(height: 1).id("latest")
                }
            }
            .followsEnd($following, position: $position, viewport: $viewport)
            .scrollIndicators(.automatic)
            .scrollDismissesKeyboard(.interactively)
            .task(id: place.dosi.pending) {
                guard place.dosi.pending else {
                    thinking = false
                    return
                }
                if !starts {
                    try? await Task.sleep(for: .milliseconds(600))
                }
                if !Task.isCancelled {
                    withAnimation(theme.motion.spring) { thinking = true }
                }
            }
            .onChange(of: place.dosi.snapshot?.conversation?.id) { _, _ in
                following = true
            }
            .overlay {
                let welcome = items.isEmpty && place.dosi.snapshot != nil
                ZStack {
                    if welcome {
                        DosiWelcome(listening: listening).transition(.opacity)
                    }
                }
                .animation(theme.motion.fade, value: welcome)
            }
            .overlay(alignment: .bottom) {
                ZStack {
                    if !following {
                        LatestKey {
                            following = true
                            withAnimation(theme.motion.soft) { proxy.scrollTo("latest", anchor: .bottom) }
                        }
                    }
                }
                .animation(theme.motion.spring, value: following)
            }
        }
    }
}

struct DosiRowView: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    let row: DosiRow
    let live: String?

    var body: some View {
        content.environment(\.dosiComputer, row.computer).environment(\.openURL, OpenURLAction { url in
            let clicked = ClickedLink(url.written, otherComputer: row.computer)
            if case let .open(target) = clicked.decision {
                #if os(macOS)
                    if ExternalOpen.openIfIsolated(target) {
                        return .handled
                    }
                #endif
                return .systemAction(target)
            }
            clicked.reviewInKeyWindow(from: .terminal)
            return .handled
        })
    }

    @ContentBuilder private var content: some View {
        switch row.kind {
        case let .divider(label):
            LabeledDivider(label: label).padding(.top, 14).padding(.bottom, 2)
        case let .item(item):
            if case let .person(text, attachments) = item.body {
                let computer = place.dosi.waiting(item)
                VStack(alignment: .trailing, spacing: 4) {
                    PersonBubble(text: text, files: attachments.map(\.name))
                    if let computer {
                        DosiWaiting(item: item, computer: computer).transition(AnyTransition.rise)
                    }
                }
                .padding(.top, 12)
                .animation(theme.motion.snappy, value: computer)
            } else {
                DosiTurnRow(turn: item.turn, starts: row.startsTurn, live: live) { DosiItemContent(item: item) }
            }
        case let .tools(items):
            DosiTurnRow(turn: items[0].turn, starts: row.startsTurn, live: live) { DosiToolGroup(items: items) }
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

    var body: some View {
        switch item.body {
        case let .text(text, live):
            AgentProse(text: text, live: live)
        case let .reasoning(text, live, seconds):
            DosiThought(text: text, live: live, seconds: seconds)
        case let .tool(tool):
            DosiReceipt(tool: tool)
        case let .question(question):
            DosiQuestionView(item: item, question: question)
        case let .notice(notice):
            DosiNoticeView(notice: notice)
        case .person:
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
