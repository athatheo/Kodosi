import AVFoundation
import KodosiBridge
import KodosiDesign
import os

final nonisolated class DosiTalkSound: TalkSpeaker, @unchecked Sendable {
    enum Failure: Error {
        case noMicrophone, noFormat
    }

    private struct Sentence {
        let id: UInt64
        var unplayed: [AVAudioPCMBuffer] = []
        var started = false
        var ended = false
    }

    // Safe because only `queue` starts, restarts, stops the engine, touches the player and the sentences,
    // and only the tap of the microphone uses the converters.
    let engine = AVAudioEngine()
    private let player = AVAudioPlayerNode()
    private let queue = DispatchQueue(label: "com.kodosi.talk.sound", qos: .userInitiated)
    private let runtime: RuntimeHandle
    private let voice: AVAudioFormat
    private let ears: AVAudioFormat
    private let words: AVAudioFormat
    private let hearWords: @Sendable (AVAudioPCMBuffer) -> Void
    private let loudness: @Sendable (Double) -> Void
    private var microphone: AVAudioFormat?
    private var forEars: TalkConverter?
    private var forWords: TalkConverter?
    private var wave: UInt64 = 0
    private var run: UInt64 = 0
    private var sentences: [Sentence] = []
    private var stopped = false
    private var tapped = false

    init(
        runtime: RuntimeHandle, words: AVAudioFormat,
        hearWords: @escaping @Sendable (AVAudioPCMBuffer) -> Void, loudness: @escaping @Sendable (Double) -> Void,
    ) throws {
        guard let voice = AVAudioFormat(standardFormatWithSampleRate: RuntimeHandle.talkVoiceRate, channels: 1),
              let ears = AVAudioFormat(standardFormatWithSampleRate: RuntimeHandle.talkMicrophoneRate, channels: 1)
        else { throw Failure.noFormat }
        self.runtime = runtime
        self.voice = voice
        self.ears = ears
        self.words = words
        self.hearWords = hearWords
        self.loudness = loudness
        engine.attach(player)
    }

    func start(audio: TalkAudio) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
            queue.async {
                guard !self.stopped else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                do {
                    try audio.take(answering: true)
                    try self.engine.inputNode.setVoiceProcessingEnabled(true)
                    self.engine.connect(self.player, to: self.engine.mainMixerNode, format: self.voice)
                    try self.listenOnQueue()
                    continuation.resume()
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func restart() async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
            queue.async {
                guard !self.stopped else {
                    continuation.resume()
                    return
                }
                do {
                    self.run += 1
                    self.player.stop()
                    self.engine.stop()
                    if self.tapped {
                        self.engine.inputNode.removeTap(onBus: 0)
                        self.tapped = false
                    }
                    try self.listenOnQueue()
                    for sentence in self.sentences {
                        for sound in sentence.unplayed {
                            self.schedule(sound, of: sentence.id)
                        }
                    }
                    self.resume()
                    continuation.resume()
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func stop(audio: TalkAudio?) async {
        await withCheckedContinuation { continuation in
            queue.async {
                self.stopped = true
                self.sentences = []
                self.player.stop()
                if self.tapped {
                    self.engine.inputNode.removeTap(onBus: 0)
                    self.tapped = false
                }
                self.engine.stop()
                try? self.engine.inputNode.setVoiceProcessingEnabled(false)
                audio?.restore()
                continuation.resume()
            }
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
            guard wave == self.wave, !self.stopped else { return }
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
            guard wave > self.wave else { return }
            self.wave = wave
            self.sentences = []
            self.player.stop()
        }
    }

    private func play(_ sound: AVAudioPCMBuffer, of sentence: UInt64, wave: UInt64) {
        guard wave == self.wave, !stopped else { return }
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
        let input = engine.inputNode
        let hardware = input.outputFormat(forBus: 0)
        guard hardware.sampleRate > 0, hardware.channelCount > 0 else { throw Failure.noMicrophone }
        let bufferSize = AVAudioFrameCount(max(hardware.sampleRate / 50, 256))
        // A tap with another format than its microphone ends the app, and the format read here can be the one
        // before a change of the audio device.
        input.installTap(onBus: 0, bufferSize: bufferSize, format: nil) { @Sendable [weak self] buffer, _ in
            self?.take(buffer)
        }
        tapped = true
        engine.prepare()
        try engine.start()
    }

    private func take(_ buffer: AVAudioPCMBuffer) {
        if buffer.format != microphone {
            microphone = buffer.format
            forEars = TalkConverter(from: buffer.format, to: ears)
            forWords = TalkConverter(from: buffer.format, to: words)
        }
        loudness(buffer.decibelsBelowFullScale)
        if let heard = forEars?.convert(buffer), let samples = heard.floatChannelData?[0] {
            runtime.talkHear(UnsafeBufferPointer(start: samples, count: Int(heard.frameLength)))
        }
        if let heard = forWords?.convert(buffer) {
            hearWords(heard)
        }
    }
}
