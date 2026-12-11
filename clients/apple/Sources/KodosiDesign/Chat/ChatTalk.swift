import AVFoundation
import KodosiBridge
import os
import SwiftUI

@MainActor
@Observable
public final class ChatTalk {
    public enum Phase: Equatable {
        case off, starting, listening
    }

    public private(set) var phase = Phase.off
    private(set) var turn = TalkTurn(at: Date())
    public private(set) var level = 0.0
    private(set) var sent = 0
    public var trouble: TalkTrouble?
    public private(set) var available: Bool

    @ObservationIgnored private var engineTurn = TalkTurn(at: Date())
    @ObservationIgnored private weak var chat: SessionChat?
    @ObservationIgnored private var append: ((String) -> Void)?
    @ObservationIgnored private var onSend: ((String) -> Bool)?
    @ObservationIgnored private let input: any TalkInput.Type
    @ObservationIgnored private var listener: any TalkInput?
    @ObservationIgnored private var opening: Task<Void, Never>?
    @ObservationIgnored private var pacing: Task<Void, Never>?
    @ObservationIgnored private var attempt = 0

    private weak static var current: ChatTalk?
    /// Permission can arrive after a composer closes. The next owner waits for that input to stop.
    private static var closing: Task<Void, Never>?
    private static var closingToken = 0

    static var hasActiveMicrophone: Bool {
        current != nil || closing != nil
    }

    init(input: any TalkInput.Type) {
        self.input = input
        available = input.knownAvailable ?? false
    }

    public convenience init() {
        self.init(input: TalkListener.self)
    }

    var holds: Bool {
        (append != nil && onSend == nil) || chat?.question != nil
    }

    public var words: String {
        turn.words.text
    }

    public var quietSince: Date? {
        holds ? nil : turn.quietSince
    }

    public var sendAsked: Date? {
        turn.sendAsked
    }

    public func findAvailable() async {
        available = await input.available()
    }

    public static func releaseMicrophone() async {
        current?.end()
        await closing?.value
    }

    func begin(in chat: SessionChat, names: [String]) {
        guard phase == .off else { return }
        self.chat = chat
        begin(names: names)
    }

    public func dictate(names: [String], append: @escaping (String) -> Void, send: ((String) -> Bool)? = nil) {
        guard phase == .off else { return }
        self.append = append
        onSend = send
        begin(names: names)
    }

    private func begin(names: [String]) {
        MessageReader.shared.stop()
        Self.current?.end()
        Self.current = self
        let earlier = Self.closing
        trouble = nil
        resetTurn()
        phase = .starting
        attempt += 1
        let attempt = attempt
        opening = Task {
            await earlier?.value
            guard opens(attempt), !Task.isCancelled else { return }
            await open(names: names, attempt: attempt)
        }
    }

    public func send() {
        guard phase == .listening else { return }
        let step = engineTurn.askToSend(at: Date(), holding: holds)
        syncTurn()
        apply(step)
        if step == .wait, engineTurn.sendAsked != nil {
            let listener = listener
            Task { await listener?.settle() }
        }
    }

    public func end(keepingWords: Bool = true) {
        guard phase != .off else { return }
        phase = .off
        if Self.current === self {
            Self.current = nil
        }
        opening?.cancel()
        pacing?.cancel()
        let words = engineTurn.takeUnsent()
        syncTurn()
        if keepingWords {
            keep(words)
        }
        append = nil
        onSend = nil
        chat = nil
        level = 0
        Self.closingToken &+= 1
        let token = Self.closingToken
        let task = Task { [opening, listener] in
            await opening?.value
            await listener?.stop()
        }
        Self.closing = task
        Task {
            await task.value
            if Self.closingToken == token {
                Self.closing = nil
            }
        }
        opening = nil
        listener = nil
        pacing = nil
    }

