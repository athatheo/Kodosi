import CoreGraphics
import Foundation
import Observation
import os

/// A live answer, thought, plan or command preview. Only views reading the text follow each edit.
@MainActor
@Observable
public final class ChatWriting {
    public private(set) var text: String
    public private(set) var rewritten = 0

    init(_ text: String) {
        self.text = text
    }

    func append(_ more: String) -> String {
        text += more
        return text
    }

    func set(_ text: String) {
        guard self.text != text else { return }
        if !text.hasPrefix(self.text) {
            rewritten += 1
        }
        self.text = text
    }
}

@MainActor
@Observable
public final class SessionChat {
    public private(set) var destination = ""
    public private(set) var loaded = false
    public private(set) var state = ChatState.away
    public private(set) var now: ChatNow?
    public private(set) var facts = ChatFacts()
    public private(set) var isEmpty = true
    public private(set) var workingHelpers: [ChatItem] = []
    public private(set) var asks: [ChatAsk] = []
    public private(set) var queued: [ChatQueued] = []
    public private(set) var tasks: [ChatTask] = []
    public private(set) var commands: [ChatCommand] = []
    public private(set) var settings: [ChatSetting] = []
    public private(set) var peers: [ChatPeer] = []
    public private(set) var linked = false
    public private(set) var failure: String?
    private var unconfirmed: [String: ChatAnswer] = [:]
    private var choices: [String: [Int: [String]]] = [:]
    @ObservationIgnored private var recoveredDraft: String?
    public private(set) var answers: [String: ChatAnswer] = [:]
    public var draft = "" {
        didSet {
            if draft != oldValue {
                recoveredDraft = nil
                draftMessage = nil
            }
        }
    }

    public var drafted = 0
    public var quote: String? {
        didSet {
            if quote != oldValue {
                draftMessage = nil
            }
        }
    }

    public let attachments = DraftAttachments()
    public private(set) var sending = false

    @ObservationIgnored private weak var store: CanvasStore?
    @ObservationIgnored let session: String
    @ObservationIgnored private var link: DocumentLink?
    @ObservationIgnored private var openTask: Task<Void, Never>?
    @ObservationIgnored private var watchers = 0
    @ObservationIgnored private var kept: [ChatItem] = []
    @ObservationIgnored private var writings: [String: ChatWriting] = [:]
    @ObservationIgnored private var awaitsSnapshot = true
    @ObservationIgnored private var revision: UInt64 = 0
    @ObservationIgnored private var draftMessage: (id: String, attachments: [UUID])?
    @ObservationIgnored private let pictureLoads = ChatPictureLoads()

    init(store: CanvasStore, session: String) {
        self.store = store
        self.session = session
    }

    /// The items as they are now. Its readers are told of every change but a text that grows:
    /// `writing(_:)` gives that text to the one view that shows it.
    public var items: [ChatItem] {
        access(keyPath: \.items)
        return kept
    }

    public func writing(_ item: String) -> ChatWriting? {
        writings[item]
    }

    public func item(_ id: String) -> ChatItem? {
        items.last { $0.id == id }
    }

    public func control(of draft: String) -> ChatControl? {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.hasPrefix("/") else { return nil }
        let name = text.dropFirst()
        return commands.first { $0.name == name }?.opens
    }

    public var question: ChatAsk? {
        asks.first { answers[$0.id] == nil }
    }

    /// Keep the last choice visible until the host confirms it. A waiting
    /// question takes precedence so typed replies always match the card.
    public var displayedQuestion: ChatAsk? {
        question ?? asks.last
    }

    public var unconfirmedAnswer: ChatAsk? {
        guard let question, unconfirmed[question.id] != nil else { return nil }
        return question
    }

    public var working: Bool {
        state == .working || state == .asking
    }

    public var canWrite: Bool {
        linked && state != .away
    }

    public var canCompose: Bool {
        canWrite && question?.body != .terminal
    }

    public var canReopen: Bool {
        watchers > 0 && link == nil && openTask == nil
    }

