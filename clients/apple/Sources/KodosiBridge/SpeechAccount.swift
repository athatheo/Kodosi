import Foundation
import Observation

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
        if !trimmed.isEmpty { fields["key"] = .string(trimmed) }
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
        (frames, feed) = AsyncStream.makeStream(bufferingPolicy: .bufferingOldest(64))
    }

    public static var languages: JSONValue {
        .array(Locale.preferredLanguages.prefix(10).map(JSONValue.string))
    }

    public func open() async throws {
        try Task.checkCancellation()
        guard closed == nil, SpeechAccount.shared.active == revision, account == commands.account else { throw RuntimeError.accountChanged }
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
                let status = commands.post("speech.feed", ["stream": .string(id), "feed": frame], for: account)
                if !CommandSink.didAcceptSynchronously(status) {
                    await self?.failed()
                    return
                }
            }
        }
    }

    public nonisolated func audio(_ data: Data) throws {
        guard !data.isEmpty else { return }
        try write(["kind": .string("audio"), "data": .string(data.base64EncodedString())])
    }

    private nonisolated func write(_ fields: [String: JSONValue]) throws {
        guard case .enqueued = feed.yield(.object(fields)) else { throw RuntimeError.unavailable }
    }

    public func flush() {
        do { try write(["kind": .string("flush")]) }
        catch { failed() }
    }

    public func finish() async throws {
        if let closed { return try closed.get() }
        do { try write(["kind": .string("finish")]) }
        catch {
            failed()
            throw error
        }
        feed.finish()
        let timeout = Task { [weak self] in
            // A disconnect during shutdown can still deliver the last words after reconnect.
            try await Task.sleep(for: .seconds(25))
            self?.failed()
        }
        defer { timeout.cancel() }
        try await withCheckedThrowingContinuation { waiter = $0 }
    }

    public func cancel() {
        guard closed == nil else { return }
        onClose = nil
        failed()
    }

    public func failed() {
        guard closed == nil else { return }
        if account == commands.account {
            commands.send("speech.feed", ["stream": .string(id), "feed": .object(["kind": .string("cancel")])])
        }
        close(RuntimeError.unavailable)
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
        feed.finish()
        writing?.cancel()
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
