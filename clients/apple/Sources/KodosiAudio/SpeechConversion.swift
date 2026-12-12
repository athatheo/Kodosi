import Accelerate
import AVFoundation
import Synchronization

public extension AVAudioPCMBuffer {
    var decibelsBelowFullScale: Double {
        guard let samples = floatChannelData?[0], frameLength > 0 else { return -100 }
        var rms: Float = 0
        vDSP_rmsqv(samples, vDSP_Stride(stride), &rms, vDSP_Length(frameLength))
        return Double(20 * log10(max(rms, 0.000_01)))
    }
}

public extension AVAudioConverter {
    /// The synchronous conversion borrows the microphone buffer. Its sendable
    /// callback may ask for more input, but only one call receives this buffer.
    private final class Input: @unchecked Sendable {
        let buffer: AVAudioPCMBuffer
        let supplied = Atomic(false)

        init(_ buffer: AVAudioPCMBuffer) {
            self.buffer = buffer
        }
    }

    static func microphone(from microphone: AVAudioFormat, to format: AVAudioFormat) -> AVAudioConverter? {
        guard let converter = AVAudioConverter(from: microphone, to: format) else { return nil }
        converter.primeMethod = .none
        if microphone.channelCount > format.channelCount {
            converter.channelMap = (0 ..< Int(format.channelCount)).map { NSNumber(value: $0) }
        }
        return converter
    }

    /// Only reuse storage when the previous output has already been consumed synchronously.
    func convertOnce(_ buffer: AVAudioPCMBuffer, reusing storage: AVAudioPCMBuffer? = nil) -> AVAudioPCMBuffer? {
        guard buffer.frameLength > 0, buffer.format == inputFormat else { return nil }
        let frames = (Double(buffer.frameLength) * outputFormat.sampleRate / inputFormat.sampleRate).rounded(.up)
        let capacity = AVAudioFrameCount(frames) + 64
        let output: AVAudioPCMBuffer
        if let storage, storage !== buffer, storage.format == outputFormat, storage.frameCapacity >= capacity {
            output = storage
            output.frameLength = 0
        } else {
            guard let fresh = AVAudioPCMBuffer(pcmFormat: outputFormat, frameCapacity: capacity) else { return nil }
            output = fresh
        }
        let input = Input(buffer)
        var error: NSError?
        let status = convert(to: output, error: &error) { _, state in
            if input.supplied.exchange(true, ordering: .relaxed) {
                state.pointee = .noDataNow
                return nil
            }
            state.pointee = .haveData
            return input.buffer
        }
        guard status != .error, output.frameLength > 0 else { return nil }
        return output
    }
}
