import Accelerate
import AVFoundation
import KodosiAudio

/// Each tap owns its converter. Stop waits for any final callback and closes
/// the stream only after sending the last, possibly short batch.
final class SoundBatcher: @unchecked Sendable {
    private static let batch = 1600
    private static let gap = 3200
    static let buffered = 6000
    private static let silence = [Float](repeating: 0, count: batch)
    private static let piece: AVAudioFrameCount = 2048

    let sound: AsyncStream<[Float]>
    private let feed: AsyncStream<[Float]>.Continuation
    private let interrupted: @Sendable () -> Void
    private let target: AVAudioFormat
    private let origin: UInt64
    private let lock = NSLock()
    private enum State { case open, finished, failed }
    private var state = State.open
    private var converter: AVAudioConverter?
    private var part: AVAudioPCMBuffer?
    private var output: AVAudioPCMBuffer?
    private var pending: [Float] = []
    private var given = 0

    init(origin: UInt64, interrupted: @escaping @Sendable () -> Void) {
        self.origin = origin
        self.interrupted = interrupted
        (sound, feed) = AsyncStream.makeStream(bufferingPolicy: .bufferingOldest(Self.buffered))
        target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: sampleRate, channels: 1, interleaved: false)!
    }

    func take(_ buffer: AVAudioPCMBuffer, at hostTime: UInt64) {
        guard buffer.frameLength > 0 else { return }
        withOpenFeed {
            record(buffer, at: hostTime)
        }
    }

    private func withOpenFeed(_ action: () -> Void) {
        let failed = lock.withLock {
            guard state == .open else { return false }
            action()
            return state == .failed
        }
        if failed {
            interrupted()
        }
    }

    /// A silent call tap can go minutes without a callback. Leave room for late hardware buffers.
    func advanceSilence(at hostTime: UInt64) {
        withOpenFeed { fillGap(at: hostTime, reserve: Int(sampleRate / 2)) }
    }

    private func fillGap(at hostTime: UInt64, reserve: Int) {
        let due = hostTime > origin ? Int(AVAudioTime.seconds(forHostTime: hostTime - origin) * sampleRate) : 0
        let missing = due - given - pending.count - reserve
        if missing >= Self.gap {
            guard missing < Self.batch * Self.buffered else {
                flush()
                if state == .open {
                    interrupt()
                }
                return
            }
            let first = Self.batch - pending.count
            pending.append(contentsOf: Self.silence.prefix(first))
            flush()
            var remaining = missing - first
            while remaining >= Self.batch, state == .open {
                send(Self.silence)
                remaining -= Self.batch
            }
            guard state == .open else { return }
            pending.append(contentsOf: Self.silence.prefix(remaining))
        }
    }

    private func record(_ buffer: AVAudioPCMBuffer, at hostTime: UInt64) {
        fillGap(at: hostTime, reserve: 0)
        guard state == .open else { return }
        if buffer.format == target, let channel = buffer.floatChannelData?[0] {
            append(channel, count: Int(buffer.frameLength))
            return
        }
        if converter?.inputFormat != buffer.format {
            converter = AVAudioConverter(from: buffer.format, to: target)
            converter?.primeMethod = .none
            converter?.downmix = true
            part = nil
        }
        guard let converter else { return interrupt() }
        if buffer.frameLength <= Self.piece {
            convert(buffer, with: converter)
            return
        }
        if part == nil {
            part = AVAudioPCMBuffer(pcmFormat: buffer.format, frameCapacity: Self.piece)
        }
        guard let part else { return interrupt() }
        let bytes = Int(buffer.format.streamDescription.pointee.mBytesPerFrame)
        let from = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
        let to = UnsafeMutableAudioBufferListPointer(part.mutableAudioBufferList)
        for start in stride(from: 0, to: buffer.frameLength, by: Int(Self.piece)) {
            let count = min(Self.piece, buffer.frameLength - start)
            part.frameLength = count
            for (source, destination) in zip(from, to) {
                guard let source = source.mData, let destination = destination.mData else { return interrupt() }
                destination.copyMemory(from: source.advanced(by: Int(start) * bytes), byteCount: Int(count) * bytes)
            }
            convert(part, with: converter)
            if state != .open {
                return
            }
        }
    }

    private func convert(_ buffer: AVAudioPCMBuffer, with converter: AVAudioConverter) {
        guard let out = converter.convertOnce(buffer, reusing: output), let channel = out.floatChannelData?[0] else { return }
        output = out
        append(channel, count: Int(out.frameLength))
    }

    private func append(_ samples: UnsafePointer<Float>, count: Int) {
        var start = 0
        while start < count, state == .open {
            let size = min(count - start, Self.batch - pending.count)
            pending.append(contentsOf: UnsafeBufferPointer(start: samples.advanced(by: start), count: size))
            start += size
            if pending.count == Self.batch {
                flush()
            }
        }
    }

    private func flush() {
        guard !pending.isEmpty else { return }
        send(pending)
        pending = []
    }

    private func send(_ samples: [Float]) {
        switch feed.yield(samples) {
        case .enqueued: given += samples.count
        case .terminated: state = .finished
        case .dropped: interrupt()
        @unknown default: interrupt()
        }
    }

    private func interrupt() {
        state = .failed
        feed.finish()
    }

    func finish() {
        withOpenFeed {
            flush()
            guard state == .open else { return }
            state = .finished
            feed.finish()
        }
    }
}

func level(of samples: [Float]) -> Double {
    var mean: Float = 0
    vDSP_rmsqv(samples, 1, &mean, vDSP_Length(samples.count))
    let decibels = 20 * log10(Double(max(mean, 1e-6)))
    return min(max((decibels + 50) / 45, 0), 1)
}
