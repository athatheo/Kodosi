import Foundation
import Synchronization

struct VideoCalls {
    var frame: @Sendable (VideoFrame) -> Bool = { _ in true }
    var message: @Sendable (Data) -> Void = { _ in }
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
    }

    private enum Heard {
        case nothing
        case news(News, @Sendable (News) -> Void)
        case frame(Data, @Sendable (Data) -> Void)
        case broken
    }

    private static let partBytes = 256 * 1024

    private let commands: CommandSink
    let session: String
    private let key: String
    private let videoPipes: VideoPipes?
    private let state = Mutex(State())

    init(commands: CommandSink, session: String, key: String, videoPipes: VideoPipes? = nil) {
        self.commands = commands
        self.session = session
        self.key = key
        self.videoPipes = videoPipes
    }

    public var pipe: String? {
        state.withLock { $0.pipe }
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
            defer {
                state.pipe = opening
                state.filling = Data()
                state.next = nil
            }
            return state.pipe
        }
        if let earlier {
            videoPipes?.unwatch(earlier)
            _ = commands.post("document.close", ["pipe": .string(earlier)])
        }
        do {
            try await register(opening)
        } catch {
            if forget(opening) {
                videoPipes?.unwatch(opening)
                _ = commands.post("document.close", ["pipe": .string(opening)])
            }
            throw error
        }
    }

    public func send(_ frame: Data) {
        state.withLock { state in
            guard let pipe = state.pipe else { return }
            var offset = 0
            while offset < frame.count {
                let end = min(offset + Self.partBytes, frame.count)
                _ = commands.post("document.send", [
                    "pipe": .string(pipe), "more": .bool(end < frame.count),
                    "data": .string(frame[offset ..< end].base64EncodedString()),
                ])
                offset = end
            }
        }
    }

    @MainActor
    public func sendMessage(_ id: String, _ text: String, pictures: [Data], files: [URL], promptFor: (agent: String, incarnation: String)? = nil) async throws {
        guard let pipe else { throw RuntimeError.unavailable }
        @MainActor func send(_ written: [URL]) async throws {
            var fields: [String: JSONValue] = [
                "pipe": .string(pipe), "messageId": .string(id), "text": .string(text),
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
        guard let pipe else { throw RuntimeError.unavailable }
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
            defer { state.pipe = nil }
            return state.pipe
        }
        guard let pipe else { return }
        videoPipes?.unwatch(pipe)
        _ = commands.post("document.close", ["pipe": .string(pipe)])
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
        state.withLock { $0.registering = pipe }
        defer {
            state.withLock { state in
                if state.registering == pipe {
                    state.registering = nil
                }
            }
        }
        while true {
            do {
                _ = try await commands.request("document.open", [
                    "sessionId": .string(session), "pipe": .string(pipe), "key": .string(key),
                ])
                if self.pipe == pipe {
                    videoPipes?.watch(pipe, by: self)
                }
                return
            } catch RuntimeError.timedOut where self.pipe == pipe {
                _ = commands.post("document.close", ["pipe": .string(pipe)])
            }
        }
    }

    private func renew(_ pipe: String) {
        let renews = state.withLock { state in
            guard state.pipe == pipe else { return false }
            state.filling = Data()
            state.next = nil
            state.registering = pipe
            return true
        }
        guard renews else { return }
        _ = commands.post("document.close", ["pipe": .string(pipe)])
        Task { @MainActor [weak self] in
            guard let self, self.pipe == pipe else { return }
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
