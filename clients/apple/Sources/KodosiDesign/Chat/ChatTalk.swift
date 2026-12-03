import AVFoundation
import KodosiBridge
import os
import SwiftUI

@MainActor
@Observable
final class ChatTalk {
    enum Phase: Equatable {
        case off, starting, listening
    }

    private(set) var phase = Phase.off
    private(set) var turn = TalkTurn(at: Date())
    private(set) var level = 0.0
    private(set) var sent = 0
    var trouble: TalkTrouble?

    @ObservationIgnored private weak var chat: SessionChat?
    @ObservationIgnored private var listener: TalkListener?
    @ObservationIgnored private var opening: Task<Void, Never>?
    @ObservationIgnored private var stopping: Task<Void, Never>?
    @ObservationIgnored private var pacing: Task<Void, Never>?
    @ObservationIgnored private var attempt = 0

    private weak static var current: ChatTalk?

    var holds: Bool {
        chat?.question != nil
    }

    private(set) static var available: Bool?

    static func findAvailable() async -> Bool {
        if let available {
            return available
        }
        let found = await TalkListener.available()
        available = found
        return found
    }

    func begin(in chat: SessionChat, names: [String]) {
        guard phase == .off else { return }
        var earlier = [opening, stopping]
        if let other = Self.current, other !== self {
            other.end()
            earlier += [other.opening, other.stopping]
        }
        Self.current = self
        self.chat = chat
        trouble = nil
        turn = TalkTurn(at: Date())
        phase = .starting
        attempt += 1
        let attempt = attempt
        opening = Task {
            for task in earlier {
                await task?.value
            }
            await open(names: names, attempt: attempt)
        }
    }

    func send() {
        guard phase == .listening else { return }
        apply(turn.askToSend(at: Date(), holding: holds))
    }

    func end() {
        guard phase != .off else { return }
        phase = .off
        if Self.current === self {
            Self.current = nil
        }
        opening?.cancel()
        pacing?.cancel()
        keep(turn.takeUnsent())
        level = 0
        if let listener {
            self.listener = nil
            stopping = Task { await listener.stop() }
        }
    }

    private func open(names: [String], attempt: Int) async {
        do {
            let listener = try await TalkListener.open(
                names: names,
                heard: { [weak self] heard in self?.hear(heard) },
                loudness: { [weak self] decibels in self?.hearSound(decibels) },
                ended: { [weak self] error in self?.listenerEnded(error) },
            )
            guard opens(attempt) else {
                await listener.stop()
                return
            }
            self.listener = listener
            turn = TalkTurn(at: Date())
            phase = .listening
            pacing = Task { await pace() }
        } catch TalkListener.Failure.microphoneDenied {
            fail(.microphone, attempt: attempt)
        } catch TalkRecognizer.Failure.unsupported {
            fail(.unsupported, attempt: attempt)
        } catch {
            Logger.app.error("Talking could not start: \(error.localizedDescription, privacy: .public)")
            fail(.failed, attempt: attempt)
        }
    }

    private func opens(_ attempt: Int) -> Bool {
        self.attempt == attempt && phase == .starting
    }

    private func hear(_ result: TalkResult) {
        guard phase == .listening else { return }
        apply(turn.hear(result, at: Date(), holding: holds))
    }

    private func hearSound(_ decibels: Double) {
        guard phase == .listening else { return }
        level = min(max((decibels + 50) / 45, 0), 1)
        turn.sound(decibels, at: Date())
    }

