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

public final class TalkConverter {
    /// The synchronous conversion borrows the microphone buffer. Its sendable
    /// callback may ask for more input, but only one call receives this buffer.
    private final class Input: @unchecked Sendable {
        let buffer: AVAudioPCMBuffer
        let supplied = Atomic(false)

        init(_ buffer: AVAudioPCMBuffer) {
            self.buffer = buffer
        }
    }

    private let converter: AVAudioConverter
    private let format: AVAudioFormat

    public init?(from microphone: AVAudioFormat, to format: AVAudioFormat) {
        guard let converter = AVAudioConverter(from: microphone, to: format) else { return nil }
        converter.primeMethod = .none
        if microphone.channelCount > format.channelCount {
            converter.channelMap = (0 ..< Int(format.channelCount)).map { NSNumber(value: $0) }
        }
        self.converter = converter
        self.format = format
    }

    public func convert(_ buffer: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
        let frames = (Double(buffer.frameLength) * format.sampleRate / buffer.format.sampleRate).rounded(.up)
        guard let output = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames) + 1) else { return nil }
        let input = Input(buffer)
        var error: NSError?
        let status = converter.convert(to: output, error: &error) { _, state in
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
