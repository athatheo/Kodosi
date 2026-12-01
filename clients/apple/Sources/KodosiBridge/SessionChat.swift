import CoreGraphics
import Foundation
import KodosiKit
import Observation
import os

@MainActor
@Observable
public final class SessionChat {
    /// The files that the runtime takes in one message, pictures among them, and their bytes together.
    public static let mostFiles = Int(KODOSI_MESSAGE_MAX_FILES)
    public static let mostBytes = Int(KODOSI_MESSAGE_MAX_BYTES)

    public enum Refusal: Equatable, Sendable {
        /// The bytes are no picture that this device reads.
        case unreadable
        /// The message would hold more files, or more of their bytes, than it takes.
        case full
        /// Words that say why: the runtime's for a message that did not go, or why a file did not join it.
        case said(String)
    }

    public private(set) var chat: ChatSnapshot?
    /// True once the pipe is open and the initial snapshot has been received.
    public private(set) var linked = false
    public private(set) var failure: String?
    /// Locally submitted answers by ask ID, until their ask is gone or a fresh snapshot arrives.
    public private(set) var answers: [String: ChatAnswer] = [:]
    public var draft = "" {
        didSet {
            if draft != oldValue {
                draftMessage = nil
            }
        }
    }

    /// Counts the words that came into the draft from outside its field, which then takes the focus.
    public var drafted = 0
    /// The pictures that go with the next message.
    public private(set) var pictures: [ChatDraftPicture] = [] {
        didSet {
            draftMessage = nil
        }
    }

    /// The other files that go with the next message, as they are.
    public private(set) var files: [ChatDraftFile] = [] {
        didSet {
            draftMessage = nil
        }
    }

    /// The pictures and files that get ready for the next message, which Send waits for.
    public private(set) var preparing = 0
    /// The runtime does not have the message that the person sent yet.
    public private(set) var sending = false
    /// Why the last picture or file that the person added did not join them, or the message did not go.
    public private(set) var refusal: Refusal?

    @ObservationIgnored private let store: CanvasStore
    @ObservationIgnored let session: String
    @ObservationIgnored private var link: DocumentLink?
    @ObservationIgnored private var watchers = 0
    /// Ignores incremental updates until the host sends a full snapshot after each pipe open.
    @ObservationIgnored private var awaitsSnapshot = true
    /// The picture or file that got ready last. One gets ready at a time, in the order that the
    /// person gave them, so that a few large photos never take much memory at once.
    @ObservationIgnored private var readying: Task<Void, Never>?
    /// The id of the message that the draft makes. It stays while the person sends the same draft
    /// again, so that a chat that took the message already takes it once.
    @ObservationIgnored private var draftMessage: String?
    @ObservationIgnored private let pictureLoads = ChatPictureLoads()

    init(store: CanvasStore, session: String) {
        self.store = store
        self.session = session
    }

    public var state: ChatState {
        chat?.state ?? .away
    }

    public var items: [ChatItem] {
        chat?.items ?? []
    }

    public var asks: [ChatAsk] {
        chat?.asks ?? []
    }

    public var queued: [ChatQueued] {
        chat?.queued ?? []
    }

    public var tasks: [ChatTask] {
        chat?.tasks ?? []
    }

    public var commands: [ChatCommand] {
        chat?.commands ?? []
    }

    public var settings: [ChatSetting] {
        chat?.settings ?? []
    }

    /// The agents of other terminals that this terminal's agent can reach, in the order to show.
    public var peers: [ChatPeer] {
        chat?.peers ?? []
    }

    /// The control of the chat that a draft of only a command's name opens in place of sending it.
    public func control(of draft: String) -> ChatControl? {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.hasPrefix("/") else { return nil }
        let name = text.dropFirst()
        return commands.first { $0.name == name }?.opens
    }

    public var facts: ChatFacts {
        chat?.facts ?? ChatFacts()
    }

    public var now: ChatNow? {
        chat?.now
    }

    public var question: ChatAsk? {
        asks.first { answers[$0.id] == nil }
    }

    public var working: Bool {
        state == .working || state == .asking
    }

    public var canWrite: Bool {
        linked && state != .away
    }

    public func item(_ id: String) -> ChatItem? {
        chat?.items.last { $0.id == id }
    }

    public func watch() async {
        watchers += 1
        defer {
            watchers -= 1
            if watchers == 0 {
                link?.close()
                link = nil
                linked = false
            }
        }
        if link == nil {
            await connect()
        }
        try? await Task.sleep(nanoseconds: .max)
    }