    private func open(names: [String], attempt: Int) async {
        do {
            let listener = try await input.open(
                names: names,
                heard: { [weak self] heard in self?.hear(heard, attempt: attempt) },
                loudness: { [weak self] decibels in self?.hearSound(decibels, attempt: attempt) },
                ended: { [weak self] error in self?.listenerEnded(error, attempt: attempt) },
            )
            guard opens(attempt) else {
                await listener.stop()
                return
            }
            self.listener = listener
            resetTurn()
            phase = .listening
            pacing = Task { await pace() }
        } catch is CancellationError {
            if opens(attempt) {
                end()
            }
        } catch TalkInputFailure.microphoneDenied {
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

    private func resetTurn() {
        engineTurn = TalkTurn(at: Date())
        turn = engineTurn
    }

    private func syncTurn() {
        if engineTurn.words != turn.words || engineTurn.quietSince != turn.quietSince || engineTurn.sendAsked != turn.sendAsked {
            turn = engineTurn
        }
    }

    private func hear(_ result: TalkResult, attempt: Int) {
        guard self.attempt == attempt, phase == .listening else { return }
        let step = engineTurn.hear(result, at: Date(), holding: holds)
        syncTurn()
        apply(step)
    }

    private func hearSound(_ decibels: Double, attempt: Int) {
        guard self.attempt == attempt, phase == .listening else { return }
        let nextLevel = min(max((decibels + 50) / 45, 0), 1)
        if abs(nextLevel - level) > 0.01 || (nextLevel == 0 && level != 0) {
            level = nextLevel
        }
        engineTurn.sound(decibels, at: Date())
        syncTurn()
    }

    private func pace() async {
        while phase == .listening, !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(100))
            guard phase == .listening, !Task.isCancelled else { return }
            let askedBefore = engineTurn.sendAsked
            let step = engineTurn.tick(at: Date(), holding: holds)
            syncTurn()
            apply(step)
            if step == .wait, askedBefore == nil, engineTurn.sendAsked != nil {
                let listener = listener
                Task { await listener?.settle() }
            }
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
        if let onSend {
            if onSend(message) {
                sent += 1
            } else {
                keep(message)
                end()
            }
            return
        }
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
        guard !words.isEmpty else { return }
        if let append {
            append(words)
        } else if let chat {
            chat.draft = TalkWords.joined(chat.draft, words)
        }
    }

    private func listenerEnded(_ error: any Error?, attempt: Int) {
        guard self.attempt == attempt, phase != .off else { return }
        if let error, !(error is CancellationError) {
            Logger.app.error("Talking stopped: \(error.localizedDescription, privacy: .public)")
            trouble = .failed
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
protocol TalkInput: AnyObject {
    static var knownAvailable: Bool? { get }
    static func available() async -> Bool
    static func open(
        names: [String], heard: @escaping @MainActor (TalkResult) -> Void, loudness: @escaping @MainActor (Double) -> Void,
        ended: @escaping @MainActor (any Error?) -> Void,
    ) async throws -> Self
    func settle() async
    func stop() async
}

enum TalkInputFailure: Error {
    case microphoneDenied, noMicrophone
}

@MainActor
private final class TalkListener: TalkInput {
    private let recognizer: TalkRecognizer
    private let microphone: Microphone
    private let audio: TalkAudio
    private var observers: [any NSObjectProtocol] = []
    private var stopped = false
    static var knownAvailable: Bool?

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
        guard await AVAudioApplication.requestRecordPermission() else { throw TalkInputFailure.microphoneDenied }
        try Task.checkCancellation()
        let recognizer = try await TalkRecognizer.prepare(languages: Locale.preferredLanguages, names: names)
        let microphone = Microphone(
            format: recognizer.format,
            feed: { @Sendable buffer in recognizer.hear(buffer) },
            loudness: { @Sendable decibels in Task { @MainActor in loudness(decibels) } },
        )
        let listener = TalkListener(recognizer: recognizer, microphone: microphone)
        let engine: AVAudioEngine
        do {
            try await microphone.prepareAudio(audio: listener.audio)
            try Task.checkCancellation()
            try await recognizer.start(heard: heard, ended: ended)
            try Task.checkCancellation()
            engine = try await microphone.start()
        } catch {
            await listener.stop()
            throw error
        }
        listener.watch(engine: engine, ended: ended)
        return listener
    }

    func settle() async {
        guard !stopped else { return }
        await recognizer.settle()
    }

    func stop() async {
        guard !stopped else { return }
        stopped = true
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
        observers = []
        await microphone.stop(audio: audio)
        await recognizer.stop()
    }

    static func available() async -> Bool {
        if knownAvailable == true {
            return true
        }
        let found = await TalkRecognizer.available(languages: Locale.preferredLanguages)
        if found {
            knownAvailable = true
        }
        return found
    }

    private func watch(engine: AVAudioEngine, ended: @escaping @MainActor (any Error?) -> Void) {
        observers = audio.watch(ended: ended)
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, !self.stopped else { return }
                do {
                    try await microphone.restart()
                } catch {
                    if !stopped {
                        ended(error)
                    }
                }
            }
        })
    }
}

