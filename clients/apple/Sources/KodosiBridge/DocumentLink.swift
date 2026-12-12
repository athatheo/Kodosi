import Foundation
import KodosiKit
import Synchronization

struct VideoCalls {
    var frame: @Sendable (VideoFrame) -> Bool = { _ in true }
    var message: @Sendable (Data) -> Void = { _ in }
    var sound: (@Sendable (UInt32, UnsafeBufferPointer<Int16>) -> Void)?
    var stale: @Sendable (Bool) -> Void = { _ in }
}

public final class DocumentLink: Sendable {
    public enum News: Equatable, Sendable {
        case open
        case lost(String?)
        case closed
    }

    private struct State {
        var pipe: String?
        var filling = Data()
        var next: UInt64?
        var registering: String?
        var onFrame: @Sendable (Data) -> Void = { _ in }
        var onNews: @Sendable (News) -> Void = { _ in }
        var video = VideoCalls()

        mutating func prepare(_ pipe: String) {
            self.pipe = pipe
            filling = Data()
            next = nil
            registering = pipe
        }
    }

    private enum Heard {
        case nothing
        case news(News, @Sendable (News) -> Void)
        case frame(Data, @Sendable (Data) -> Void)
        case broken
    }

    private static let retryDelays: [Duration] = [50, 100, 200, 400, 800, 1600].map { .milliseconds($0) }
    private static let partBytes = 256 * 1024

    private let commands: CommandSink
    private let account: CommandSink.Account
    let session: String
    private let key: String
    private let videoPipes: VideoPipes?
    private let state = Mutex(State())

    init(commands: CommandSink, session: String, key: String, videoPipes: VideoPipes? = nil) {
        self.commands = commands
        account = commands.account
        self.session = session
        self.key = key
        self.videoPipes = videoPipes
    }

    public var pipe: String? {
        state.withLock { $0.pipe }
    }

    private var readyPipe: String? {
        state.withLock { $0.next == nil ? nil : $0.pipe }
    }

    public var onFrame: @Sendable (Data) -> Void {
        get { state.withLock { $0.onFrame } }
        set { state.withLock { $0.onFrame = newValue } }
    }

    public var onNews: @Sendable (News) -> Void {
        get { state.withLock { $0.onNews } }
        set { state.withLock { $0.onNews = newValue } }
    }

    var video: VideoCalls {
        get { state.withLock { $0.video } }
        set { state.withLock { $0.video = newValue } }
    }

    func frame(_ frame: VideoFrame) -> Bool {
        video.frame(frame)
    }

    func message(_ json: Data) {
        video.message(json)
    }

    func stale(_ stale: Bool) {
        video.stale(stale)
    }

    func restartVideo() {
        if let pipe {
            videoPipes?.restart(pipe)
        }
    }

    @MainActor
    public func open() async throws {
        let opening = UUIDv7.generate()
        let earlier = state.withLock { state in
            defer { state.prepare(opening) }
            return state.pipe
        }
        if let earlier {
            retire(earlier)
        }
        do {
            try await register(opening)
        } catch {
            if forget(opening) {
                retire(opening)
            }
            throw error
        }
    }

    @discardableResult
    public func send(_ frame: Data) -> Bool {
        var broken: (String, String)?
        let sent = state.withLock { state in
            guard let pipe = state.pipe, state.next != nil else { return false }
            var offset = frame.startIndex
            while offset < frame.endIndex {
                let end = min(offset + Self.partBytes, frame.endIndex)
                let result = commands.post("document.send", [
                    "pipe": .string(pipe), "more": .bool(end < frame.endIndex),
                    "data": .string(frame[offset ..< end].base64EncodedString()),
                ], for: account)
                guard CommandSink.didAcceptSynchronously(result) else {
                    // The runtime may already hold a prefix. No later input can finish that frame.
                    let replacement = UUIDv7.generate()
                    state.prepare(replacement)
                    broken = (pipe, replacement)
                    return false
                }
                offset = end
            }
            return true
        }
        if let (pipe, replacement) = broken {
            reopen(pipe, as: replacement)
        }
        return sent
    }

    @MainActor
    public func sendMessage(_ id: String, _ text: String, destination: String, pictures: [Data], files: [URL], promptFor: (agent: String, incarnation: String)? = nil) async throws {
        guard let pipe = readyPipe, commands.account == account else { throw RuntimeError.unavailable }
        @MainActor func send(_ written: [URL]) async throws {
            guard readyPipe == pipe, commands.account == account else { throw RuntimeError.unavailable }
            var fields: [String: JSONValue] = [
                "pipe": .string(pipe), "messageId": .string(id), "text": .string(text),
                "destination": .string(destination),
                "pictures": .array(written.map { .string($0.path) }), "files": .array(files.map { .string($0.path) }),
            ]
            fields["promptFor"] = promptFor.map { .object(["agent": .string($0.agent), "incarnationId": .string($0.incarnation)]) }
            _ = try await commands.request("chat.send", fields)
        }
        if pictures.isEmpty {
            try await send([])
        } else {
            try await AgentPicture.withFiles(pictures, send)
        }
    }