    private func pace() async {
        while phase == .listening, !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(100))
            guard phase == .listening else { return }
            apply(turn.tick(at: Date(), holding: holds))
        }
    }

    private func apply(_ step: TalkTurn.Step) {
        switch step {
        case .wait:
            break
        case let .send(message):
            deliver(message)
        case .end:
            end()
        }
    }

    private func deliver(_ message: String) {
        guard let chat, chat.canWrite else {
            keep(message)
            end()
            return
        }
        chat.draft = TalkWords.joined(chat.draft.trimmingCharacters(in: .whitespacesAndNewlines), message)
        if chat.submit() {
            sent += 1
        }
    }

    private func keep(_ words: String) {
        guard let chat, !words.isEmpty else { return }
        chat.draft = TalkWords.joined(chat.draft, words)
    }

    private func listenerEnded(_ error: any Error?) {
        guard phase == .listening else { return }
        if let error, !(error is CancellationError) {
            Logger.app.error("Talking stopped: \(error.localizedDescription, privacy: .public)")
        }
        end()
    }

    private func fail(_ trouble: TalkTrouble, attempt: Int) {
        guard opens(attempt) else { return }
        self.trouble = trouble
        end()
    }
}

@MainActor
private final class TalkListener {
    enum Failure: Error {
        case microphoneDenied, noMicrophone
    }

    private let recognizer: TalkRecognizer
    private let microphone: Microphone
    private let audio: TalkAudio
    private var observers: [any NSObjectProtocol] = []

    private init(recognizer: TalkRecognizer, microphone: Microphone) {
        self.recognizer = recognizer
        self.microphone = microphone
        audio = TalkAudio()
    }

    static func open(
        names: [String],
        heard: @escaping @MainActor (TalkResult) -> Void,
        loudness: @escaping @MainActor (Double) -> Void,
        ended: @escaping @MainActor (any Error?) -> Void,
    ) async throws -> TalkListener {
        guard await AVAudioApplication.requestRecordPermission() else { throw Failure.microphoneDenied }
        let recognizer = try await TalkRecognizer.prepare(languages: Locale.preferredLanguages, names: names)
        let microphone = Microphone(
            format: recognizer.format, feed: { recognizer.hear($0) },
            loudness: { decibels in Task { @MainActor in loudness(decibels) } },
        )
        let listener = TalkListener(recognizer: recognizer, microphone: microphone)
        do {
            try listener.audio.take()
            try await recognizer.start(heard: heard, ended: ended)
            try microphone.start()
        } catch {
            await listener.stop()
            throw error
        }
        listener.watch(ended: ended)
        return listener
    }

    func stop() async {
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
        observers = []
        microphone.stop()
        await recognizer.stop()
        audio.restore()
    }

    static func available() async -> Bool {
        await TalkRecognizer.available(languages: Locale.preferredLanguages)
    }

    private func watch(ended: @escaping @MainActor (any Error?) -> Void) {
        observers = audio.watch(ended: ended)
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: microphone.engine, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                do {
                    try self?.microphone.restart()
                } catch {
                    ended(error)
                }
            }
        })
    }
}

private final class Microphone: @unchecked Sendable {
    let engine = AVAudioEngine()
    private let format: AVAudioFormat
    private let feed: @Sendable (AVAudioPCMBuffer) -> Void
    private let loudness: @Sendable (Double) -> Void
    private var converter: TalkConverter?

    init(format: AVAudioFormat, feed: @escaping @Sendable (AVAudioPCMBuffer) -> Void, loudness: @escaping @Sendable (Double) -> Void) {
        self.format = format
        self.feed = feed
        self.loudness = loudness
    }

    func start() throws {
        let node = engine.inputNode
        let hardware = node.outputFormat(forBus: 0)
        guard hardware.sampleRate > 0, hardware.channelCount > 0 else { throw TalkListener.Failure.noMicrophone }
        converter = TalkConverter(from: hardware, to: format)
        node.installTap(onBus: 0, bufferSize: 4096, format: hardware) { [weak self] buffer, _ in
            self?.take(buffer)
        }
        engine.prepare()
        try engine.start()
    }

    func restart() throws {
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
        try start()
    }

    func stop() {
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
    }

    private func take(_ buffer: AVAudioPCMBuffer) {
        loudness(buffer.decibelsBelowFullScale)
        guard let converted = converter?.convert(buffer) else { return }
        feed(converted)
    }
}
