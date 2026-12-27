import Foundation
import Observation
import os

public struct ChatTarget: Equatable {
    fileprivate let chat: ObjectIdentifier
    fileprivate let destination: String
    fileprivate let draftKey: String?
    public let question: ChatAsk?
}

@MainActor
@Observable
public final class SessionChat {
    public private(set) var destination = ""
    public private(set) var loaded = false
    public private(set) var state = ChatState.away
    public private(set) var now: ChatNow?
    public private(set) var facts = ChatFacts()
    public private(set) var workingHelpers: [ChatHelper] = []
    public private(set) var queued: [ChatQueued] = []
    public private(set) var tasks: [ChatTask] = []
    public private(set) var commands: [ChatCommand] = []
    public private(set) var settings: [ChatSetting] = []
    public private(set) var peers: [ChatPeer] = []
    let link: ChatLink
    private let replies = ChatReplies()
    private let unsent: UnsentWords
    /// What the engine kept. It comes just before the conversation that it belongs to.
    @ObservationIgnored private var kept: ChatDraft?
    public private(set) var attachments = DraftAttachments()

    /// The question that the box answers. A message that is begun keeps the box when a question comes, because its words would
    /// answer it. The box turns to the question when the message is sent or given up, or when the person wants to answer in words.
    public var answering: ChatAsk? {
        guard let reply = replies.current, reply.begun || !(writing || hasMessage) else { return nil }
        return reply.ask
    }

    private var hasMessage: Bool {
        !unsent.isBlank || quote != nil || !attachments.isEmpty
    }

    /// The person began a message that is not in the box yet: they speak it, or a keyboard on the screen is up for it.
    public var writing = false

    /// A message has the box while the agent asks something that takes words.
    public var canTurnToQuestion: Bool {
        guard let question else { return false }
        return answering == nil && question.body != .terminal
    }

    /// The person wants to answer in words. A message that they began steps aside until the question is closed.
    public func turnToQuestion() {
        if canTurnToQuestion { replies.turnToCurrent() }
    }

    /// What stands in the box.
    public var draft: String {
        get { self[wordsFor: answering] }
        set { self[wordsFor: answering] = newValue }
    }

    /// The words for a question, or without one those of the message. Words for a question that is gone go nowhere.
    public subscript(wordsFor ask: ChatAsk?) -> String {
        get { reply(to: ask)?.text ?? unsent.words.text }
        set {
            if let reply = reply(to: ask) {
                if reply.text != newValue { reply.text = newValue }
            } else if ask == nil || ask == answering {
                unsent.text = newValue
            }
        }
    }

    private func reply(to ask: ChatAsk?) -> ChatReplies.Reply? {
        guard let reply = replies.current, reply.ask == ask, reply.ask.body != .terminal else { return nil }
        return reply
    }

    /// Counts the unsent messages that came back into the message box.
    public var draftsRestored: Int { unsent.restored }
    public var literalDraft: Bool { unsent.words.literal }
    public var drafted = 0
    public var quote: String? {
        get { unsent.words.quote }
        set { unsent.edit(MessageWords(text: unsent.words.text, literal: literalDraft, quote: newValue)) }
    }

    private var sendingAttachments: DraftAttachments?
    public var sending: Bool { sendingAttachments != nil }

    @ObservationIgnored let session: String
    private let transcript = ChatTranscript()
    @ObservationIgnored private var revision: UInt64 = 0
    let pictureLoads = ChatPictureLoads()

    init(store: ChatStore, session: String, commands: CommandSink) {
        self.session = session
        link = ChatLink(store: store, session: session)
        unsent = UnsentWords(commands: commands)
        link.onFrame = { [weak self] in self?.receive($0) }
    }

    public var items: [ChatItem] { transcript.items }
    public var isEmpty: Bool { transcript.isEmpty }

    /// The row plan indexes these items. Hidden tiles keep both without observing each revision.
    public func transcript(observing: Bool) -> (rows: [ChatRowPlan], items: [ChatItem]) {
        (transcript.rows, observing ? transcript.items : transcript.kept)
    }

    public func writing(_ item: String) -> ChatWriting? {
        transcript.writing(item)
    }

    public func item(_ id: String) -> ChatItem? {
        items.last { $0.id == id }
    }

    public func control(of draft: String) -> ChatControl? {
        guard answering == nil, quote == nil, attachments.isEmpty, !literalDraft else { return nil }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.hasPrefix("/") else { return nil }
        let name = text.dropFirst()
        return commands.first { $0.name == name }?.opens
    }

    public var question: ChatAsk? { replies.current?.ask }
    public var pendingAnswers: Int { replies.sent }

    public var unconfirmedAnswer: ChatAsk? {
        guard let reply = replies.current, reply.state == .unconfirmed else { return nil }
        return reply.ask
    }