    private func connect() async {
        let link = store.chatLink(of: session)
        self.link = link
        // Safe because `CanvasStore` delivers chat pipe events on the main actor.
        link.onFrame = { [weak self] frame in
            MainActor.assumeIsolated { self?.receive(frame) }
        }
        link.onNews = { [weak self, weak link] news in
            MainActor.assumeIsolated { self?.hear(news, on: link) }
        }
        do {
            try await link.open()
        } catch {
            if self.link === link {
                self.link = nil
            }
            if !Task.isCancelled {
                failure = error.localizedDescription
            }
        }
    }

    private func hear(_ news: DocumentLink.News, on link: DocumentLink?) {
        guard self.link === link else { return }
        switch news {
        case .open:
            awaitsSnapshot = true
        case let .lost(reason):
            linked = false
            failure = reason
        case .closed:
            self.link = nil
            linked = false
        }
    }

    /// Submitting text while a prompt is pending denies the prompt with that text as feedback so
    /// the agent adjusts and continues; the pictures and files wait for the next message. A message
    /// waits for its pictures and files to get ready, and keeps its words, pictures and files until
    /// the runtime has it.
    @discardableResult
    public func submit() -> Bool {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canWrite else { return false }
        if let question {
            guard !text.isEmpty else { return false }
            draft = ""
            answer(question, .deny(text))
            return true
        }
        guard !text.isEmpty || !pictures.isEmpty || !files.isEmpty, preparing == 0, !sending, let link else { return false }
        let typed = draft
        let sentPictures = pictures
        let sentFiles = files
        let message = draftMessage ?? UUIDv7.generate()
        draftMessage = message
        sending = true
        refusal = nil
        Task {
            defer { sending = false }
            do {
                try await link.sendMessage(message, text, pictures: sentPictures.map(\.data), files: sentFiles.map(\.url))
                if draft.hasPrefix(typed) {
                    draft = String(draft.dropFirst(typed.count).drop(while: \.isWhitespace))
                }
                pictures.removeAll { picture in sentPictures.contains(picture) }
                files.removeAll { file in sentFiles.contains(file) }
                ChatDraftFile.discard(sentFiles)
                draftMessage = nil
            } catch {
                refusal = .said(error.localizedDescription)
            }
        }
        return true
    }

    /// Adds the picture that `load` gives to the next message once it is ready for an agent, if the
    /// message still takes it then. `load` gives `nil` for a picture that cannot be read.
    public func attach(_ load: @escaping () async throws -> Data?) {
        prepare {
            let data = try? await load()
            return { await ChatDraftPicture.ready(data).map(Attached.picture) ?? .refused(.unreadable) }
        }
    }

    /// Adds the file that `load` gives to the next message: a picture that this device reads as a
    /// picture, else the file as it is. `copied` says that the app copied the file for the message,
    /// so that the copy goes once the draft no longer holds it.
    public func attach(file load: @escaping () async throws -> URL, copied: Bool) {
        prepare {
            let file: URL
            do {
                file = try await load()
            } catch {
                let words = error.localizedDescription
                return { .refused(.said(words)) }
            }
            return {
                if let picture = await ChatDraftPicture.ready(file: file) {
                    if copied {
                        FileCopy.remove([file])
                    }
                    return .picture(picture)
                }
                if let ready = await ChatDraftFile.read(file, copied: copied) {
                    return .file(ready)
                }
                if copied {
                    FileCopy.remove([file])
                }
                return .refused(.said(String(localized: "Kodosi cannot read this file.", bundle: .module)))
            }
        }
    }

    private enum Attached {
        case picture(ChatDraftPicture)
        case file(ChatDraftFile)
        case refused(Refusal)
    }

    /// Readies what `load` gives for the next message, after what the person gave before it, and
    /// adds it if the message still takes it then. `load` reads what the person gave at once, and
    /// gives the step that readies it, which waits for its turn.
    private func prepare(_ load: @escaping () async -> () async -> Attached) {
        guard pictures.count + files.count + preparing < Self.mostFiles else {
            refusal = .full
            return
        }
        preparing += 1
        refusal = nil
        let earlier = readying
        readying = Task {
            let ready = await load()
            await earlier?.value
            let attached = await ready()
            preparing -= 1
            let bytes = pictures.reduce(0) { $0 + $1.data.count } + files.reduce(0) { $0 + $1.bytes }
            switch attached {
            case let .picture(picture) where pictures.count + files.count < Self.mostFiles && bytes + picture.data.count <= Self.mostBytes:
                pictures.append(picture)
            case let .file(file) where pictures.count + files.count < Self.mostFiles && bytes + file.bytes <= Self.mostBytes:
                files.append(file)
            case let .file(file):
                ChatDraftFile.discard([file])
                refusal = .full
            case .picture:
                refusal = .full
            case let .refused(why):
                refusal = why
            }
        }
    }

    public func remove(_ picture: ChatDraftPicture) {
        pictures.removeAll { $0.id == picture.id }
        refusal = nil
    }

    public func remove(_ file: ChatDraftFile) {
        files.removeAll { $0.id == file.id }
        ChatDraftFile.discard([file])
        refusal = nil
    }

