import Foundation
import Observation

@MainActor
@Observable
public final class DosiStore {
    public private(set) var snapshot: DosiSnapshot?
    public private(set) var canvases: [RuntimeSession] = []
    public private(set) var earlier = false
    public private(set) var loadingEarlier = false
    public private(set) var seenTurn: String?
    public var draft = ""
    public private(set) var attachments = DraftAttachments()
    public private(set) var sending = false
    public private(set) var openQuestions: [DosiItem] = []
    public private(set) var hasItems = false

    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private var primed = false
    @ObservationIgnored private var kept: [DosiItem] = []
    @ObservationIgnored private var writings: [String: ChatWriting] = [:]

    public init(commands: CommandSink) {
        self.commands = commands
    }

    /// The items as they are now. Its readers are told of every change but a text that grows:
    /// `writing(_:)` gives that text to the one view that shows it.
    public var items: [DosiItem] {
        access(keyPath: \.items)
        return kept
    }

    public func writing(_ item: String) -> ChatWriting? {
        writings[item]
    }

    public var state: DosiSnapshot.State {
        snapshot?.state ?? .unavailable
    }

    public var canSend: Bool {
        state == .idle || busy
    }

    public var busy: Bool {
        state == .working || state == .stopping
    }

    public var workingHere: Bool {
        snapshot?.workingHere == true
    }

    public var queued: [DosiQueued] {
        snapshot?.queued ?? []
    }

    public func waiting(_ item: DosiItem) -> DosiComputer? {
        snapshot?.asks.first { $0.item == item.id }?.computer
    }

    public var unseen: Bool {
        guard !busy, let last = items.last, last.turn != seenTurn else { return false }
        if case .person = last.body {
            return false
        }
        return true
    }

    public var pending: Bool {
        guard state == .working, snapshot?.remote == nil else { return false }
        switch items.last?.body {
        case let .question(question)?: return !question.open
        case let body?: return !body.live
        case nil: return true
        }
    }

    public func reset() {
        snapshot = nil
        canvases = []
        show([])
        earlier = false
        loadingEarlier = false
        seenTurn = nil
        primed = false
        draft = ""
        attachments.discard()
        attachments = DraftAttachments()
        sending = false
    }