    public var working: Bool {
        state == .working || state == .asking
    }

    public var linked: Bool { link.isLive }
    public var failure: String? { link.failure }
    public var canReopen: Bool { link.canReopen }

    /// The chat takes what a person does now: it is connected, and an agent runs in the session.
    public var canWrite: Bool {
        linked && state != .away
    }

    /// The message box is open. Its words stay on this device until they are sent, so the box does not close while
    /// the connection is away.
    public var canCompose: Bool {
        loaded && state != .away && answering?.body != .terminal
    }

    public var replyTarget: ChatTarget? {
        guard canCompose else { return nil }
        return ChatTarget(chat: ObjectIdentifier(self), destination: destination, draftKey: facts.draftKey, question: answering)
    }

    private func place(of conversation: String?) -> DraftPlace? {
        conversation.map { .chat(session: session, conversation: $0) }
    }

    private func sameDraft(as target: ChatTarget) -> Bool {
        if let place = place(of: target.draftKey) { return place == unsent.place }
        return target.destination == destination
    }

    /// The box takes a message. While the agent asks something, a message waits for it behind the question.
    public var canWriteMessage: Bool {
        canWrite && answering == nil
    }

    public var messageDestination: String? {
        canWrite && !sending ? destination : nil
    }

    public func reopenIfNeeded() {
        link.reopenIfNeeded()
    }

    public func watch() async {
        link.attach()
        defer { link.detach() }
        await untilCancelled()
    }

    /// SwiftUI can retain the previous tile after it leaves the session list.
    /// Release its history and detach it from the account at removal.
    func retire() {
        link.retire()
        loaded = false
        clearHistory()
        unsent.forget()
        replaceAttachments()
        replies.forget()
        queued = []
    }

    private func replaceAttachments() {
        attachments.discard()
        attachments = DraftAttachments()
    }

    func releaseIdleHistory() {
        guard !link.isWatched, loaded else { return }
        loaded = false
        replies.forgetUntouched()
        clearHistory()
    }

    @discardableResult
    public func submit() -> Bool {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canWrite, let target = replyTarget, !sending else { return false }
        if let question = target.question {
            return !text.isEmpty && answer(question, .deny(text))
        }
        guard !text.isEmpty || quote != nil || !attachments.isEmpty, attachments.preparing == 0,
              let pipe = link.pipe else { return false }
        let message = unsent.words
        let sentPictures = attachments.pictures
        let sentFiles = attachments.files
        sendingAttachments = attachments
        attachments.holdForSend()
        link.attach()
        attachments.refusal = nil
        Task { [attachments] in
            defer {
                attachments.finishSend()
                sendingAttachments = nil
                link.detach()
            }
            do {
                try await pipe.sendMessage(message, to: target.destination, of: target.draftKey,
                                           pictures: sentPictures.map(\.data), files: sentFiles.map(\.url))
                attachments.sent(sentPictures, sentFiles)
                // A chat that has not named its conversation yet can begin anew, and the box still shows this message.
                if sameDraft(as: target) || (target.draftKey == nil && unsent.place == nil) {
                    unsent.sent(message)
                    if !hasMessage { turnToQuestion() }
                }
            } catch {
                attachments.refusal = .said(error.localizedDescription)
            }
        }
        return true
    }

    public func sendShared(
        _ text: String, attachments: DraftAttachments, to expected: String, stillCurrent: @MainActor @Sendable () -> Bool,
    ) async throws {
        guard messageDestination == expected, let pipe = link.pipe else { throw RuntimeError.unavailable }
        link.attach()
        sendingAttachments = attachments
        attachments.holdForSend()
        defer {
            attachments.finishSend()
            sendingAttachments = nil
            link.detach()
        }
        try await pipe.sendMessage(MessageWords(text: text, literal: true), to: expected, of: nil,
                                   pictures: attachments.pictures.map(\.data), files: attachments.files.map(\.url))
        {
            destination == expected && canWrite && stillCurrent()
        }
    }

    public func write(_ words: String, focus: Bool = true) {
        guard !words.isEmpty else { return }
        unsent.append(words)
        if focus, answering == nil { drafted += 1 }
    }

    /// Adds words from elsewhere, such as the canvas, on a line of their own.
    public func begin(_ words: String) {
        guard !words.isEmpty else { return }
        unsent.line(words)
        if answering == nil { drafted += 1 }
    }

    public func keepDictation(_ words: String, for target: ChatTarget) {
        guard !words.isEmpty, target.chat == ObjectIdentifier(self), link.isListed else { return }
        if target.question != nil, target == replyTarget {
            draft = TalkWords.joined(draft, words)
        } else if let place = place(of: target.draftKey) {
            unsent.append(words, at: place)
        } else if sameDraft(as: target) {
            unsent.append(words)
        }
    }