    /// The picture upright as a view of the chat shows it, decoded just large enough to fill `pixels`,
    /// or all of it: the small copy in the conversation, or the whole picture large. `nil` while the
    /// chat cannot give it.
    public func picture(_ picture: ChatPicture, small: Bool, filling pixels: CGSize? = nil) async -> CGImage? {
        guard !picture.name.isEmpty else { return nil }
        let key = ChatPictureLoads.Key(name: picture.name, small: small)
        if let kept = ChatPictureLoads.kept(key), kept.fills(pixels) {
            return kept.image
        }
        // The runtime may let go of a file that it gave, and fetches it again when asked again.
        for _ in 0 ..< 2 {
            guard let file = await pictureLoads.file(key, fetch: { [weak self] in await self?.fetchFile(key) }) else { return nil }
            if let decoded = await ChatPictureLoads.decode(file, filling: pixels) {
                ChatPictureLoads.keep(decoded, as: key)
                return decoded.image
            }
        }
        return nil
    }

    /// The picture as this device keeps it decoded already, at whatever size.
    public func keptPicture(_ picture: ChatPicture, small: Bool) -> CGImage? {
        ChatPictureLoads.kept(ChatPictureLoads.Key(name: picture.name, small: small))?.image
    }

    /// The file of the whole picture on this device, which the runtime keeps a while.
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

    public func answer(_ ask: ChatAsk, _ answer: ChatAnswer) {
        guard answers[ask.id] == nil, linked else { return }
        answers[ask.id] = answer
        request(.answer(ask: ask.id, answer))
    }

    public func unqueue(_ queued: ChatQueued) {
        request(.unqueue(queued.id))
    }

    /// Asks the agent to go on with the work of `peer`'s agent, which gets no message.
    public func handOff(_ peer: ChatPeer) {
        guard canWrite else { return }
        request(.handOff(terminal: peer.terminal))
    }

    public func stop() {
        request(.stop)
    }

    /// Asks the agent for its own settings, which arrive in `settings`.
    public func askSettings() {
        request(.settings)
    }

    /// Changes one of the agent's settings to `value`, in the words of `ChatSetting.value`. The
    /// change shows at once; the host's next update keeps it or puts the setting back.
    public func set(_ setting: ChatSetting, to value: String) {
        if var chat, let index = chat.settings.firstIndex(where: { $0.key == setting.key }) {
            chat.settings[index].value = value
            chat.settings[index].refusal = nil
            self.chat = chat
        }
        request(.set(key: setting.key, value: value))
    }

    private func request(_ request: ChatRequest) {
        guard let link, let frame = try? JSONEncoder().encode(request.json) else { return }
        link.send(frame)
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
            chat = snapshot
            // Clear pending answers: accepted answers already removed their ask on the host, while
            // any ask still present in the snapshot was never answered (e.g. lost during a drop).
            answers = [:]
            linked = true
            failure = nil
        case let .update(update):
            guard !awaitsSnapshot, var chat, update.revision > chat.revision else { return }
            guard update.revision == chat.revision + 1 else {
                renew()
                return
            }
            for change in update.changes {
                chat.apply(change)
            }
            chat.revision = update.revision
            self.chat = chat
            if !answers.isEmpty {
                answers = answers.filter { answered in chat.asks.contains { $0.id == answered.key } }
            }
        }
    }

    /// Reopens the pipe to force a fresh snapshot after a decode error or revision gap.
    private func renew() {
        guard let link else { return }
        awaitsSnapshot = true
        linked = false
        link.close()
        Task { [weak self] in
            do {
                try await link.open()
            } catch {
                self?.failure = error.localizedDescription
            }
        }
    }
}

extension ChatSnapshot {
    mutating func apply(_ change: ChatChange) {
        switch change {
        case let .item(item):
            if let index = items.lastIndex(where: { $0.id == item.id }) {
                items[index] = item
            } else {
                items.append(item)
            }
        case let .text(id, more):
            append(more, to: id)
        case let .remove(id):
            items.removeAll { $0.id == id }
        case let .asks(asks):
            self.asks = asks
        case let .queued(queued):
            self.queued = queued
        case let .tasks(tasks):
            self.tasks = tasks
        case let .commands(commands):
            self.commands = commands
        case let .settings(settings):
            self.settings = settings
        case let .peers(peers):
            self.peers = peers
        case let .facts(facts):
            self.facts = facts
        case let .state(state, now):
            self.state = state
            self.now = now
        case .reset:
            items = []
            asks = []
            tasks = []
        }
    }

    private mutating func append(_ more: String, to id: String) {
        guard let index = items.lastIndex(where: { $0.id == id }), case let .text(text, live) = items[index].body else { return }
        items[index].body = .text(text + more, live: live)
    }
}