    public func reopenIfNeeded() {
        guard canReopen else { return }
        startOpen()
    }

    public func watch() async {
        attach()
        defer { detach() }
        try? await Task.sleep(nanoseconds: .max)
    }

    private func attach() {
        watchers += 1
        reopenIfNeeded()
    }

    private func detach() {
        watchers -= 1
        if watchers == 0 {
            closeLink()
        }
    }

    private func closeLink() {
        openTask?.cancel()
        openTask = nil
        link?.close()
        link = nil
        awaitsSnapshot = true
        linked = false
    }

    func releaseIdleHistory() {
        guard watchers == 0, loaded else { return }
        awaitsSnapshot = true
        loaded = false
        // Keep only questions with pending replies until the host can confirm them.
        asks.removeAll { answers[$0.id] == nil && unconfirmed[$0.id] == nil && choices[$0.id] == nil }
        clearHistory()
        itemsChanged()
    }

    private func startOpen() {
        failure = nil
        guard let link = store?.chatLink(of: session) else { return }
        self.link = link
        link.onFrame = { [weak self] frame in
            MainActor.assumeIsolated { self?.receive(frame) }
        }
        link.onNews = { [weak self, weak link] news in
            MainActor.assumeIsolated { self?.hear(news, on: link) }
        }
        openTask = Task { [weak self] in
            do {
                try await link.open()
                guard let self, self.link === link, !Task.isCancelled else {
                    link.close()
                    return
                }
                openTask = nil
            } catch {
                guard let self, self.link === link else {
                    link.close()
                    return
                }
                openTask = nil
                self.link = nil
                if !Task.isCancelled {
                    failure = error.localizedDescription
                }
            }
        }
    }

    private func hear(_ news: DocumentLink.News, on link: DocumentLink?) {
        guard let link, self.link === link else { return }
        switch news {
        case .open:
            linked = false
            awaitsSnapshot = true
        case let .lost(reason):
            linked = false
            failure = reason
        case .closed:
            closeLink()
            failure = RuntimeError.unavailable.localizedDescription
        }
    }

    @discardableResult
    public func submit() -> Bool {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canCompose else { return false }
        if let question {
            return !text.isEmpty && answer(question, .deny(text))
        }
        guard !text.isEmpty || quote != nil || !attachments.isEmpty, attachments.preparing == 0, !sending, let link else { return false }
        let sentQuote = quote
        let words = if let sentQuote {
            sentQuote.components(separatedBy: .newlines).map { "> " + $0 }.joined(separator: "\n") + (text.isEmpty ? "" : "\n\n" + text)
        } else {
            text
        }
        let destination = destination
        let typed = draft
        let sentPictures = attachments.pictures
        let sentFiles = attachments.files
        let ids = sentPictures.map(\.id) + sentFiles.map(\.id)
        let message = draftMessage.flatMap { $0.attachments == ids ? $0.id : nil } ?? UUIDv7.generate()
        draftMessage = (message, ids)
        sending = true
        attach()
        attachments.refusal = nil
        Task {
            defer {
                sending = false
                detach()
            }
            do {
                try await link.sendMessage(message, words, destination: destination, pictures: sentPictures.map(\.data), files: sentFiles.map(\.url))
                if quote == sentQuote {
                    quote = nil
                }
                if !typed.isEmpty, draft.hasPrefix(typed) {
                    var remaining = draft.dropFirst(typed.count)
                    if remaining.first == " ", remaining.dropFirst().first?.isWhitespace != true {
                        remaining = remaining.dropFirst()
                    }
                    draft = String(remaining)
                }
                attachments.sent(sentPictures, sentFiles)
                draftMessage = nil
            } catch {
                attachments.refusal = .said(error.localizedDescription)
            }
        }
        return true
    }

    /// Sends a standalone message without touching unsent drafts, staged attachments, or pending questions.
    public func sendStandalone(
        _ words: String,
        promptFor: (agent: String, incarnation: String)? = nil,
    ) async -> Bool {
        do {
            try await sendDirect(words, pictures: [], files: [], promptFor: promptFor)
            return true
        } catch {
            return false
        }
    }

