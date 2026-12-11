import AVFoundation
import KodosiBridge
import KodosiDesign
import os

final nonisolated class DosiTalkSound: TalkSpeaker, @unchecked Sendable {
    enum Failure: Error {
        case noFormat
    }

    private enum State {
        case idle, active, stopped
    }

    private struct Sentence {
        let id: UInt64
        var unplayed: [AVAudioPCMBuffer] = []
        var started = false
        var ended = false
    }

    // The serial queue owns the audio engine, player and pending sentences.
    let engine = AVAudioEngine()
    private let player = AVAudioPlayerNode()
    private let queue = DispatchQueue(label: "com.kodosi.talk.sound", qos: .userInitiated)
    private let audio: TalkAudio
    private let runtime: RuntimeHandle
    private let voice: AVAudioFormat
    private let ears: AVAudioFormat
    private let words: AVAudioFormat
    private let hearWords: @Sendable (AVAudioPCMBuffer) -> Void
    private let loudness: @Sendable (Double) -> Void
    private var wave: UInt64 = 0
    private var run: UInt64 = 0
    private var sentences: [Sentence] = []
    private var state = State.idle
    private var tapped = false

    init(
        audio: TalkAudio, runtime: RuntimeHandle, words: AVAudioFormat,
        hearWords: @escaping @Sendable (AVAudioPCMBuffer) -> Void, loudness: @escaping @Sendable (Double) -> Void,
    ) throws {
        guard let voice = AVAudioFormat(standardFormatWithSampleRate: RuntimeHandle.talkVoiceRate, channels: 1),
              let ears = AVAudioFormat(standardFormatWithSampleRate: RuntimeHandle.talkMicrophoneRate, channels: 1)
        else { throw Failure.noFormat }
        self.audio = audio
        self.runtime = runtime
        self.voice = voice
        self.ears = ears
        self.words = words
        self.hearWords = hearWords
        self.loudness = loudness
    }

    func start() async throws {
        try await configure {
            self.state = .active
            self.engine.attach(self.player)
            try self.audio.take(answering: true)
            try self.engine.inputNode.setVoiceProcessingEnabled(true)
            self.engine.connect(self.player, to: self.engine.mainMixerNode, format: self.voice)
            try self.listenOnQueue()
        }
    }

    func restart() async throws {
        try await configure {
            guard self.tapped, !self.engine.isRunning else { return }
            self.stopOnQueue()
            try self.listenOnQueue()
            for sentence in self.sentences {
                for sound in sentence.unplayed {
                    self.schedule(sound, of: sentence.id)
                }
            }
            self.resume()
        }
    }

    private func configure(_ work: @escaping @Sendable () throws -> Void) async throws {
        try Task.checkCancellation()
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
            queue.async {
                continuation.resume(with: Result {
                    guard self.state != .stopped else { throw CancellationError() }
                    try work()
                })
            }
        }
    }

    func stop() async {
        await withCheckedContinuation { continuation in
            queue.async {
                if self.state == .active {
                    self.sentences = []
                    self.stopOnQueue()
                    try? self.engine.inputNode.setVoiceProcessingEnabled(false)
                    self.audio.restore()
                }
                self.state = .stopped
                continuation.resume()
            }
        }
    }

    private func stopOnQueue() {
        run += 1
        player.stop()
        engine.stop()
        if tapped {
            engine.inputNode.removeTap(onBus: 0)
            tapped = false
        }
    }

    func lower(_ low: Bool) {
        queue.async { self.player.volume = low ? 0.25 : 1 }
    }

    func sound(_ samples: UnsafeBufferPointer<Float>, of sentence: UInt64, wave: UInt64) {
        guard let base = samples.baseAddress, !samples.isEmpty,
              let buffer = AVAudioPCMBuffer(pcmFormat: voice, frameCapacity: AVAudioFrameCount(samples.count)),
              let channel = buffer.floatChannelData?[0]
        else { return }
        channel.update(from: base, count: samples.count)
        buffer.frameLength = AVAudioFrameCount(samples.count)
        nonisolated(unsafe) let sound = buffer
        queue.async { self.play(sound, of: sentence, wave: wave) }
    }

    func ended(_ sentence: UInt64, wave: UInt64) {
        queue.async {
            guard wave == self.wave, self.state == .active else { return }
            guard let index = self.sentences.lastIndex(where: { $0.id == sentence && !$0.ended }) else {
                self.runtime.talkSounded(sentence, ended: true)
                return
            }
            self.sentences[index].ended = true
            self.finish(index)
        }
    }

    func hush(wave: UInt64) {
        queue.async {
            guard self.state == .active, wave > self.wave else { return }
            self.wave = wave
            self.sentences = []
            self.player.stop()
        }
    }

    private func play(_ sound: AVAudioPCMBuffer, of sentence: UInt64, wave: UInt64) {
        guard wave == self.wave, state == .active else { return }
        if sentences.last?.id != sentence || sentences.last?.ended == true {
            sentences.append(Sentence(id: sentence))
        }
        sentences[sentences.count - 1].unplayed.append(sound)
        schedule(sound, of: sentence)
        resume()
        startFront()
    }

    private func schedule(_ sound: AVAudioPCMBuffer, of sentence: UInt64) {
        let (wave, run) = (wave, run)
        player.scheduleBuffer(sound, completionCallbackType: .dataPlayedBack) { [weak self] _ in
            self?.queue.async { self?.played(sentence, wave: wave, run: run) }
        }
    }

    private func resume() {
        guard engine.isRunning, !player.isPlaying else { return }
        // The engine can stop between that check and the start of the player, as the audio device changes.
        if #available(iOS 27.0, *) {
            try? player.playAudio()
        } else {
            player.play()
        }
    }

    private func played(_ sentence: UInt64, wave: UInt64, run: UInt64) {
        guard wave == self.wave, run == self.run,
              let index = sentences.firstIndex(where: { $0.id == sentence }), !sentences[index].unplayed.isEmpty
        else { return }
        sentences[index].unplayed.removeFirst()
        finish(index)
    }

    private func finish(_ index: Int) {
        let sentence = sentences[index]
        guard sentence.ended, sentence.unplayed.isEmpty else { return }
        sentences.remove(at: index)
        runtime.talkSounded(sentence.id, ended: true)
        startFront()
    }

    private func startFront() {
        guard let front = sentences.first, !front.started, !front.unplayed.isEmpty else { return }
        sentences[0].started = true
        runtime.talkSounded(front.id, ended: false)
    }

    private func listenOnQueue() throws {
        try engine.inputNode.installTalkTap(words: words, feed: hearWords, loudness: loudness, detector: ears) { [runtime] heard in
            if let samples = heard.floatChannelData?[0] {
                runtime.talkHear(UnsafeBufferPointer(start: samples, count: Int(heard.frameLength)))
            }
        }
        tapped = true
        engine.prepare()
        try engine.start()
    }
}
