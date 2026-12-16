import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import Synchronization
import VideoToolbox

public enum VideoPicture: Sendable {
    case waiting
    case live
    case kept

    func stale(_ stale: Bool) -> Self {
        switch (self, stale) {
        case (.live, true): .kept
        case (.kept, false): .live
        default: self
        }
    }
}

public enum VideoShowing: Equatable, Sendable {
    case away(VideoAway)
    case failed
    case live
    case resting
    case opening
}

public enum VideoAway: Equatable, Sendable {
    case sharingOff
    case offline
    case locked
    case anotherAccount
    case asleep
    case unrecorded
}

public struct VideoStill: Sendable {
    public let buffer: CVReadOnlyPixelBuffer
    public let region: CGRect?

    public init(buffer: CVReadOnlyPixelBuffer, region: CGRect?) {
        self.buffer = buffer
        self.region = region
    }
}

public struct VideoSample {
    public let buffer: CMSampleBuffer
    public let region: CGRect?
    public let drawn: (@Sendable () -> Void)?
}

public protocol VideoDisplay: Sendable {
    func enqueue(_ sample: VideoSample) -> Bool
    func detail(_ update: Data)
    func stop()
}

final class VideoChannel<Message: Decodable & Sendable>: Sendable {
    enum Heard: Sendable {
        case news(DocumentLink.News)
        case message(Message)
        case shown(Int, CGRect?)
        case stale(Bool)
    }

    /// Each connection owns its stream and codec headers. An old callback
    /// can only publish into the stream that was created for its link.
    private final class Playback: Sendable {
        let link: DocumentLink
        let teller: AsyncStream<Heard>.Continuation
        let samples = Mutex(VideoSamples())

        init(_ link: DocumentLink, _ teller: AsyncStream<Heard>.Continuation) {
            self.link = link
            self.teller = teller
        }
    }

    private struct State {
        var playback: Playback?
        var display: any VideoDisplay?
        var surface = 0
        var shown = false
        var turn: UInt64?
        var draw = 0
        var region: CGRect?
    }

    private let state = Mutex(State())

    @MainActor private var stopping = false
    @MainActor private var waiting: [UUID: AsyncStream<Void>.Continuation] = [:]

    @MainActor
    func start(_ link: DocumentLink, turn: @escaping @Sendable (Message) -> UInt64? = { _ in nil }) async -> AsyncStream<Heard>? {
        // A replacement view can start watching before the old view's
        // cancelled task has unwound. Keep one connection per feed.
        while !Task.isCancelled, stopping || state.withLock({ $0.playback != nil }) {
            let id = UUID()
            let (end, release) = AsyncStream<Void>.makeStream()
            waiting[id] = release
            for await _ in end {}
            waiting[id] = nil
        }
        guard !Task.isCancelled else { return nil }
        let (heard, teller) = AsyncStream.makeStream(of: Heard.self)
        let playback = Playback(link, teller)
        state.withLock { $0.playback = playback }
        link.onNews = { [weak self, weak playback] news in
            guard let playback else { return }
            if case .lost = news {
                self?.rest(playback)
            }
            playback.teller.yield(.news(news))
        }
        link.video = VideoCalls(
            frame: { [weak self, weak playback] frame in
                guard let playback else { return true }
                return self?.frame(frame, on: playback) ?? true
            },
            detail: { [weak self, weak playback] update in
                guard let playback else { return }
                playback.samples.withLock { _ in
                    let display = self?.state.withLock { state in
                        state.playback === playback ? state.display : nil
                    }
                    display?.detail(update)
                }
            },
            message: { [weak self, weak playback] json in
                guard let playback, let message = try? JSONDecoder().decode(Message.self, from: json) else { return }
                // Mark the next sample on the receive lane, before it races the main actor.
                if let turn = turn(message) {
                    self?.state.withLock { state in
                        guard state.playback === playback else { return }
                        if state.turn != turn {
                            state.turn = turn
                            state.draw += 1
                            state.shown = false
                        }
                        playback.teller.yield(.message(message))
                    }
                    return
                }
                playback.teller.yield(.message(message))
            },
            stale: { [weak self, weak playback] stale in
                guard let playback else { return }
                if stale {
                    self?.rest(playback)
                }
                playback.teller.yield(.stale(stale))
            },
        )
        return heard
    }

