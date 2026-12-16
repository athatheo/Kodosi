import AVFoundation
import KodosiBridge
import KodosiDesign
import os
import SwiftUI

@MainActor
@Observable
final class DosiTalk {
    enum Phase: Equatable {
        case off, starting, on
    }

    enum Turn: String, Decodable {
        case listening, thinking, speaking
    }

    struct Shown: Decodable, Equatable {
        let phase: Turn
        let words: String
        let heard: Bool
        let saying: String
        let low: Bool
    }

    private enum Failure: Error {
        case noModels, noRuntime
    }

    private(set) var phase = Phase.off
    private(set) var computer: DosiComputer?
    private(set) var shown: Shown?
    private(set) var level = 0.0
    var trouble: TalkTrouble?
    private var localAvailable = false
    private(set) var usingSoniox = false
    var available: Bool { SpeechAccount.shared.enabled ? Self.hasDetector : localAvailable }

    @ObservationIgnored var notify: (String) -> Void = { _ in }
    @ObservationIgnored var changed: () -> Void = {}

    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private let runtime: RuntimeHandle
    @ObservationIgnored private var recognizer: TalkRecognizer?
    @ObservationIgnored private var sound: DosiTalkSound?
    @ObservationIgnored private let microphone = TalkMicrophone()
    @ObservationIgnored private var observers: [any NSObjectProtocol] = []
    @ObservationIgnored private var opening: Task<Void, Never>?
    @ObservationIgnored private var stopping: Task<Void, Never>?
    @ObservationIgnored private var deadline: Task<Void, Never>?
    @ObservationIgnored private var settling: Task<Void, Never>?
    @ObservationIgnored private var attempt = 0
    @ObservationIgnored private var pending = ""
    @ObservationIgnored private var settled = false
    @ObservationIgnored private var heardWords = false
    @ObservationIgnored private var ending = false

    private static let lateWords = Duration.milliseconds(80)
    private static let mostToGetReady = Duration.seconds(120)
    private static let mostToEnd = Duration.seconds(4)

    private static var languages: [String] {
        Locale.preferredLanguages.filter { Locale(identifier: $0).language.languageCode == .english } + ["en-US"]
    }

    private static let models = Bundle.main.bundleURL.appending(path: "Talk", directoryHint: .isDirectory)
    private static let hasDetector = FileManager.default.fileExists(atPath: models.appending(path: "silero_vad_16k_op15.onnx").path)
    private static let hasVoice = FileManager.default.fileExists(atPath: models.appending(path: "model.q8.gguf").path)

    init(commands: CommandSink, runtime: RuntimeHandle) {
        self.commands = commands
        self.runtime = runtime
    }

    func findAvailable() async {
        guard !localAvailable, Self.hasVoice else { return }
        localAvailable = await TalkRecognizer.available(languages: Self.languages)
    }

    func begin(with computer: DosiComputer, names: [String]) {
        guard phase == .off else { return }
        trouble = nil
        self.computer = computer
        phase = .starting
        attempt += 1
        let attempt = attempt
        let speech = SpeechAccount.shared.active
        usingSoniox = speech != nil
        let earlier = microphone.claim { [weak self] in self?.end() }
        opening = Task {
            await earlier?.value
            guard current(attempt) else { return }
            await open(with: computer, names: names, attempt: attempt, speech: speech)
        }
        changed()
    }

    func end() {
        guard phase != .off else { return }
        commands.send("talk.stop")
        close()
    }

    func finished() async {
        await stopping?.value
    }

