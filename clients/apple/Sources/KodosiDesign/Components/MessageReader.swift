import AVFoundation
import KodosiBridge
import NaturalLanguage
import Observation

@MainActor @Observable
public final class MessageReader: NSObject {
    public static let shared = MessageReader()

    private(set) var reading: String?
    @ObservationIgnored private let voice = AVSpeechSynthesizer()
    @ObservationIgnored private var current: AVSpeechUtterance?
    @ObservationIgnored private var soniox: SpokenAudio?
    @ObservationIgnored private var request = 0
    #if os(iOS)
        @ObservationIgnored private var audioBefore: (AVAudioSession.Category, AVAudioSession.Mode, AVAudioSession.CategoryOptions)?
    #endif

    override private init() {
        super.init()
        voice.delegate = self
    }

    func read(_ text: String) {
        let words = ProseBlock.blocks(of: text).spoken.replacingOccurrences(of: "\0", with: "")
        guard !words.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        request &+= 1
        let mine = request
        if TalkMicrophone.busy {
            reading = text
            Task {
                guard self.request == mine else { return }
                await TalkMicrophone.releaseCurrent()
                guard self.request == mine else { return }
                self.startSpeaking(words, text: text)
            }
        } else {
            startSpeaking(words, text: text)
        }
    }

    private func report(_ problem: any Error) {
        if !(problem is CancellationError), (problem as? RuntimeError) != .accountChanged {
            SpeechAccount.shared.report(problem.localizedDescription)
        }
    }

    private func startSpeaking(_ words: String, text: String) {
        soniox?.stop()
        soniox = nil
        #if os(iOS)
            let session = AVAudioSession.sharedInstance()
            if audioBefore == nil {
                audioBefore = (session.category, session.mode, session.categoryOptions)
            }
            try? session.setCategory(.playback, mode: .spokenAudio, options: .duckOthers)
            try? session.setActive(true)
        #endif
        let language = NLLanguageRecognizer.dominantLanguage(for: words)
        if let speech = SpeechAccount.shared.active {
            current = nil
            voice.stopSpeaking(at: .immediate)
            reading = text
            do {
                let sound = try SpokenAudio()
                soniox = sound
                let code = language?.rawValue ?? Locale.current.language.languageCode?.identifier ?? "en"
                let mine = request
                try sound.start(ProductInput.clip(words, bytes: 256 * 1024), language: code, revision: speech) { [weak self] problem in
                    guard let self, request == mine else { return }
                    if let problem { report(problem) }
                    stop()
                }
            } catch {
                stop()
                report(error)
            }
            return
        }
        let utterance = AVSpeechUtterance(string: words)
        if let language {
            utterance.voice = AVSpeechSynthesisVoice(language: language.rawValue)
        }
        current = utterance
        reading = text
        voice.stopSpeaking(at: .immediate)
        voice.speak(utterance)
    }

    public func stop() {
        request &+= 1
        current = nil
        soniox?.stop()
        soniox = nil
        voice.stopSpeaking(at: .immediate)
        ended()
    }

    @MainActor
    private final class SpokenAudio {
        private let engine = AVAudioEngine()
        private let player = AVAudioPlayerNode()
        private let format: AVAudioFormat
        private var stream: SpeechStream?
        private var opening: Task<Void, Never>?
        private var observers: [any NSObjectProtocol] = []
        private var waiting = 0
        private var received = false
        private var completion: ((any Error?) -> Void)?

        init() throws {
            guard let format = AVAudioFormat(standardFormatWithSampleRate: 24000, channels: 1) else { throw RuntimeError.unavailable }
            self.format = format
            let output = engine.outputNode.outputFormat(forBus: 0)
            guard output.channelCount > 0, output.sampleRate > 0 else { throw RuntimeError.unavailable }
            engine.attach(player)
            engine.connect(player, to: engine.mainMixerNode, format: format)
            try engine.start()
        }

        func start(_ words: String, language: String, revision: UInt64, completion: @escaping (any Error?) -> Void) throws {
            let stream = try SpeechStream(revision: revision, source: [
                "kind": .string("read"), "text": .string(words), "language": .string(language),
            ])
            self.stream = stream
            self.completion = completion
            observers = TalkAudio().watch { [weak self] _ in self?.interrupted() }
            let center = NotificationCenter.default
            observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil) { [weak self] _ in
                Task { @MainActor in self?.interrupted() }
            })
            #if os(iOS)
                observers.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: nil) { [weak self] note in
                    guard note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue else { return }
                    Task { @MainActor in self?.interrupted() }
                })
            #endif
            stream.onAudio = { [weak self] data in self?.play(data) }
            stream.onClose = { [weak self] error in
                guard let self else { return }
                received = true
                if error != nil || waiting == 0 { self.completion?(error) }
            }
            opening = Task { [weak self] in
                do { try await stream.open() }
                catch { self?.completion?(error) }
            }
        }

        func stop() {
            completion = nil
            for observer in observers {
                NotificationCenter.default.removeObserver(observer)
            }
            observers.removeAll()
            opening?.cancel()
            stream?.cancel()
            player.stop()
            engine.stop()
        }

        private func play(_ data: Data) {
            guard engine.isRunning else { return interrupted() }
            let frames = data.count / 2
            guard frames > 0, data.count.isMultiple(of: 2), waiting + frames <= 24000 * 5,
                  let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames)),
                  let samples = buffer.floatChannelData?[0]
            else {
                stream?.failed()
                return
            }
            buffer.frameLength = buffer.frameCapacity
            data.withUnsafeBytes { bytes in
                for index in 0 ..< frames {
                    samples[index] = Float(bytes.loadUnaligned(fromByteOffset: index * 2, as: Int16.self)) / 32768
                }
            }
            waiting += frames
            player.scheduleBuffer(buffer, completionCallbackType: .dataPlayedBack) { [weak self] _ in
                Task { @MainActor in
                    guard let self else { return }
                    self.waiting -= frames
                    if self.received, self.waiting == 0 { self.completion?(nil) }
                }
            }
            guard !player.isPlaying else { return }
            guard engine.isRunning else { return interrupted() }
            if #available(macOS 27.0, iOS 27.0, *) {
                do { try player.playAudio() }
                catch { interrupted() }
            } else {
                player.play()
            }
        }

        private func interrupted() {
            completion?(nil)
        }
    }

    fileprivate func finished(_ utterance: ObjectIdentifier) {
        guard let current, ObjectIdentifier(current) == utterance else { return }
        self.current = nil
        ended()
    }

    private func ended() {
        reading = nil
        #if os(iOS)
            guard let (category, mode, options) = audioBefore else { return }
            audioBefore = nil
            let session = AVAudioSession.sharedInstance()
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
            try? session.setCategory(category, mode: mode, options: options)
        #endif
    }
}

extension MessageReader: AVSpeechSynthesizerDelegate {
    public nonisolated func speechSynthesizer(_: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        let finished = ObjectIdentifier(utterance)
        Task { @MainActor in self.finished(finished) }
    }

    public nonisolated func speechSynthesizer(_: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) {
        let finished = ObjectIdentifier(utterance)
        Task { @MainActor in self.finished(finished) }
    }
}
