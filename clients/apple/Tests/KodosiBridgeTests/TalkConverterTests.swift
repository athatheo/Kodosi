import AVFoundation
import KodosiAudio
import Testing

@Test func `the microphone meter follows channel zero in interleaved stereo`() throws {
    let format = try #require(AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48000, channels: 2, interleaved: true))
    let buffer = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 480))
    let data = try #require(buffer.floatChannelData?[0])
    #expect(buffer.decibelsBelowFullScale == -100)
    buffer.frameLength = 480
    for index in 0 ..< Int(buffer.frameLength) {
        data[2 * index] = 0.5
        data[2 * index + 1] = 0
    }
    #expect(abs(buffer.decibelsBelowFullScale + 6.0206) < 0.001)
    let mono = try #require(AVAudioFormat(standardFormatWithSampleRate: 16000, channels: 1))
    let converter = try #require(AVAudioConverter.microphone(from: format, to: mono))
    for _ in 0 ..< 4 {
        let converted = try #require(converter.convertOnce(buffer))
        #expect((1 ... 161).contains(converted.frameLength))
    }
}