    public func sendDirect(
        _ words: String,
        pictures: [Data] = [],
        files: [URL] = [],
        promptFor: (agent: String, incarnation: String)? = nil,
    ) async throws {
        let text = words.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty || !pictures.isEmpty || !files.isEmpty else { throw RuntimeError.unavailable }
        attach()
        defer { detach() }
        let deadline = ContinuousClock.now + .seconds(8)
        while !Task.isCancelled, link != nil, failure == nil {
            let ready = linked && (promptFor == nil || facts.agent != nil)
            if ready || ContinuousClock.now >= deadline {
                break
            }
            try? await Task.sleep(for: .milliseconds(30))
        }
        guard linked, state != .away, question == nil, let link else {
            throw failure.map(RuntimeError.operation) ?? RuntimeError.unavailable
        }
        if let promptFor, facts.agent != promptFor.agent {
            throw RuntimeError.unavailable
        }
        try await link.sendMessage(UUIDv7.generate(), text, destination: destination, pictures: pictures, files: files, promptFor: promptFor)
    }

    /// Adds the words at the end of the draft, whose field then takes the focus for the rest of the
    /// message.
    public func write(_ words: String) {
        draft = TalkWords.joined(draft, words)
        drafted += 1
    }

    public func picture(_ picture: ChatPicture, small: Bool, filling pixels: CGSize? = nil) async -> CGImage? {
        guard !picture.name.isEmpty else { return nil }
        let key = ChatPictureLoads.Key(name: picture.name, small: small)
        if let kept = ChatPictureLoads.kept(key), kept.fills(pixels) {
            return kept.image
        }
        for _ in 0 ..< 2 {
            guard let file = await pictureLoads.file(key, fetch: { [weak self] in await self?.fetchFile(key) }) else { return nil }
            if let decoded = await ChatPictureLoads.decode(file, filling: pixels) {
                ChatPictureLoads.keep(decoded, as: key)
                return decoded.image
            }
        }
        return nil
    }

    public func keptPicture(_ picture: ChatPicture, small: Bool) -> CGImage? {
        ChatPictureLoads.kept(ChatPictureLoads.Key(name: picture.name, small: small))?.image
    }

    public func pictureFile(_ picture: ChatPicture) async throws -> URL {
        guard let link else { throw RuntimeError.unavailable }
        return try await link.picture(picture.name, small: false)
    }

    private func fetchFile(_ key: ChatPictureLoads.Key) async -> URL? {
        guard let link else { return nil }
        do {
            return try await link.picture(key.name, small: key.small)
        } catch is CancellationError {
            return nil
        } catch {
            Logger.app.debug("A picture of a chat did not come: \(error.localizedDescription, privacy: .public)")
            return nil
        }
    }

    public func picks(for ask: ChatAsk) -> [Int: [String]] {
        choices[ask.id] ?? [:]
    }

    public func pick(_ values: [String], at index: Int, for ask: ChatAsk) {
        guard question == ask, case let .question(fields) = ask.body, fields.indices.contains(index) else { return }
        choices[ask.id, default: [:]][index] = values
    }

    @discardableResult
    public func answer(_ ask: ChatAsk, _ answer: ChatAnswer) -> Bool {
        guard canCompose, question == ask else { return false }
        guard request(.answer(ask: ask.id, answer)) else {
            unconfirmed[ask.id] = answer
            return false
        }
        if case .deny(.some) = answer {
            draft = ""
        }
        unconfirmed[ask.id] = nil
        answers[ask.id] = answer
        recoverReply()
        return true
    }

    public func unqueue(_ queued: ChatQueued) {
        request(.unqueue(queued.id))
    }

    @discardableResult
    public func handOff(_ peer: ChatPeer) -> Bool {
        canWrite && peers.contains(peer) && request(.handOff(terminal: peer.terminal))
    }

    public func stop() {
        guard working else { return }
        request(.stop)
    }

    public func askSettings() {
        guard canWrite else { return }
        request(.settings)
    }

