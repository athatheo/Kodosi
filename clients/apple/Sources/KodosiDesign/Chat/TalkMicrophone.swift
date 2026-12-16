import AVFoundation
import KodosiAudio

@MainActor
public final class TalkMicrophone {
    private weak static var current: TalkMicrophone?
    private static var closing: Task<Void, Never>?
    private var end: (() -> Void)?

    public init() {}

    static var busy: Bool {
        current != nil || closing != nil
    }

    static var claimed: Bool { current != nil }

    public static func releaseCurrent() async {
        current?.end?()
        await closing?.value
    }

    public func claim(end: @escaping () -> Void) -> Task<Void, Never>? {
        MessageReader.shared.stop()
        Self.current?.end?()
        Self.current = self
        self.end = end
        return Self.closing
    }

    @discardableResult
    public func release(_ stop: @escaping @MainActor () async -> Void) -> Task<Void, Never> {
        if Self.current === self {
            Self.current = nil
        }
        end = nil
        let previous = Self.closing
        let task = Task {
            await previous?.value
            await stop()
        }
        Self.closing = task
        Task {
            await task.value
            if Self.closing == task {
                Self.closing = nil
            }
        }
        return task
    }
}

/// Only the microphone callback uses the converters. Each new tap starts with its own format and meter.
private final class TalkTap: @unchecked Sendable {
    let words: AVAudioFormat
    let detector: AVAudioFormat?
    private var microphone: AVAudioFormat?
    private var forWords: AVAudioConverter?
    private var forDetector: AVAudioConverter?
    private var duration: TimeInterval = 0
    private var peak = -Double.infinity
    private var nextLevel = ContinuousClock.now

    init(words: AVAudioFormat, detector: AVAudioFormat?) {
        self.words = words
        self.detector = detector
    }

    func take(
        _ buffer: AVAudioPCMBuffer, feed: (AVAudioPCMBuffer) -> Void,
        detect: (AVAudioPCMBuffer) -> Void, loudness: (Double) -> Void, meter: (@Sendable (Double, TimeInterval) -> Void)?,
    ) {
        let now = ContinuousClock.now
        let volume = buffer.decibelsBelowFullScale
        meter?(volume, duration)
        peak = max(peak, volume)
        if now >= nextLevel {
            loudness(peak)
            peak = -Double.infinity
            nextLevel = now + .milliseconds(67)
        }
        if buffer.format != microphone {
            microphone = buffer.format
            forWords = AVAudioConverter.microphone(from: buffer.format, to: words)
            if let detector, detector != words {
                forDetector = AVAudioConverter.microphone(from: buffer.format, to: detector)
            }
        }
        if let heard = forDetector?.convertOnce(buffer) {
            detect(heard)
        }
        if let heard = forWords?.convertOnce(buffer) {
            if meter != nil { duration += Double(heard.frameLength) / words.sampleRate }
            if detector == words {
                detect(heard)
            }
            feed(heard)
        }
    }
}

public extension AVAudioInputNode {
    func installTalkTap(
        words: AVAudioFormat, feed: @escaping @Sendable (AVAudioPCMBuffer) -> Void,
        loudness: @escaping @Sendable (Double) -> Void, meter: (@Sendable (Double, TimeInterval) -> Void)? = nil,
        detector: AVAudioFormat? = nil,
        detect: @escaping @Sendable (AVAudioPCMBuffer) -> Void = { _ in },
    ) throws {
        let hardware = outputFormat(forBus: 0)
        guard hardware.sampleRate > 0, hardware.channelCount > 0 else { throw TalkInputFailure.noMicrophone }
        let size = AVAudioFrameCount(max(hardware.sampleRate / 50, 256))
        let tap = TalkTap(words: words, detector: detector)
        // During a route change the hardware format can already be stale. Passing it to installTap can crash.
        installTap(onBus: 0, bufferSize: size, format: nil) { @Sendable buffer, _ in
            tap.take(buffer, feed: feed, detect: detect, loudness: loudness, meter: meter)
        }
    }
}
