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
        case plan(text: String, live: Bool, end: End?)
        case work([ChatItem])
        case pictures([ChatPicture], text: String)
        case end(End)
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
            let answer: Int? = if ended {
                turn.lastIndex(where: \.answers)
            } else if turn.last?.answers == true {
                turn.count - 1
            } else {
                nil
            }
            var closed = false
            var work: [ChatItem] = []
            func endWork() {
                if let first = work.first {
                    rows.append(ChatRow(id: "work.\(first.id)", kind: .work(work), at: first.at))
                }
                work = []
            }
            for (index, item) in turn.enumerated() {
                if index == answer {
                    endWork()
                    if let row = answerRow(item, end: ended ? end : nil) {
                        rows.append(row)
                        closed = ended
                    }
                } else if case let .text(text, _) = item.body {
                    endWork()
                    rows.append(ChatRow(id: item.id, kind: .answer(text: text, live: false, end: nil), at: item.at))
                } else if case let .pictures(pictures, text) = item.body {
                    endWork()
                    rows.append(ChatRow(id: item.id, kind: .pictures(pictures, text: text), at: item.at))
                } else {
                    work.append(item)
                }
            }
            endWork()
            if let close, !closed, end.says {
                rows.append(ChatRow(id: close.id, kind: .end(end), at: close.at))
            }
        }
        for item in items {
            switch item.body {
            case let .person(said, by):
                fold(ended: true)
                rows.append(ChatRow(id: item.id, kind: .person(said, by: by), at: item.at))
            case .text, .tool, .pictures:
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

    private static func answerRow(_ item: ChatItem, end: End?) -> ChatRow? {
        switch item.body {
        case let .text(text, writing):
            ChatRow(id: item.id, kind: .answer(text: text, live: writing && end == nil, end: end), at: item.at)
        case let .tool(tool):
            if case let .plan(text)? = tool.detail, !text.isEmpty {
                ChatRow(id: item.id, kind: .plan(text: text, live: tool.state.isOpen && end == nil, end: end), at: item.at)
            } else {
                nil
            }
        default:
            nil
        }
    }
}

extension ChatItem {
    var answers: Bool {
        switch body {
        case .text:
            true
        case let .tool(tool):
            if case .plan? = tool.detail {
                tool.state != .asking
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
