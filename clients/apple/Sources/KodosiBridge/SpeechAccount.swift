import Foundation
import KodosiKit
import Observation
import Synchronization

@MainActor
@Observable
public final class SpeechAccount {
    public static let shared = SpeechAccount()
    public private(set) var configured = false
    public private(set) var enabled = false
    public private(set) var revision: UInt64 = 0
    public private(set) var region = "us"
    public private(set) var voice = "Emma"
    public var active: UInt64? { enabled ? revision : nil }

    @ObservationIgnored fileprivate weak var commands: CommandSink?
    @ObservationIgnored fileprivate var streams: [String: SpeechStream] = [:]

    public func reset(_ commands: CommandSink) {
        self.commands = commands
        enabled = false
        configured = false
        revision = 0
        region = "us"
        voice = "Emma"
        closeStreams()
    }

    public func receive(_ event: RuntimeEvent) {
        if event.type == "speech.state" {
            let next = event.uint("revision") ?? 0
            let use = event.bool("enabled") == true
            let changed = revision != next || enabled != use
            revision = next
            enabled = use
            configured = event.bool("configured") == true
            region = event.string("region") ?? "us"
            let name = event.string("voice") ?? ""
            voice = name.isEmpty ? "Emma" : name
            if changed { closeStreams() }
        } else if event.type == "speech.frame", let id = event.string("stream"),
                  case let .object(frame) = event.payload["frame"]
        {
            streams[id]?.receive(frame)
        }
    }

    public func save(enabled: Bool, key: String, region: String, voice: String, remove: Bool = false) async throws {
        guard let commands else { throw RuntimeError.unavailable }
        var fields: [String: JSONValue] = [
            "revision": .uint(revision), "enabled": .bool(enabled), "region": .string(region),
            "voice": .string(voice.isEmpty ? "Emma" : voice), "remove": .bool(remove),
        ]
        let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        if enabled, !remove, !trimmed.isEmpty { fields["key"] = .string(trimmed) }
        _ = try await commands.request("speech.save", fields)
    }

    public func report(_ message: String) {
        commands?.onFailure?(message)
    }

    /// A snapshot can restore preferences, but not a missed audio packet or closing frame.
    public func interruptStreams() {
        for stream in Array(streams.values) {
            stream.failed()
        }
    }

    private func closeStreams() {
        for stream in Array(streams.values) {
            stream.close(RuntimeError.accountChanged)
        }
    }
}

@MainActor
public final class SpeechStream {
    private let id = UUIDv7.generate()
    private let commands: CommandSink
    private let revision: UInt64
    private let account: CommandSink.Account
    private let source: [String: JSONValue]
    private let frames: AsyncStream<JSONValue>
    private nonisolated let feed: AsyncStream<JSONValue>.Continuation
    private nonisolated let queued = Mutex((count: 0, flushed: false))
    private var writing: Task<Void, Never>?
    private var closed: Result<Void, any Error>?
    private var waiter: CheckedContinuation<Void, any Error>?

    public var onWords: ((TalkResult) -> Void)?
    public var onAudio: ((Data) -> Void)?
    public var onClose: ((any Error?) -> Void)?

    public init(revision: UInt64, source: [String: JSONValue]) throws {
        let owner = SpeechAccount.shared
        guard let commands = owner.commands, owner.active == revision else { throw RuntimeError.accountChanged }
        self.commands = commands
        self.revision = revision
        account = commands.account
        self.source = source
        // Reserve one place for flush. Finishing closes the queue and drains it in order.
        (frames, feed) = AsyncStream.makeStream(bufferingPolicy: .bufferingOldest(65))
    }

    public static var languages: JSONValue {
        .array(Locale.preferredLanguages.prefix(10).map(JSONValue.string))
    }

