import Accelerate
import AVFoundation

/// Turns the buffers of a sound device into 16 kHz mono in pieces of a tenth of a second.
final class SoundBatcher: @unchecked Sendable {
    private static let batch = 1600

    private let deliver: @Sendable ([Float]) -> Void
    private let target: AVAudioFormat
    private var converter: AVAudioConverter?
    private var from: AVAudioFormat?
    private var pending: [Float] = []

    init(deliver: @escaping @Sendable ([Float]) -> Void) {
        self.deliver = deliver
        target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: sampleRate, channels: 1, interleaved: false)!
    }

    /// Call from one queue only.
    func take(_ buffer: AVAudioPCMBuffer) {
        if from != buffer.format {
            from = buffer.format
            converter = AVAudioConverter(from: buffer.format, to: target)
            converter?.primeMethod = .none
            if buffer.format.channelCount > 1 {
                converter?.channelMap = [0]
            }
        }
        guard let converter, buffer.frameLength > 0 else { return }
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
        guard failure == nil, out.frameLength > 0, let channel = out.floatChannelData?[0] else { return }
        pending.append(contentsOf: UnsafeBufferPointer(start: channel, count: Int(out.frameLength)))
        while pending.count >= Self.batch {
            deliver(Array(pending.prefix(Self.batch)))
            pending.removeFirst(Self.batch)
        }
    }
}

func level(of samples: [Float]) -> Double {
    var mean: Float = 0
    vDSP_rmsqv(samples, 1, &mean, vDSP_Length(samples.count))
    let decibels = 20 * log10(Double(max(mean, 1e-6)))
    return min(max((decibels + 50) / 45, 0), 1)
}
