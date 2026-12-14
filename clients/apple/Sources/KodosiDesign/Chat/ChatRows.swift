import KodosiBridge

struct ChatRow: Identifiable, Equatable {
    struct End: Equatable {
        var how = TurnEnd.done
        var ms: UInt64 = 0

        var says: Bool {
            how != .done || ms >= ChatRow.longTurn
        }
    }

    enum Kind: Equatable {
        case person(ChatSaid, by: ChatPerson?)
        case answer(text: String, live: Bool, end: End?)
        case reasoning(text: String, live: Bool)
        case canvasFile(key: String, name: String)
        case sources([ChatSource])
        case plan(text: String, live: Bool, end: End?)
        case work([ChatItem], ms: UInt64 = 0)
        case pictures([ChatPicture], text: String)
        case end(End, words: String? = nil)
        case note(ChatNote)
    }

    static let longTurn: UInt64 = 30000

    let id: String
    let kind: Kind
    let at: UInt64

    static func rows(_ items: [ChatItem], live: Bool, starting: ChatQueued? = nil) -> [ChatRow] {
        var rows: [ChatRow] = []
        var turn: [ChatItem] = []
        func fold(ended: Bool, close: ChatItem? = nil, end: End = End()) {
            defer { turn = [] }
            guard !turn.isEmpty || (close != nil && end.says) else { return }
            // A tool starting after an assistant message must not turn that
            // message into a hidden step. Use the same boundaries on replay.
            let lastReply = ended ? turn.lastIndex(where: \.answers) : turn.indices.last
            var work: [ChatItem] = []
            var groups = 0
            var group = 0
            var reply: Int?
            var outputs: [ChatRow] = []
            var citations: [ChatSource] = []
            var firstSource: ChatItem?

            func endWork() {
                guard let first = work.first else { return }
                group = rows.count
                groups += 1
                rows.append(ChatRow(id: "work.\(first.id)", kind: .work(work), at: first.at))
                work = []
            }

            for (index, item) in turn.enumerated() {
                let kind: Kind
                switch item.body {
                case let .text(text, writing):
                    guard !text.isEmpty || (writing && !ended) else { continue }
                    kind = .answer(text: text, live: writing && !ended, end: nil)
                case let .tool(tool):
                    guard index == lastReply, tool.state != .asking, case let .plan(text)? = tool.detail, !text.isEmpty else {
                        work.append(item)
                        continue
                    }
                    kind = .plan(text: text, live: tool.state.isOpen && !ended, end: nil)
                case let .reasoning(text, writing):
                    guard !text.isEmpty else { continue }
                    if ended || !writing {
                        work.append(item)
                        continue
                    }
                    kind = .reasoning(text: text, live: true)
                case let .canvasFile(key, name):
                    kind = .canvasFile(key: key, name: name)
                case let .pictures(pictures, text):
                    kind = .pictures(pictures, text: text)
                case let .sources(sources):
                    guard !sources.isEmpty else { continue }
                    let earlierReply = index < (lastReply ?? 0) && turn[..<index].last?.answers == true
                    if ended, !earlierReply {
                        if firstSource == nil { firstSource = item }
                        citations.append(contentsOf: sources)
                        continue
                    }
                    kind = .sources(sources)
                default:
                    continue
                }
                let row = ChatRow(id: item.id, kind: kind, at: item.at)
                switch kind {
                case .canvasFile where ended, .pictures where ended:
                    outputs.append(row)
                case .answer, .plan:
                    endWork()
                    reply = rows.count
                    rows.append(row)
                default:
                    endWork()
                    rows.append(row)
                }
            }
            endWork()
            guard ended else { return }
            rows.append(contentsOf: outputs)
            if let firstSource {
                rows.append(ChatRow(id: firstSource.id, kind: .sources(citations), at: firstSource.at))
            }

            var footer = end
            if groups == 1, reply != nil || !end.says, case let .work(items, _) = rows[group].kind {
                let row = rows[group]
                if !items.tools.isEmpty {
                    rows[group] = ChatRow(id: row.id, kind: .work(items, ms: end.ms), at: row.at)
                    footer.ms = 0
                } else if let reply, reply == group + 1, items.count == 1, row.at > 0, rows[reply].at > row.at {
                    let elapsed = rows[reply].at - row.at
                    if elapsed <= end.ms {
                        rows[group] = ChatRow(id: row.id, kind: .work(items, ms: elapsed), at: row.at)
                    }
                }
            }
            guard let reply else {
                if let close, end.says {
                    rows.append(ChatRow(id: close.id, kind: .end(end), at: close.at))
                }
                return
            }
            let row = rows[reply]
            let words: String
            let kind: Kind
            switch row.kind {
            case let .answer(text, _, _):
                words = text
                kind = .answer(text: text, live: false, end: footer)
            case let .plan(text, _, _):
                words = text
                kind = .plan(text: text, live: false, end: footer)
            default:
                return
            }
            if reply == rows.count - 1 {
                rows[reply] = ChatRow(id: row.id, kind: kind, at: row.at)
            } else {
                rows.append(ChatRow(id: "foot.\(row.id)", kind: .end(footer, words: words), at: row.at))
            }
        }
        for item in items {
            switch item.body {
            case let .person(said, by):
                fold(ended: true)
                rows.append(ChatRow(id: item.id, kind: .person(said, by: by), at: item.at))
            case .text, .reasoning, .canvasFile, .sources, .tool, .pictures:
                turn.append(item)
            case let .turn(how, ms):
                fold(ended: true, close: item, end: End(how: how, ms: ms))
            case let .note(note):
                fold(ended: true)
                rows.append(ChatRow(id: item.id, kind: .note(note), at: item.at))
            }
        }
        fold(ended: !live)
        if let starting {
            rows.append(ChatRow(id: starting.id, kind: .person(starting.said, by: starting.by), at: 0))
        }
        return rows
    }
}

extension ChatItem {
    var answers: Bool {
        switch body {
        case let .text(text, _):
            !text.isEmpty
        case let .tool(tool):
            if case let .plan(text)? = tool.detail {
                tool.state != .asking && !text.isEmpty
            } else {
                false
            }
        default:
            false
        }
    }
}

extension [ChatItem] {
    var tools: [ChatTool] {
        compactMap { item in
            if case let .tool(tool) = item.body {
                return tool
            }
            return nil
        }
    }
}