    public func open() async throws {
        try Task.checkCancellation()
        guard closed == nil, SpeechAccount.shared.commands === commands, SpeechAccount.shared.active == revision,
              account == commands.account else { throw RuntimeError.accountChanged }
        SpeechAccount.shared.streams[id] = self
        do {
            _ = try await commands.request("speech.open", [
                "revision": .uint(revision), "stream": .string(id), "source": .object(source),
            ])
            try Task.checkCancellation()
            if let closed { return try closed.get() }
        } catch {
            cancel()
            throw error
        }
        guard source["kind"]?.stringValue != "read" else { return }
        writing = Task.detached(priority: .userInitiated) { [weak self, frames, commands, account, id] in
            for await frame in frames {
                guard !Task.isCancelled else { return }
                self?.queued.withLock { pending in
                    pending.count -= 1
                    if pending.count == 0 { pending.flushed = false }
                }
                if await !(Self.post(frame, to: id, commands: commands, account: account)) {
                    if !Task.isCancelled { await self?.failed() }
                    return
                }
            }
            let finish = JSONValue.object(["kind": .string("finish")])
            if await !(Self.post(finish, to: id, commands: commands, account: account)), !Task.isCancelled {
                await self?.failed()
            }
        }
    }

    private nonisolated static func post(_ frame: JSONValue, to id: String, commands: CommandSink, account: CommandSink.Account) async -> Bool {
        let fields = ["stream": JSONValue.string(id), "feed": frame]
        for delay in [0, 5, 10, 20, 40, 80, 160] {
            if delay > 0 { try? await Task.sleep(for: .milliseconds(delay)) }
            guard !Task.isCancelled else { return false }
            let status = commands.post("speech.feed", fields, for: account)
            if status != Int32(KODOSI_FFI_BUSY) { return CommandSink.didAcceptSynchronously(status) }
        }
        return false
    }

    public nonisolated func audio(_ data: Data) throws {
        guard !data.isEmpty else { return }
        let frame = JSONValue.object(["kind": .string("audio"), "data": .string(data.base64EncodedString())])
        try queued.withLock { pending in
            guard pending.count < 64, case .enqueued = feed.yield(frame) else { throw RuntimeError.unavailable }
            pending.count += 1
            pending.flushed = false
        }
    }

    public func flush() {
        queued.withLock { pending in
            guard !pending.flushed, case .enqueued = feed.yield(.object(["kind": .string("flush")])) else { return }
            pending.count += 1
            pending.flushed = true
        }
    }

    public func finish() async throws {
        if let closed { return try closed.get() }
        guard waiter == nil, writing != nil else { throw RuntimeError.unavailable }
        if Task.isCancelled {
            cancel()
            throw CancellationError()
        }
        feed.finish()
        let timeout = Task { [weak self] in
            // A disconnect during shutdown can still deliver the last words after reconnect.
            try await Task.sleep(for: .seconds(25))
            self?.failed()
        }
        defer { timeout.cancel() }
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { waiter = $0 }
        } onCancel: {
            Task { @MainActor [weak self] in self?.cancel() }
        }
    }

    public func cancel() {
        guard closed == nil else { return }
        onClose = nil
        abort(CancellationError())
    }

    public func failed() {
        abort(RuntimeError.unavailable)
    }

    private func abort(_ error: any Error) {
        guard closed == nil else { return }
        let writer = writing
        close(error)
        Task.detached(priority: .userInitiated) { [id, commands, account] in
            await writer?.value
            _ = await Self.post(.object(["kind": .string("cancel")]), to: id, commands: commands, account: account)
        }
    }

    fileprivate func receive(_ frame: [String: JSONValue]) {
        switch frame["kind"]?.stringValue {
        case "words":
            guard let text = frame["text"]?.stringValue, let settled = frame["settled"]?.boolValue,
                  let start = frame["start"]?.doubleValue, let end = frame["end"]?.doubleValue else { return failed() }
            onWords?(TalkResult(words: text, final: settled, start: start / 1000, end: end / 1000))
        case "audio":
            guard let encoded = frame["data"]?.stringValue, let data = Data(base64Encoded: encoded) else { return failed() }
            onAudio?(data)
        case "closed":
            close(frame["problem"]?.stringValue.map(RuntimeError.operation))
        default:
            failed()
        }
    }

    fileprivate func close(_ error: any Error?) {
        guard closed == nil else { return }
        writing?.cancel()
        feed.finish()
        SpeechAccount.shared.streams[id] = nil
        let result: Result<Void, any Error> = error.map { .failure($0) } ?? .success(())
        closed = result
        waiter?.resume(with: result)
        waiter = nil
        let callback = onClose
        onWords = nil
        onClose = nil
        onAudio = nil
        callback?(error)
    }
}