    @MainActor
    func stop() {
        let (playback, display) = state.withLock { state in
            defer {
                state.playback = nil
                state.shown = false
                state.turn = nil
            }
            return (state.playback, state.display)
        }
        guard let playback else { return }
        playback.teller.finish()
        playback.link.close()
        guard let display else {
            stopped()
            return
        }
        // Wait for the last in-flight sample off the main thread. Only hand
        // the surface to a replacement after the previous decoder is gone.
        stopping = true
        Task.detached(priority: .userInitiated) { [self] in
            playback.samples.withLock { _ in display.stop() }
            await stopped()
        }
    }

    @MainActor
    private func stopped() {
        stopping = false
        for release in waiting.values {
            release.finish()
        }
    }

    func show(on surface: Int, _ display: any VideoDisplay) {
        state.withLock { state in
            state.display = display
            if state.surface != surface {
                state.surface = surface
                state.shown = false
            }
        }
    }

    func hide() {
        state.withLock { state in
            state.display = nil
            state.shown = false
            state.draw += 1
        }
    }

    func restart() {
        state.withLock { $0.playback }?.link.restartVideo()
    }

    func rest() {
        state.withLock { state in
            state.shown = false
            state.draw += 1
        }
    }

    private func rest(_ playback: Playback) {
        state.withLock { state in
            if state.playback === playback {
                state.shown = false
                state.draw += 1
            }
        }
    }

    @MainActor
    func listen(_ listener: BrowserSound?) {
        guard let link = state.withLock({ $0.playback?.link }) else { return }
        if let listener {
            link.video.sound = { [weak listener] stream, samples in
                listener?.receive(stream, samples)
            }
        } else {
            link.video.sound = nil
        }
    }

    func post(_ message: some Encodable, motion: Bool = false) {
        guard let body = try? JSONEncoder().encode(message) else { return }
        state.withLock { $0.playback }?.link.send(Data([0]) + body, motion: motion)
    }

    private func frame(_ frame: VideoFrame, on playback: Playback) -> Bool {
        playback.samples.withLock { samples in
            let (display, surface, draw, needsDraw) = state.withLock { state in
                (state.playback === playback ? state.display : nil, state.surface, state.draw, !state.shown && (state.turn ?? 0) > 0)
            }
            guard let display else { return true }
            let region = frame.region
            let drawn: (@Sendable () -> Void)? = if needsDraw {
                { [weak self, weak playback] in
                    guard let playback else { return }
                    self?.showed(playback, surface: surface, draw: draw, region: region)
                }
            } else {
                nil
            }
            guard let sample = samples.sample(of: frame.bytes, codec: frame.codec),
                  display.enqueue(VideoSample(buffer: sample, region: region, drawn: drawn))
            else { return false }
            if !needsDraw { showed(playback, surface: surface, draw: draw, region: region) }
            return true
        }
    }

    private func showed(_ playback: Playback, surface: Int, draw: Int, region: CGRect?) {
        state.withLock { state in
            guard state.playback === playback, state.display != nil, state.surface == surface, state.draw == draw,
                  !state.shown || region != state.region else { return }
            state.shown = true
            state.region = region
            playback.teller.yield(.shown(surface, region))
        }
    }
}

struct DeviceDecoder: Encodable {
    static let here = [
        DeviceDecoder(codec: "h264", hardware: VTIsHardwareDecodeSupported(kCMVideoCodecType_H264)),
        DeviceDecoder(codec: "hevc", hardware: VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)),
    ]

    let codec: String
    let hardware: Bool
    let detail = true
}

struct VideoSize: Encodable, Equatable {
    let width: Int
    let height: Int
    let scale: Double

    init(_ size: CGSize, scale: CGFloat, hot: Bool) {
        width = Int(size.width)
        height = Int(size.height)
        self.scale = Double(hot ? max(1, scale / 2) : scale)
    }
}