    @MainActor
    func picture(_ name: String, small: Bool) async throws -> URL {
        guard let pipe = readyPipe, commands.account == account else { throw RuntimeError.unavailable }
        let answer = try await commands.request("chat.picture", [
            "pipe": .string(pipe), "name": .string(name), "small": .bool(small),
        ])
        guard let file = answer.string("file") else {
            throw RuntimeError.invalidResponse(String(localized: "Kodosi got an incomplete answer.", bundle: .module))
        }
        return URL(filePath: file)
    }

    public func close() {
        let pipe = state.withLock { state in
            defer {
                state.pipe = nil
                state.filling = Data()
                state.next = nil
            }
            return state.pipe
        }
        guard let pipe else { return }
        retire(pipe)
    }

    @discardableResult
    private func retire(_ pipe: String) -> Task<Void, Never>? {
        videoPipes?.unwatch(pipe)
        let fields = ["pipe": JSONValue.string(pipe)]
        guard commands.post("document.close", fields, for: account) == Int32(KODOSI_FFI_BUSY) else { return nil }
        return Task { @MainActor [commands, account] in
            for delay in Self.retryDelays {
                try? await Task.sleep(for: delay)
                guard commands.post("document.close", fields, for: account) == Int32(KODOSI_FFI_BUSY) else { return }
            }
        }
    }

    func renewAfterLoss() {
        let pipe = state.withLock { $0.registering == $0.pipe ? nil : $0.pipe }
        if let pipe {
            renew(pipe)
        }
    }

    func receive(_ event: RuntimeEvent) {
        guard let pipe = event.string("pipe"), pipe == self.pipe else { return }
        switch event.type == "document.frame" ? part(event, of: pipe) : news(event, of: pipe) {
        case .nothing:
            break
        case let .news(news, onNews):
            if news == .closed {
                videoPipes?.unwatch(pipe)
            }
            onNews(news)
        case let .frame(frame, onFrame):
            onFrame(frame)
        case .broken:
            renew(pipe)
        }
    }

    private func news(_ event: RuntimeEvent, of pipe: String) -> Heard {
        state.withLock { state in
            guard state.pipe == pipe else { return .nothing }
            switch event.type {
            case "document.opened":
                state.filling = Data()
                state.next = 0
                return .news(.open, state.onNews)
            case "document.lost":
                state.filling = Data()
                state.next = nil
                return .news(.lost(event.string("message")), state.onNews)
            case "document.closed":
                state.pipe = nil
                return .news(.closed, state.onNews)
            default:
                return .nothing
            }
        }
    }

    private func part(_ event: RuntimeEvent, of pipe: String) -> Heard {
        let sequence = event.uint("sequence")
        let more = event.bool("more")
        let data = event.string("data").flatMap { Data(base64Encoded: $0) }
        return state.withLock { state in
            guard state.pipe == pipe, let expected = state.next else { return .nothing }
            guard sequence == expected, let more, let data else { return .broken }
            state.next = expected + 1
            state.filling.append(data)
            guard !more else { return .nothing }
            defer { state.filling = Data() }
            return .frame(state.filling, state.onFrame)
        }
    }

    @MainActor
    private func register(_ pipe: String) async throws {
        defer {
            state.withLock { state in
                if state.registering == pipe {
                    state.registering = nil
                }
            }
        }
        var delays = Self.retryDelays.makeIterator()
        while self.pipe == pipe {
            guard account == commands.account else { throw RuntimeError.accountChanged }
            do {
                _ = try await commands.request("document.open", [
                    "sessionId": .string(session), "pipe": .string(pipe), "key": .string(key),
                ])
                if self.pipe == pipe {
                    videoPipes?.watch(pipe, by: self)
                }
                return
            } catch RuntimeError.timedOut where self.pipe == pipe {
                await retire(pipe)?.value
            } catch let error as RuntimeError where error == .rejected(Int32(KODOSI_FFI_BUSY)) || error == .unavailable {
                guard let delay = delays.next() else { throw error }
                try await Task.sleep(for: delay)
            }
        }
    }

    private func renew(_ pipe: String) {
        let renews = state.withLock { state in
            guard state.pipe == pipe else { return false }
            state.prepare(pipe)
            return true
        }
        if renews {
            reopen(pipe, as: pipe)
        }
    }

    private func reopen(_ old: String, as pipe: String) {
        let closing = retire(old)
        Task { @MainActor [weak self] in
            guard let self, self.pipe == pipe else { return }
            if old != pipe {
                onNews(.lost(nil))
            }
            await closing?.value
            guard self.pipe == pipe else { return }
            do {
                try await register(pipe)
            } catch {
                guard forget(pipe) else { return }
                videoPipes?.unwatch(pipe)
                onNews(.closed)
            }
        }
    }

    private func forget(_ pipe: String) -> Bool {
        state.withLock { state in
            guard state.pipe == pipe else { return false }
            state.pipe = nil
            return true
        }
    }
}