    public func picks(for ask: ChatAsk) -> [Int: [ChatPick]] {
        replies.picks(for: ask)
    }

    public func pick(_ picks: [ChatPick], at index: Int, for ask: ChatAsk) {
        replies.pick(picks, at: index, for: ask)
    }

    @discardableResult
    public func answer(_ ask: ChatAsk, _ answer: ChatAnswer) -> Bool {
        guard canWrite, ask.body != .terminal, let reply = replies.current, reply.ask == ask else { return false }
        let sent = request(.answer(ask: ask.id, answer))
        reply.answered(answer, sent: sent)
        return sent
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
        guard let frame = try? JSONEncoder().encode(request.json(destination: destination, revision: revision)) else { return false }
        return link.send(frame)
    }

    func receive(_ frame: Data) {
        let decoded: ChatFrame
        do {
            decoded = try JSONDecoder().decode(ChatFrame.self, from: frame)
        } catch {
            Logger.app.error("A chat frame could not be read: \(error.localizedDescription, privacy: .public)")
            if linked { link.renew() }
            return
        }
        switch decoded {
        case let .snapshot(snapshot):
            show(snapshot)
            link.caughtUp()
        case let .draft(draft):
            kept = draft
        case let .answerRejected(id):
            if linked { replies.rejected(id) }
        case let .update(update):
            guard linked, loaded, update.revision > revision else { return }
            guard update.revision == revision + 1 else { return link.renew() }
            // The draft key and the closing question can arrive in either order in one revision.
            var questions: [ChatAsk]?
            for change in update.changes {
                guard apply(change, questions: &questions) else { return link.renew() }
            }
            if let questions { updateQuestions(questions) }
            if let outline = update.outline {
                guard transcript.outline(from: outline.from, outline.rows) else { return link.renew() }
            }
            revision = update.revision
        }
    }

    private func changeDestination(_ next: String) {
        guard destination != next else { return }
        // A provider can rebuild the same conversation. Retire questions against the old draft
        // before following the new key. Keep each decision tied to its original question.
        if unsent.place != nil {
            updateQuestions([])
        } else {
            replies.forget()
            if !destination.isEmpty { replaceAttachments() }
        }
        destination = next
        transcript.clear()
    }

    private func follow(_ conversation: String?) {
        let next = place(of: conversation)
        guard next != unsent.place else { return }
        if unsent.place != nil { replaceAttachments() }
        let words = kept?.key == conversation ? kept?.draft : nil
        kept = nil
        unsent.move(to: next, kept: words ?? MessageWords())
    }

    private func updateQuestions(_ next: [ChatAsk], renewed: Bool = false) {
        for words in replies.follow(next, renewed: renewed) {
            write(words, focus: false)
        }
    }

    private func show(_ snapshot: ChatSnapshot) {
        changeDestination(snapshot.destination)
        follow(snapshot.facts.draftKey)
        updateQuestions(snapshot.asks, renewed: true)
        revision = snapshot.revision
        put(\.loaded, true)
        put(\.state, snapshot.state)
        put(\.now, snapshot.now)
        put(\.facts, snapshot.facts)
        transcript.show(snapshot.items, in: snapshot.rows)
        put(\.queued, snapshot.queued)
        put(\.tasks, snapshot.tasks)
        put(\.commands, snapshot.commands)
        put(\.settings, snapshot.settings)
        put(\.peers, snapshot.peers)
        put(\.workingHelpers, snapshot.helpers)
    }

    private func put<Value: Equatable>(_ part: ReferenceWritableKeyPath<SessionChat, Value>, _ value: Value) {
        if self[keyPath: part] != value {
            self[keyPath: part] = value
        }
    }

    /// False when the change does not fit what is here.
    private func apply(_ change: ChatChange, questions: inout [ChatAsk]?) -> Bool {
        switch change {
        case .insert, .item, .text, .toolText, .remove:
            return transcript.apply(change)
        case let .asks(asks):
            questions = asks
        case let .queued(queued):
            put(\.queued, queued)
        case let .tasks(tasks):
            put(\.tasks, tasks)
        case let .helpers(helpers):
            put(\.workingHelpers, helpers)
        case let .commands(commands):
            put(\.commands, commands)
        case let .settings(settings):
            put(\.settings, settings)
        case let .peers(peers):
            put(\.peers, peers)
        case let .facts(facts):
            follow(facts.draftKey)
            put(\.facts, facts)
        case let .state(state, now):
            put(\.state, state)
            put(\.now, now)
        case let .reset(destination):
            changeDestination(destination)
            questions = nil
            clearHistory()
        }
        return true
    }

    private func clearHistory() {
        transcript.clear()
        put(\.tasks, [])
        put(\.workingHelpers, [])
    }
}
