import Accelerate
import AVFoundation

/// Turns the buffers of a sound device into 16 kHz mono in pieces of a tenth of a second. Each
/// side of a call counts its time from the same moment, and silence fills a time in which its
/// device gave no sound, as while the device changes: so the times of both sides agree.
final class SoundBatcher: @unchecked Sendable {
    private static let batch = 1600
    /// A shorter lack of sound is the uneven timing of a device's buffers.
    private static let gap = 3200
    /// The converter takes at most 4096 frames at a time and keeps the rest of a longer buffer
    /// for later, which delays the times and can read a device's buffer after it changed.
    private static let piece: AVAudioFrameCount = 2048

    private let deliver: @Sendable ([Float]) -> Void
    private let target: AVAudioFormat
    private let origin: UInt64
    private var converter: AVAudioConverter?
    private var from: AVAudioFormat?
    private var pending: [Float] = []
    private var given = 0

    /// `origin` is the host time at which the call's time starts.
    init(origin: UInt64, deliver: @escaping @Sendable ([Float]) -> Void) {
        self.origin = origin
        self.deliver = deliver
        target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: sampleRate, channels: 1, interleaved: false)!
    }

    /// Call from one queue only. `hostTime` is the time of the buffer's first sample.
    func take(_ buffer: AVAudioPCMBuffer, at hostTime: UInt64) {
        guard buffer.frameLength > 0 else { return }
        if from != buffer.format {
            from = buffer.format
            converter = AVAudioConverter(from: buffer.format, to: target)
            converter?.primeMethod = .none
            converter?.downmix = true
        }
        guard let converter else { return }
        let due = hostTime > origin ? Int(AVAudioTime.seconds(forHostTime: hostTime - origin) * sampleRate) : 0
        let missing = due - given - pending.count
        if missing >= Self.gap {
            pending.append(contentsOf: repeatElement(0, count: missing))
        }
        for piece in Self.pieces(of: buffer) {
            convert(piece, with: converter)
        }
        var delivered = 0
        while pending.count - delivered >= Self.batch {
            deliver(Array(pending[delivered ..< delivered + Self.batch]))
            delivered += Self.batch
        }
        pending.removeFirst(delivered)
        given += delivered
    }

    private func convert(_ buffer: AVAudioPCMBuffer, with converter: AVAudioConverter) {
        let capacity = AVAudioFrameCount(Double(buffer.frameLength) * sampleRate / buffer.format.sampleRate) + 64
        guard let out = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else { return }
        var taken = false
        var failure: NSError?
        converter.convert(to: out, error: &failure) { _, status in
            if taken {
                status.pointee = .noDataNow
                return nil
            }
            taken = true
            status.pointee = .haveData
            return buffer
        }
        guard failure == nil, let channel = out.floatChannelData?[0] else { return }
        pending.append(contentsOf: UnsafeBufferPointer(start: channel, count: Int(out.frameLength)))
    }

    private static func pieces(of buffer: AVAudioPCMBuffer) -> [AVAudioPCMBuffer] {
        guard buffer.frameLength > piece else { return [buffer] }
        let bytes = Int(buffer.format.streamDescription.pointee.mBytesPerFrame)
        let from = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
        return stride(from: 0, to: buffer.frameLength, by: Int(piece)).compactMap { start in
            let count = min(piece, buffer.frameLength - start)
            guard let part = AVAudioPCMBuffer(pcmFormat: buffer.format, frameCapacity: count) else { return nil }
            part.frameLength = count
            for (source, target) in zip(from, UnsafeMutableAudioBufferListPointer(part.mutableAudioBufferList)) {
                guard let source = source.mData, let target = target.mData else { continue }
                target.copyMemory(from: source.advanced(by: Int(start) * bytes), byteCount: Int(count) * bytes)
            }
            return part
        }
    }
}

func level(of samples: [Float]) -> Double {
    var mean: Float = 0
    vDSP_rmsqv(samples, 1, &mean, vDSP_Length(samples.count))
    let decibels = 20 * log10(Double(max(mean, 1e-6)))
    return min(max((decibels + 50) / 45, 0), 1)
}