    public func see() {
        seenTurn = items.last?.turn
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "dosi.snapshot": try apply(event.value("dosi"))
        case "dosi.item": try upsert(event.value("item"))
        case "dosi.canvases": canvases = try event.value("canvases")
        default: break
        }
    }

    public func canvas(on device: String?) -> RuntimeSession? {
        device.flatMap { device in canvases.first { $0.hostDeviceId == device } }
    }

    public func canvas(showing tool: DosiTool, on computer: String?) -> RuntimeSession? {
        let there = canvases.filter { $0.isOwner && $0.otherComputer == computer }
        let matches = there.filter { $0.canvas?.shown(by: tool, in: $0.workingDir) != nil }
        if tool.target?.kind == .file {
            return matches.count == 1 ? matches[0] : nil
        }
        return matches.first ?? there.first
    }

    public func ask(about words: String) {
        let written = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft = written.isEmpty ? words : written + "\n" + words
    }

    public func question(forTerminal session: RuntimeSession) -> (DosiItem, DosiQuestion)? {
        for item in openQuestions.reversed() {
            guard case let .question(question) = item.body, let reference = question.terminal else { continue }
            if refers(reference, to: session.id, named: session.name) {
                return (item, question)
            }
        }
        return nil
    }

    private func apply(_ next: DosiSnapshot) {
        let replaced = next.conversation?.id != snapshot?.conversation?.id
        snapshot = next
        if !replaced, let first = next.items.first, let start = kept.firstIndex(where: { $0.id == first.id }) {
            show(Array(kept[..<start]) + next.items)
        } else {
            show(next.items)
            earlier = next.earlier
        }
        if !primed, next.conversation != nil {
            primed = true
            if !busy {
                seenTurn = items.last?.turn
            }
        }
    }

    private func upsert(_ item: DosiItem) {
        guard let index = kept.firstIndex(where: { $0.id == item.id }) else {
            withMutation(keyPath: \.items) { kept.append(item) }
            syncOpenQuestions()
            follow(item)
            return
        }
        if kept[index].grows(into: item) {
            kept[index] = item
        } else {
            withMutation(keyPath: \.items) { kept[index] = item }
            syncOpenQuestions()
        }
        follow(item)
    }

    private func show(_ items: [DosiItem]) {
        if kept != items {
            withMutation(keyPath: \.items) { kept = items }
        }
        syncOpenQuestions()
        writings = writings.filter { writing in kept.contains { $0.id == writing.key } }
        kept.forEach(follow)
    }

    private func syncOpenQuestions() {
        let has = !kept.isEmpty
        if hasItems != has {
            hasItems = has
        }
        let next = kept.filter {
            if case let .question(question) = $0.body {
                question.open
            } else {
                false
            }
        }
        if next != openQuestions {
            openQuestions = next
        }
    }

    private func follow(_ item: DosiItem) {
        switch item.body {
        case let .text(text, true), let .reasoning(text, true, _):
            if let writing = writings[item.id] {
                writing.set(text)
            } else {
                writings[item.id] = ChatWriting(text)
            }
        default:
            writings[item.id] = nil
        }
    }

    @discardableResult
    public func submit(context: DosiContext, to computer: DosiComputer? = nil) async throws -> Bool {
        let attachments = attachments
        guard !sending, attachments.preparing == 0,
              !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !attachments.isEmpty else { return false }
        let typed = draft
        let pictures = attachments.pictures
        let files = attachments.files
        sending = true
        defer {
            if attachments === self.attachments {
                sending = false
            }
        }
        try await send(typed, context: context, to: computer, pictures: pictures.map(\.data), files: files.map(\.url))
        guard attachments === self.attachments else { return false }
        if !typed.isEmpty, draft.hasPrefix(typed) {
            draft = String(draft.dropFirst(typed.count).drop(while: \.isWhitespace))
        }
        attachments.sent(pictures, files)
        return true
    }

    public func send(_ text: String, context: DosiContext, to computer: DosiComputer? = nil, pictures: [Data] = [], files: [URL] = []) async throws {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty || !pictures.isEmpty || !files.isEmpty else { return }
        let owner = attachments
        @MainActor func send(_ written: [URL]) async throws {
            guard attachments === owner else { throw CancellationError() }
            var fields: [String: JSONValue] = ["text": .string(text)]
            fields["context"] = context.json
            fields["device"] = computer.map { .string($0.device) }
            if !written.isEmpty {
                fields["pictures"] = .array(written.map { .string($0.path) })
            }
            if !files.isEmpty {
                fields["files"] = .array(files.map { .string($0.path) })
            }
            _ = try await commands.request("dosi.send", fields)
        }
        if pictures.isEmpty {
            try await send([])
        } else {
            try await AgentPicture.withFiles(pictures, send)
        }
    }

    public func stop() {
        commands.perform("dosi.stop")
    }

    public func unqueue(_ queued: DosiQueued) {
        commands.perform("dosi.unqueue", ["queuedId": .string(queued.id)])
    }

    public func takeBack(_ item: DosiItem) {
        commands.perform("dosi.unqueue", ["queuedId": .string(item.id)])
    }

    public func use(_ on: Bool) {
        commands.perform("dosi.use", ["on": .bool(on)])
    }

    public func answer(_ item: DosiItem, choices: [String]) {
        guard openQuestions.contains(item) else { return }
        commands.perform("dosi.answer", ["itemId": .string(item.id), "choices": .array(choices.map(JSONValue.string))])
    }

    public func renew() {
        commands.perform("dosi.new")
    }

    public func choose(_ change: AgentChoiceChange) async throws {
        _ = try await commands.request("dosi.setup", ["change": change.json])
    }

    /// The person lets Dosi listen to a call, or with `room` to a meeting that only the microphone
    /// hears. The transcript grows in a file on Dosi's canvas. The call ends at the latest when this
    /// app's connection to the runtime closes.
    public func listen(to source: String, utcOffsetMinutes: Int, notes: Bool, room: Bool) async throws -> DosiListen {
        try await commands.request(
            "dosi.listen.start",
            [
                "source": .string(source), "utcOffsetMinutes": .int(Int64(utcOffsetMinutes)), "notes": .bool(notes),
                "room": .bool(room),
            ],
        ).value("listen")
    }

    /// `until` is the time of the call, in milliseconds, up to which this side has no more words.
    public func hear(call: String, others: Bool, words: [DosiHeardWord], until: Int) {
        let words = words.map { word -> JSONValue in
            var fields: [String: JSONValue] = [
                "text": .string(word.text), "start": .int(Int64(word.start)), "end": .int(Int64(word.end)),
            ]
            if let speaker = word.speaker {
                fields["speaker"] = .int(Int64(speaker))
            }
            return .object(fields)
        }
        commands.perform("dosi.listen.heard", [
            "call": .string(call), "side": .string(others ? "others" : "you"), "words": .array(words), "until": .int(Int64(until)),
        ])
    }

    public func stopListening(_ call: String) async throws {
        _ = try await commands.request("dosi.listen.stop", ["call": .string(call)])
    }

    public func instructions() async throws -> DosiInstructions {
        try await commands.request("dosi.instructions.read").value("instructions")
    }

    public func writeInstructions(_ text: String?) async throws -> DosiInstructions {
        try await commands.request("dosi.instructions.write", ["text": text.map(JSONValue.string) ?? .null]).value("instructions")
    }

    public func memory() async throws -> DosiInstructions {
        try await commands.request("dosi.memory.read").value("memory")
    }

    public func writeMemory(_ text: String?) async throws -> DosiInstructions {
        try await commands.request("dosi.memory.write", ["text": text.map(JSONValue.string) ?? .null]).value("memory")
    }

    public func loadEarlier() async throws {
        guard earlier, !loadingEarlier, let first = items.first else { return }
        loadingEarlier = true
        defer { loadingEarlier = false }
        let page: DosiPage = try await commands.request("dosi.history", ["before": .string(first.id)]).value("page")
        guard kept.first?.id == first.id else { return }
        show(page.items.filter { old in !kept.contains { $0.id == old.id } } + kept)
        earlier = page.earlier
    }
}

private extension DosiItem {
    /// Says whether the other item is this one with more words at the end of a text that Dosi still
    /// writes. Such a change goes to the item's `ChatWriting` and to no reader of the items.
    func grows(into next: DosiItem) -> Bool {
        guard turn == next.turn, at == next.at, computer == next.computer else { return false }
        switch (body, next.body) {
        case let (.text(old, true), .text(new, true)), let (.reasoning(old, true, _), .reasoning(new, true, _)):
            return !old.isEmpty && new.hasPrefix(old)
        default:
            return false
        }
    }
}
