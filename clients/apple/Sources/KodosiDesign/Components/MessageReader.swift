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
    @ObservationIgnored private var request = 0
    #if os(iOS)
        @ObservationIgnored private var audioBefore: (AVAudioSession.Category, AVAudioSession.Mode, AVAudioSession.CategoryOptions)?
    #endif

    override private init() {
        super.init()
        voice.delegate = self
    }

    func read(_ text: String) {
        let words = ProseBlock.blocks(of: text).spoken
        guard !words.isEmpty else { return }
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

    private func startSpeaking(_ words: String, text: String) {
        #if os(iOS)
            let session = AVAudioSession.sharedInstance()
            if audioBefore == nil {
                audioBefore = (session.category, session.mode, session.categoryOptions)
            }
            try? session.setCategory(.playback, mode: .spokenAudio, options: .duckOthers)
            try? session.setActive(true)
        #endif
        let utterance = AVSpeechUtterance(string: words)
        if let language = NLLanguageRecognizer.dominantLanguage(for: words) {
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
        voice.stopSpeaking(at: .immediate)
        ended()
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