private final class Microphone: @unchecked Sendable {
    private static let queue = DispatchQueue(label: "com.kodosi.talk.audio", qos: .userInitiated)
    private var engine: AVAudioEngine?
    private let format: AVAudioFormat
    private let feed: @Sendable (AVAudioPCMBuffer) -> Void
    private let loudness: @Sendable (Double) -> Void
    private var tappedFormat: AVAudioFormat?
    private var converter: TalkConverter?
    private var tapped = false
    private var audioTaken = false
    private var closed = false
    private var lastLoudnessAt: CFAbsoluteTime = 0
    private var peakDecibels = -Double.infinity
    private static let loudnessInterval: CFAbsoluteTime = 1.0 / 15.0

    init(format: AVAudioFormat, feed: @escaping @Sendable (AVAudioPCMBuffer) -> Void, loudness: @escaping @Sendable (Double) -> Void) {
        self.format = format
        self.feed = feed
        self.loudness = loudness
    }

    func prepareAudio(audio: TalkAudio) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
            Self.queue.async {
                guard !self.closed else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                do {
                    try audio.take()
                    self.audioTaken = true
                    continuation.resume()
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func start() async throws -> AVAudioEngine {
        try await withCheckedThrowingContinuation { continuation in
            Self.queue.async {
                guard !self.closed else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                do {
                    let engine = try self.startOnQueue()
                    continuation.resume(returning: engine)
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func restart() async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
            Self.queue.async {
                guard !self.closed else {
                    continuation.resume()
                    return
                }
                do {
                    self.stopOnQueue()
                    _ = try self.startOnQueue()
                    continuation.resume()
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func stop(audio: TalkAudio) async {
        await withCheckedContinuation { continuation in
            Self.queue.async {
                self.closed = true
                self.stopOnQueue()
                if self.audioTaken {
                    self.audioTaken = false
                    audio.restore()
                }
                continuation.resume()
            }
        }
    }

    private func startOnQueue() throws -> AVAudioEngine {
        let engine = engine ?? AVAudioEngine()
        self.engine = engine
        let node = engine.inputNode
        let hardware = node.outputFormat(forBus: 0)
        guard hardware.sampleRate > 0, hardware.channelCount > 0 else { throw TalkInputFailure.noMicrophone }
        tappedFormat = nil
        converter = nil
        lastLoudnessAt = 0
        peakDecibels = -Double.infinity
        let bufferSize = AVAudioFrameCount(max(hardware.sampleRate / 50, 256))
        // A tap with another format than its microphone ends the app, and the format read here can be the one
        // before a change of the audio device.
        node.installTap(onBus: 0, bufferSize: bufferSize, format: nil) { @Sendable [weak self] buffer, _ in
            guard let self else { return }
            let now = CFAbsoluteTimeGetCurrent()
            let db = buffer.decibelsBelowFullScale
            if db > peakDecibels {
                peakDecibels = db
            }
            if now - lastLoudnessAt >= Self.loudnessInterval {
                let emit = peakDecibels
                lastLoudnessAt = now
                peakDecibels = -Double.infinity
                loudness(emit)
            }
            if buffer.format != tappedFormat {
                tappedFormat = buffer.format
                converter = TalkConverter(from: buffer.format, to: format)
            }
            guard let converted = converter?.convert(buffer) else { return }
            feed(converted)
        }
        tapped = true
        engine.prepare()
        try engine.start()
        return engine
    }

    private func stopOnQueue() {
        guard let engine else { return }
        engine.stop()
        if tapped {
            engine.inputNode.removeTap(onBus: 0)
            tapped = false
        }
    }
}
