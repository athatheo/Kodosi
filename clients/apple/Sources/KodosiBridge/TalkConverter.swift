import AVFoundation

public final class TalkConverter {
    private let converter: AVAudioConverter
    private let format: AVAudioFormat

    public init?(from microphone: AVAudioFormat, to format: AVAudioFormat) {
        guard let converter = AVAudioConverter(from: microphone, to: format) else { return nil }
        // Without priming the audio keeps the microphone's timing, which the recognizer's word times need.
        converter.primeMethod = .none
        // The converter turns the discrete, unmixed channels of an audio interface into silence.
        if microphone.channelCount > format.channelCount {
            converter.channelMap = (0 ..< Int(format.channelCount)).map { NSNumber(value: $0) }
        }
        self.converter = converter
        self.format = format
    }

    public func convert(_ buffer: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
        let frames = (Double(buffer.frameLength) * format.sampleRate / buffer.format.sampleRate).rounded(.up)
        guard let output = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames) + 1) else { return nil }
        var supplied = false
        var error: NSError?
        let status = converter.convert(to: output, error: &error) { _, state in
            if supplied {
                state.pointee = .noDataNow
                return nil
            }
            supplied = true
            state.pointee = .haveData
            return buffer
        }
        guard status != .error, output.frameLength > 0 else { return nil }
        return output
    }
}
