import Foundation
import Observation

@MainActor
@Observable
public final class DosiStore {
    public private(set) var status = DosiStatus()
    public private(set) var snapshot: DosiSnapshot?
    public private(set) var canvases: [RuntimeSession] = []
    public private(set) var rows: [DosiRowPlan] = []
    public private(set) var earlier = false
    public private(set) var loadingEarlier = false
    private let unsent: UnsentWords
    public private(set) var attachments = DraftAttachments()
    public private(set) var sending = false
    public private(set) var openQuestions: [DosiItem] = []
    public private(set) var hasItems = false

    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private var kept: [DosiItem] = []
    @ObservationIgnored private var writings: [String: ChatWriting] = [:]

    public init(commands: CommandSink) {
        self.commands = commands
        unsent = UnsentWords(commands: commands)
    }

    public var draft: String {
        get { unsent.text }
        set { unsent.text = newValue }
    }

    public var items: [DosiItem] {
        access(keyPath: \.items)
        return kept
    }

    public func writing(_ item: String) -> ChatWriting? {
        writings[item]
    }

    /// There is something in the box.
    public var typed: Bool {
        !unsent.isBlank || !attachments.isEmpty
    }

    /// What is in the box can go.
    public var complete: Bool {
        typed && !sending && attachments.preparing == 0
    }

    public var queued: [DosiQueued] {
        snapshot?.queued ?? []
    }

    public func waiting(_ item: DosiItem) -> DosiAsk? {
        snapshot?.asks.first { $0.item == item.id }
    }

    public func reset() {
        status = DosiStatus()
        snapshot = nil
        canvases = []
        rows = []
        show([])
        earlier = false
        loadingEarlier = false
        unsent.forget()
        attachments.discard()
        attachments = DraftAttachments()
        sending = false
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "dosi.status":
            let next: DosiStatus = try event.value("dosi")
            if status != next { status = next }
        case "dosi.snapshot": try apply(event.value("dosi"))
        case "dosi.item": if case let .dosi(item) = event.frequent { upsert(item) }
        case "dosi.canvases":
            let next: [RuntimeSession] = try event.value("canvases")
            if canvases != next { canvases = next }
        case "dosi.rows": rows = try Array(rows.prefix(event.value("from"))) + event.value("rows")
        default: throw UntakenEvent()
        }
    }

    public func canvas(on device: String?) -> RuntimeSession? {
        device.flatMap { device in canvases.first { $0.hostDeviceId == device } }
    }

    /// What an item put on Dosi's canvas, while it is there.
    public func canvas(showing item: DosiItem) -> (session: RuntimeSession, shown: CanvasShown)? {
        guard let place = rows.lazy.compactMap({ $0.place(of: item) }).first, let session = canvases.first(where: { $0.id == place.session }),
              let shown = session.canvas?.shown(place.key) else { return nil }
        return (session, shown)
    }

    /// The person wants Dosi to answer on this computer.
    public func pick(_ computer: DosiComputer) {
        status.computer = computer
        commands.send("dosi.pick", ["device": .string(computer.device)])
    }

    /// Adds words that the person said.
    public func write(_ words: String) {
        unsent.append(words)
    }

    public func ask(about words: String) {
        unsent.line(words)
    }

    /// The newest open question about a session. `find` finds the session that a question names.
    public func question(about session: String, find: (String) -> RuntimeSession?) -> (DosiItem, DosiQuestion)? {
        for item in openQuestions.reversed() {
            if case let .question(question) = item.body, let reference = question.terminal, find(reference)?.id == session {
                return (item, question)
            }
        }
        return nil
    }

    private func apply(_ next: DosiSnapshot) {
        let replaced = next.conversation?.id != snapshot?.conversation?.id
        snapshot = next
        unsent.open(.dosi)
        if !replaced, next.earlier, let first = next.items.first, let start = kept.firstIndex(where: { $0.id == first.id }) {
            show(Array(kept[..<start]) + next.items)
        } else {
            show(next.items)
            earlier = next.earlier
        }
    }

    private func upsert(_ item: DosiItem) {
        guard let index = kept.firstIndex(where: { $0.id == item.id }) else {
            withMutation(keyPath: \.items) { kept.append(item) }
            itemsChanged()
            follow(item)
            return
        }
        if kept[index].grows(into: item) {
            kept[index] = item
        } else {
            withMutation(keyPath: \.items) { kept[index] = item }
            itemsChanged()
        }
        follow(item)
    }

    private func show(_ items: [DosiItem]) {
        if kept != items {
            withMutation(keyPath: \.items) { kept = items }
            itemsChanged()
        }
        let present = Set(kept.map(\.id))
        writings = writings.filter { present.contains($0.key) }
        kept.forEach(follow)
    }

    private func itemsChanged() {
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
        guard complete else { return false }
        let typed = draft
        let pictures = attachments.pictures
        let files = attachments.files
        sending = true
        attachments.holdForSend()
        defer {
            attachments.finishSend()
            if attachments === self.attachments {
                sending = false
            }
        }
        try await send(typed, context: context, to: computer, pictures: pictures.map(\.data), files: files.map(\.url), drafted: true)
        guard attachments === self.attachments else { return false }
        unsent.sent(typed)
        attachments.sent(pictures, files)
        return true
    }

    /// `drafted` says that these are the words of the box.
    public func send(
        _ text: String, context: DosiContext, to computer: DosiComputer? = nil, pictures: [Data] = [], files: [URL] = [], drafted: Bool = false,
    ) async throws {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty || !pictures.isEmpty || !files.isEmpty else { return }
        let owner = attachments
        @MainActor func send(_ written: [URL]) async throws {
            guard attachments === owner else { throw RuntimeError.unavailable }
            _ = try await commands.request("dosi.send", [
                "text": .string(text), "context": context.json, "device": computer.map { .string($0.device) }, "drafted": .bool(drafted),
                "pictures": written.isEmpty ? nil : .strings(written.map(\.path)), "files": files.isEmpty ? nil : .strings(files.map(\.path)),
            ])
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
        commands.perform("dosi.answer", ["itemId": .string(item.id), "choices": .strings(choices)])
    }

    public func renew() {
        commands.perform("dosi.new")
    }

    public func choose(_ change: AgentChoiceChange, on computer: DosiComputer? = nil) async throws {
        _ = try await commands.request("dosi.setup", ["change": change.json, "computer": computer.map { .string($0.device) }])
    }

    public func read(_ file: DosiFile.Kind) async throws -> DosiFile {
        try await commands.request("dosi.file.read", ["file": .string(file.rawValue)]).value("file")
    }

    public func write(_ text: String?, to file: DosiFile.Kind, expectedRevision: String) async throws -> DosiFile {
        try await commands.request("dosi.file.write", [
            "file": .string(file.rawValue),
            "text": text.map(JSONValue.string) ?? .null,
            "expectedRevision": .string(expectedRevision),
        ]).value("file")
    }

    public func loadEarlier() async throws {
        guard earlier, !loadingEarlier, let first = items.first else { return }
        loadingEarlier = true
        defer { loadingEarlier = false }
        let page: DosiPage = try await commands.request("dosi.history", ["before": .string(first.id)]).value("page")
        guard kept.first?.id == first.id else { return }
        let present = Set(kept.map(\.id))
        show(page.items.filter { !present.contains($0.id) } + kept)
        earlier = page.earlier
    }
}

private extension DosiItem {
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