    public func set(_ setting: ChatSetting, to value: String) {
        guard canWrite, !setting.locked, let index = settings.firstIndex(of: setting),
              request(.set(key: setting.key, value: value)) else { return }
        settings[index].value = value
        settings[index].refusal = nil
    }

    @discardableResult
    private func request(_ request: ChatRequest) -> Bool {
        guard linked, let link,
              let frame = try? JSONEncoder().encode(request.json(destination: destination, revision: revision)) else { return false }
        guard link.send(frame) else {
            linked = false
            awaitsSnapshot = true
            return false
        }
        return true
    }

    func receive(_ frame: Data) {
        let decoded: ChatFrame
        do {
            decoded = try JSONDecoder().decode(ChatFrame.self, from: frame)
        } catch {
            Logger.app.error("A chat frame could not be read: \(error.localizedDescription, privacy: .public)")
            if !awaitsSnapshot {
                renew()
            }
            return
        }
        switch decoded {
        case let .snapshot(snapshot):
            awaitsSnapshot = false
            show(snapshot)
            linked = true
            failure = nil
        case let .answerRejected(id):
            guard !awaitsSnapshot, let answer = answers.removeValue(forKey: id) else { return }
            unconfirmed[id] = answer
            if question?.id == id {
                recoverReply()
            }
        case let .update(update):
            guard !awaitsSnapshot, loaded, update.revision > revision else { return }
            guard update.revision == revision + 1 else {
                renew()
                return
            }
            for change in update.changes {
                apply(change)
            }
            revision = update.revision
            if update.changes.contains(where: \.changesItems) {
                itemsChanged()
            }
        }
    }

    private func updateQuestions(_ next: [ChatAsk], destination: String, snapshot: Bool) {
        let previous = unconfirmedAnswer
        if snapshot, !answers.isEmpty {
            // A bridge receipt only confirms dispatch. A question still open on the host needs review.
            unconfirmed.merge(answers) { _, latest in latest }
            answers.removeAll()
        }
        func remains(_ id: String) -> Bool {
            self.destination == destination && next.contains { $0.id == id && asks.contains($0) }
        }
        if !answers.isEmpty {
            answers = answers.filter { remains($0.key) }
        }
        if !unconfirmed.isEmpty {
            unconfirmed = unconfirmed.filter { remains($0.key) }
        }
        if !choices.isEmpty {
            choices = choices.filter { remains($0.key) }
        }
        put(\.asks, next)
        if previous != unconfirmedAnswer {
            recoverReply()
        }
    }

    private func recoverReply() {
        if let recoveredDraft, draft == recoveredDraft {
            draft = ""
        }
        recoveredDraft = nil
        guard draft.isEmpty, let ask = unconfirmedAnswer, case let .deny(text?) = unconfirmed[ask.id] else { return }
        draft = text
        recoveredDraft = text
    }

    private func show(_ snapshot: ChatSnapshot) {
        updateQuestions(snapshot.asks, destination: snapshot.destination, snapshot: true)
        if destination != snapshot.destination {
            writings = [:]
            destination = snapshot.destination
        }
        revision = snapshot.revision
        put(\.loaded, true)
        put(\.state, snapshot.state)
        put(\.now, snapshot.now)
        put(\.facts, snapshot.facts)
        if kept != snapshot.items {
            withMutation(keyPath: \.items) { kept = snapshot.items }
        }
        var live: [String: ChatWriting] = [:]
        for item in kept {
            live[item.id] = writing(for: item)
        }
        writings = live
        put(\.queued, snapshot.queued)
        put(\.tasks, snapshot.tasks)
        put(\.commands, snapshot.commands)
        put(\.settings, snapshot.settings)
        put(\.peers, snapshot.peers)
        itemsChanged()
    }

    private func itemsChanged() {
        put(\.isEmpty, kept.isEmpty)
        put(\.workingHelpers, kept.filter(\.isWorkingHelper))
    }

    private func writing(for item: ChatItem) -> ChatWriting? {
        guard let text = item.liveText else { return nil }
        guard let writing = writings[item.id] else { return ChatWriting(text) }
        writing.set(text)
        return writing
    }

