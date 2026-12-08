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
            let answer: Int? = if ended {
                turn.lastIndex(where: \.answers)
            } else if turn.last?.answers == true {
                turn.count - 1
            } else {
                nil
            }

            if ended {
                var trail: [ChatItem] = []
                var outputs: [ChatRow] = []
                var citations: [ChatSource] = []
                var citationsId: String?
                var citationsAt: UInt64 = 0
                var finalAnswer: ChatRow?

                for (index, item) in turn.enumerated() {
                    if index == answer {
                        finalAnswer = answerRow(item, end: End(how: end.how, ms: 0))
                        continue
                    }
                    switch item.body {
                    case let .reasoning(text, _):
                        if !text.isEmpty {
                            trail.append(item)
                        }
                    case .tool:
                        trail.append(item)
                    case let .text(text, _):
                        if !text.isEmpty {
                            trail.append(item)
                        }
                    case let .canvasFile(key, name):
                        outputs.append(ChatRow(id: item.id, kind: .canvasFile(key: key, name: name), at: item.at))
                    case let .pictures(pictures, text):
                        outputs.append(ChatRow(id: item.id, kind: .pictures(pictures, text: text), at: item.at))
                    case let .sources(sources):
                        if citationsId == nil {
                            citationsId = item.id
                            citationsAt = item.at
                        }
                        citations.append(contentsOf: sources)
                    default:
                        break
                    }
                }

                let footerEnd = End(how: end.how, ms: trail.isEmpty ? end.ms : 0)
                let hasTrailing = !outputs.isEmpty || (citationsId != nil && !citations.isEmpty)
                var footerWords: String?
                if let ans = finalAnswer {
                    if hasTrailing {
                        switch ans.kind {
                        case let .answer(text, live, _):
                            finalAnswer = ChatRow(id: ans.id, kind: .answer(text: text, live: live, end: nil), at: ans.at)
                            footerWords = text
                        case let .plan(text, live, _):
                            finalAnswer = ChatRow(id: ans.id, kind: .plan(text: text, live: live, end: nil), at: ans.at)
                            footerWords = text
                        default:
                            break
                        }
                    } else if trail.isEmpty {
                        switch ans.kind {
                        case let .answer(text, live, _):
                            finalAnswer = ChatRow(id: ans.id, kind: .answer(text: text, live: live, end: footerEnd), at: ans.at)
                        case let .plan(text, live, _):
                            finalAnswer = ChatRow(id: ans.id, kind: .plan(text: text, live: live, end: footerEnd), at: ans.at)
                        default:
                            break
                        }
                    }
                }
                if let first = trail.first {
                    rows.append(ChatRow(id: "work.\(first.id)", kind: .work(trail, ms: end.ms), at: first.at))
                }
                if let finalAnswer {
                    rows.append(finalAnswer)
                }
                rows.append(contentsOf: outputs)
                if let citationsId, !citations.isEmpty {
                    rows.append(ChatRow(id: citationsId, kind: .sources(citations), at: citationsAt))
                }
                if let footerWords, let ans = finalAnswer {
                    rows.append(ChatRow(id: "foot.\(ans.id)", kind: .end(footerEnd, words: footerWords), at: ans.at))
                } else if let close, finalAnswer == nil, end.says {
                    rows.append(ChatRow(id: close.id, kind: .end(end, words: nil), at: close.at))
                }
                return
            }

            // Live (in-progress) turn: fold finished steps/reasoning cleanly while keeping active streams and outputs visible.
            var work: [ChatItem] = []
            func endWork() {
                if let first = work.first {
                    rows.append(ChatRow(id: "work.\(first.id)", kind: .work(work, ms: 0), at: first.at))
                }
                work = []
            }
            for (index, item) in turn.enumerated() {
                if index == answer {
                    endWork()
                    if let row = answerRow(item, end: nil) {
                        rows.append(row)
                    }
                } else if case let .text(text, writing) = item.body {
                    if writing || index == turn.count - 1 {
                        endWork()
                        rows.append(ChatRow(id: item.id, kind: .answer(text: text, live: writing, end: nil), at: item.at))
                    } else if !text.isEmpty {
                        work.append(item)
                    }
                } else if case let .pictures(pictures, text) = item.body {
                    endWork()
                    rows.append(ChatRow(id: item.id, kind: .pictures(pictures, text: text), at: item.at))
                } else if case let .reasoning(text, writing) = item.body {
                    if !text.isEmpty {
                        if writing {
                            endWork()
                            rows.append(ChatRow(id: item.id, kind: .reasoning(text: text, live: true), at: item.at))
                        } else {
                            work.append(item)
                        }
                    }
                } else if case let .canvasFile(key, name) = item.body {
                    endWork()
                    rows.append(ChatRow(id: item.id, kind: .canvasFile(key: key, name: name), at: item.at))
                } else if case let .sources(sources) = item.body {
                    endWork()
                    rows.append(ChatRow(id: item.id, kind: .sources(sources), at: item.at))
                } else {
                    work.append(item)
                }
            }
            endWork()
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
