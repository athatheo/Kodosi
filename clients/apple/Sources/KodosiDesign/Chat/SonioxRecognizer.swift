import AVFoundation
import KodosiBridge

@MainActor
protocol ChatRecognizer: AnyObject, Sendable {
    var format: AVAudioFormat { get }
    func start(heard: @escaping @MainActor (TalkResult) -> Void, ended: @escaping @MainActor (any Error?) -> Void) async throws
    nonisolated func hear(_ buffer: AVAudioPCMBuffer)
    func settle() async
    func stop() async
}

@MainActor
final class SonioxRecognizer: ChatRecognizer {
    let format: AVAudioFormat
    private let stream: SpeechStream

    init(revision: UInt64) throws {
        guard let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16000, channels: 1, interleaved: false)
        else { throw TalkInputFailure.noMicrophone }
        self.format = format
        stream = try SpeechStream(revision: revision, source: ["kind": .string("dictation"), "languages": SpeechStream.languages])
    }

    func start(heard: @escaping @MainActor (TalkResult) -> Void, ended: @escaping @MainActor (any Error?) -> Void) async throws {
        stream.onWords = heard
        stream.onClose = ended
        try await stream.open()
    }

    nonisolated func hear(_ buffer: AVAudioPCMBuffer) {
        guard let samples = buffer.int16ChannelData?[0] else { return }
        do { try stream.audio(Data(bytes: samples, count: Int(buffer.frameLength) * 2)) }
        catch { Task { @MainActor in stream.failed() } }
    }

    func settle() async { stream.flush() }
    func stop() async { stream.cancel() }
}