    func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "talk.state" where phase == .on:
            if let problem = event.string("problem") {
                notify(problem)
            }
            guard let shown = try event.value("talk", as: Shown?.self) else { return close() }
            guard !ending else { return }
            deadline?.cancel()
            deadline = nil
            self.shown = shown
            if usingSoniox, !heardWords {
                heardWords = shown.words.contains { $0.isLetter || $0.isNumber }
            }
            sound?.lower(shown.low)
        case "talk.finish" where phase == .on && !ending:
            settle()
        default:
            break
        }
    }

    func turn(thinking mood: DosiFace.Mood) -> DosiTalkBar.Turn {
        guard phase == .on, let shown else { return .starting }
        return switch shown.phase {
        case .listening: .listening(words: shown.heard ? "" : shown.words)
        case .speaking where !shown.saying.isEmpty: .speaking(shown.saying)
        case .thinking, .speaking: .thinking(mood)
        }
    }

    private func open(with computer: DosiComputer, names: [String], attempt: Int, speech: UInt64?) async {
        do {
            guard speech == nil ? Self.hasVoice : Self.hasDetector else { throw Failure.noModels }
            guard await AVAudioApplication.requestRecordPermission() else {
                return fail(.microphone, attempt: attempt)
            }
            guard current(attempt) else { return }
            setDeadline(Self.mostToGetReady)
            let words: TalkRecognizer? = if speech != nil { nil }
            else { try await TalkRecognizer.prepare(languages: Self.languages, names: names) }
            guard current(attempt) else { await words?.stop(); return }
            recognizer = words
            guard SpeechAccount.shared.active == speech else { return close() }
            let audio = TalkAudio()
            let voice = try DosiTalkSound(
                audio: audio, runtime: runtime, words: words?.format, hearWords: { words?.hear($0) },
                loudness: { [weak self] decibels in
                    Task { @MainActor in
                        guard let self, self.current(attempt) else { return }
                        self.hearSound(decibels)
                    }
                },
            )
            sound = voice
            watch(voice, audio, attempt: attempt)
            DosiTalkPresence.show()
            async let running: Void = voice.start()
            try await words?.start(heard: { [weak self] result in
                guard let self, current(attempt) else { return }
                hear(result)
            }, ended: { [weak self] error in
                guard let self, current(attempt) else { return }
                recognizerEnded(error)
            })
            try await running
            guard current(attempt) else { return }
            guard SpeechAccount.shared.active == speech else { return close() }
            guard runtime.talkPlay(through: voice) else { throw Failure.noRuntime }
            ScreenAwake.talk(on: true)
            var fields: [String: JSONValue] = ["device": .string(computer.device), "models": .string(Self.models.path)]
            if let speech {
                fields["speech"] = .uint(speech)
                fields["languages"] = SpeechStream.languages
            }
            commands.request("talk.start", fields) { [weak self] result in
                guard let self, current(attempt) else { return }
                switch result {
                case .success: phase = .on
                case .failure: fail(.failed, attempt: attempt)
                }
            }
        } catch TalkRecognizer.Failure.unsupported {
            fail(.unsupported, attempt: attempt)
        } catch {
            guard current(attempt) else { return }
            Logger.app.error("A talk with Dosi could not start: \(error.localizedDescription, privacy: .public)")
            fail(.failed, attempt: attempt)
        }
    }

    private func current(_ attempt: Int) -> Bool {
        self.attempt == attempt && phase != .off
    }

    private func fail(_ trouble: TalkTrouble, attempt: Int) {
        guard current(attempt) else { return }
        self.trouble = trouble
        end()
    }

    private func setDeadline(_ duration: Duration) {
        deadline?.cancel()
        let attempt = attempt
        deadline = Task { [weak self] in
            try? await Task.sleep(for: duration)
            guard let self, !Task.isCancelled, current(attempt) else { return }
            if ending {
                end()
            } else {
                Logger.app.error("A talk with Dosi did not get ready in time.")
                fail(.failed, attempt: attempt)
            }
        }
    }

    private func lose(audible: Bool) {
        guard phase != .off, !ending else { return }
        if !heardWords {
            trouble = .failed
        }
        guard audible, phase == .on, CommandSink.didAcceptSynchronously(commands.send("talk.stop", ["cue": .bool(true)])) else {
            return end()
        }
        ending = true
        setDeadline(Self.mostToEnd)
    }

    private func close() {
        phase = .off
        computer = nil
        shown = nil
        level = 0
        pending = ""
        settled = false
        heardWords = false
        ending = false
        opening?.cancel()
        opening = nil
        deadline?.cancel()
        deadline = nil
        settling?.cancel()
        settling = nil
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
        observers = []
        ScreenAwake.talk(on: false)
        runtime.talkPlayEnded()
        let presence = DosiTalkPresence.end()
        stopping = microphone.release { [recognizer, sound] in
            await sound?.stop()
            await recognizer?.stop()
            await presence.value
        }
        recognizer = nil
        sound = nil
        changed()
    }

    private func hear(_ result: TalkResult) {
        heardWords = heardWords || result.words.contains { $0.isLetter || $0.isNumber }
        if result.final {
            let words = result.words.contains { $0.isLetter || $0.isNumber } ? result.words : pending
            pending = ""
            runtime.talkWords(done: words, pending: "", from: result.start, to: result.end, settled: false)
        } else {
            settling?.cancel()
            settling = nil
            settled = false
            pending = result.words
            runtime.talkWords(done: "", pending: pending, from: result.start, to: result.end, settled: false)
        }
        tellSettled()
    }

    private func settle() {
        guard let recognizer else { return }
        let currentAttempt = attempt
        settling?.cancel()
        settling = Task { [weak self] in
            await recognizer.settle()
            try? await Task.sleep(for: Self.lateWords)
            guard let self, !Task.isCancelled, current(currentAttempt) else { return }
            settled = true
            tellSettled()
        }
    }

    private func tellSettled() {
        guard settled, pending.isEmpty, phase != .off else { return }
        settled = false
        runtime.talkWords(done: "", pending: "", from: 0, to: 0, settled: true)
    }

    private func hearSound(_ decibels: Double) {
        level = min(max((decibels + 50) / 45, 0), 1)
    }

    private func recognizerEnded(_ error: any Error?) {
        Logger.app.error("The recognizer of a talk with Dosi stopped: \(error?.localizedDescription ?? "no error", privacy: .public)")
        lose(audible: true)
    }

    private func watch(_ sound: DosiTalkSound, _ audio: TalkAudio, attempt: Int) {
        observers = audio.watch { [weak self] _ in
            guard let self, current(attempt) else { return }
            end()
        }
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            guard (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt) == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue else { return }
            MainActor.assumeIsolated {
                guard let self, self.current(attempt) else { return }
                self.end()
            }
        })
        observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: sound.engine, queue: .main) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, current(attempt), let sound = self.sound else { return }
                do {
                    try await sound.restart()
                } catch {
                    guard current(attempt) else { return }
                    Logger.app.error("A talk with Dosi lost its audio: \(error.localizedDescription, privacy: .public)")
                    lose(audible: false)
                }
            }
        })
    }
}
