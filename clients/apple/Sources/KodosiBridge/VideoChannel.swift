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

public struct VideoStill {
    public let picture: CVPixelBuffer
    public let region: CGRect?

    public init(picture: CVPixelBuffer, region: CGRect?) {
        self.picture = picture
        self.region = region
    }
}

public struct VideoSample {
    public let buffer: CMSampleBuffer
    public let region: CGRect?
}

public protocol VideoDisplay: Sendable {
    func enqueue(_ sample: VideoSample) -> Bool
    func stop()
}

final class VideoChannel<Message: Decodable & Sendable>: Sendable {
    enum Heard: Sendable {
        case news(DocumentLink.News)
        case message(Message)
        case shown(Int)
        case region(CGRect?)
        case stale(Bool)
    }

    private struct State {
        var link: DocumentLink?
        var teller: AsyncStream<Heard>.Continuation?
        var display: any VideoDisplay?
        var surface = 0
        var shown = false
        var region: CGRect?
    }

    private let state = Mutex(State())
    private let samples = Mutex(VideoSamples())

    func start(_ link: DocumentLink) -> AsyncStream<Heard>? {
        let (heard, teller) = AsyncStream.makeStream(of: Heard.self)
        let starts = state.withLock { state in
            guard state.link == nil else { return false }
            state.link = link
            state.teller = teller
            return true
        }
        guard starts else { return nil }
        link.onNews = { [weak self] in self?.hear($0) }
        link.video = VideoCalls(
            frame: { [weak self] in self?.frame($0) ?? true },
            message: { [weak self] in self?.receive($0) },
            stale: { [weak self] in self?.stale($0) },
        )
        return heard
    }

    func stop() {
        let (link, teller) = state.withLock { state in
            defer {
                state.link = nil
                state.teller = nil
                state.shown = false
            }
            return (state.link, state.teller)
        }
        link?.close()
        state.withLock { $0.display }?.stop()
        teller?.finish()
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
        state.withLock { $0.display = nil }
    }

    func restart() {
        state.withLock { $0.link }?.restartVideo()
    }

    func rest() {
        state.withLock { $0.shown = false }
    }

    func post(_ message: some Encodable) {
        guard let body = try? JSONEncoder().encode(message) else { return }
        state.withLock { $0.link }?.send(Data([0]) + body)
    }

    private func receive(_ json: Data) {
        if let decoded = try? JSONDecoder().decode(Message.self, from: json) {
            tell(.message(decoded))
        }
    }

    private func hear(_ news: DocumentLink.News) {
        if case .lost = news {
            state.withLock { $0.shown = false }
        }
        tell(.news(news))
    }

    private func stale(_ stale: Bool) {
        if stale {
            state.withLock { $0.shown = false }
        }
        tell(.stale(stale))
    }

    private func tell(_ heard: Heard) {
        state.withLock { $0.teller }?.yield(heard)
    }

    private func frame(_ frame: VideoFrame) -> Bool {
        let (display, surface) = state.withLock { ($0.display, $0.surface) }
        let decoded = samples.withLock { samples -> Bool? in
            guard let sample = samples.sample(of: frame.bytes, codec: frame.codec) else { return nil }
            return display?.enqueue(VideoSample(buffer: sample, region: frame.region)) ?? true
        }
        guard let going = decoded else { return false }
        let told = state.withLock { state -> [Heard] in
            guard state.link != nil else { return [] }
            var told: [Heard] = []
            if frame.region != state.region {
                state.region = frame.region
                told.append(.region(frame.region))
            }
            if going, !state.shown, state.surface == surface {
                state.shown = true
                told.append(.shown(surface))
            }
            return told
        }
        for heard in told {
            tell(heard)
        }
        return going
    }
}

struct DeviceDecoder: Encodable {
    static let here = [
        DeviceDecoder(codec: "h264", hardware: VTIsHardwareDecodeSupported(kCMVideoCodecType_H264)),
        DeviceDecoder(codec: "hevc", hardware: VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)),
    ]

    let codec: String
    let hardware: Bool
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