    private func put<Value: Equatable>(_ part: ReferenceWritableKeyPath<SessionChat, Value>, _ value: Value) {
        if self[keyPath: part] != value {
            self[keyPath: part] = value
        }
    }

    private func apply(_ change: ChatChange) {
        switch change {
        case let .prepend(earlier):
            withMutation(keyPath: \.items) { kept.insert(contentsOf: earlier, at: 0) }
            for item in earlier {
                writings[item.id] = writing(for: item)
            }
        case let .item(item):
            withMutation(keyPath: \.items) {
                if let index = kept.lastIndex(where: { $0.id == item.id }) {
                    kept[index] = item
                } else {
                    kept.append(item)
                }
            }
            writings[item.id] = writing(for: item)
        case let .text(id, more), let .toolText(id, more, _):
            guard let index = kept.lastIndex(where: { $0.id == id }) else { return }
            let writing = writings[id]
            let firstWords = writing?.text.isEmpty == true
            let body: ChatBody
            switch (change, kept[index].body) {
            case let (.text, .text(text, live)):
                body = .text(writing?.append(more) ?? text + more, live: live)
            case let (.text, .reasoning(text, live)):
                body = .reasoning(writing?.append(more) ?? text + more, live: live)
            case (.toolText(_, _, let clip), var .tool(tool)):
                switch tool.detail {
                case let .plan(text):
                    tool.detail = .plan(writing?.append(more) ?? text + more)
                case let .command(command, output, background):
                    let words: String
                    if let clip {
                        let units = (output + more).utf16
                        guard clip.head >= 0, clip.tail >= 0, clip.head <= units.count - clip.tail else { return }
                        words = String(decoding: units.prefix(clip.head), as: UTF16.self) + clip.separator
                            + String(decoding: units.suffix(clip.tail), as: UTF16.self)
                        writing?.set(words)
                    } else {
                        words = writing?.append(more) ?? output + more
                    }
                    tool.detail = .command(command: command, output: words, background: background)
                default: return
                }
                body = .tool(tool)
            default: return
            }
            // First words can reveal a row or its disclosure. Later edits only change that row's text.
            if firstWords || writing == nil {
                withMutation(keyPath: \.items) { kept[index].body = body }
            } else {
                kept[index].body = body
            }
        case let .remove(id):
            withMutation(keyPath: \.items) { kept.removeAll { $0.id == id } }
            writings[id] = nil
        case let .asks(asks):
            updateQuestions(asks, destination: destination, snapshot: false)
        case let .queued(queued):
            put(\.queued, queued)
        case let .tasks(tasks):
            put(\.tasks, tasks)
        case let .commands(commands):
            put(\.commands, commands)
        case let .settings(settings):
            put(\.settings, settings)
        case let .peers(peers):
            put(\.peers, peers)
        case let .facts(facts):
            put(\.facts, facts)
        case let .state(state, now):
            put(\.state, state)
            put(\.now, now)
        case let .reset(destination):
            updateQuestions([], destination: destination, snapshot: false)
            self.destination = destination
            clearHistory()
        }
    }

    private func clearHistory() {
        if !kept.isEmpty {
            withMutation(keyPath: \.items) { kept = [] }
        }
        writings = [:]
        put(\.tasks, [])
    }

    private func renew() {
        closeLink()
        reopenIfNeeded()
    }
}

private extension ChatChange {
    var changesItems: Bool {
        switch self {
        case .prepend, .item, .remove, .reset: true
        case .text, .toolText, .asks, .queued, .tasks, .commands, .settings, .peers, .facts, .state: false
        }
    }
}

private extension ChatItem {
    var liveText: String? {
        switch body {
        case let .text(text, true), let .reasoning(text, true): text
        case let .tool(tool): tool.liveText
        default: nil
        }
    }

    var isWorkingHelper: Bool {
        guard case let .tool(tool) = body else { return false }
        return tool.kind == .agent && tool.state == .running
    }
}
