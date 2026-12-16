import CoreGraphics
import Foundation
import Synchronization

public protocol VideoWatching: AnyObject, Sendable {
    func watch(_ pipe: String)
    func restart(_ pipe: String)
    func unwatch(_ pipe: String)
}

public struct VideoFrame {
    let codec: VideoCodec
    let region: CGRect?
    let bytes: UnsafeRawBufferPointer

    public init?(codec: UInt8, region: CGRect?, bytes: UnsafeRawBufferPointer) {
        guard let codec = VideoCodec(rawValue: codec) else { return nil }
        self.codec = codec
        self.region = region
        self.bytes = bytes
    }
}

public final class VideoPipes: Sendable {
    private struct Watched {
        weak var link: DocumentLink?
    }

    private struct State {
        var watched: [String: Watched] = [:]
        weak var runtime: any VideoWatching?
    }

    private let state = Mutex(State())

    public init() {}

    public func attach(_ runtime: any VideoWatching) {
        state.withLock { $0.runtime = runtime }
    }

    func watch(_ pipe: String, by link: DocumentLink) {
        let runtime = state.withLock { state in
            state.watched[pipe] = Watched(link: link)
            return state.runtime
        }
        runtime?.watch(pipe)
    }

    func restart(_ pipe: String) {
        state.withLock { $0.runtime }?.restart(pipe)
    }

    func unwatch(_ pipe: String) {
        let runtime = state.withLock { state in
            state.watched[pipe] = nil
            return state.runtime
        }
        runtime?.unwatch(pipe)
    }

    public func frame(_ pipe: String, _ frame: VideoFrame) -> Bool {
        link(pipe)?.frame(frame) ?? true
    }

    public func message(_ pipe: String, _ json: Data) {
        link(pipe)?.message(json)
    }

    func sound(_ pipe: String, _ stream: UInt32, _ samples: UnsafeBufferPointer<Int16>) {
        link(pipe)?.video.sound?(stream, samples)
    }

    func detail(_ pipe: String, _ update: Data) {
        link(pipe)?.video.detail(update)
    }

    public func stale(_ pipe: String, _ stale: Bool) {
        link(pipe)?.stale(stale)
    }

    private func link(_ pipe: String) -> DocumentLink? {
        state.withLock { $0.watched[pipe]?.link }
    }
}
