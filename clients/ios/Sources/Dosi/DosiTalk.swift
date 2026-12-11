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
    private(set) var shown: Shown?
    private(set) var level = 0.0
    var trouble: TalkTrouble?
    private(set) var available = false

    @ObservationIgnored var notify: (String) -> Void = { _ in }
    @ObservationIgnored var changed: () -> Void = {}

    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private let runtime: RuntimeHandle
    @ObservationIgnored private var recognizer: TalkRecognizer?
    @ObservationIgnored private var sound: DosiTalkSound?
    @ObservationIgnored private var audio: TalkAudio?
    @ObservationIgnored private var observers: [any NSObjectProtocol] = []
    @ObservationIgnored private var opening: Task<Void, Never>?
    @ObservationIgnored private var stopping: Task<Void, Never>?
    @ObservationIgnored private var readyLimit: Task<Void, Never>?
    @ObservationIgnored private var settling: Task<Void, Never>?
    @ObservationIgnored private var attempt = 0
    @ObservationIgnored private var pending = ""
    @ObservationIgnored private var settled = false
    @ObservationIgnored private var heardWords = false
    @ObservationIgnored private var ending = false
    @ObservationIgnored private var startingTalk = false

    /// Final words can reach the app a moment after the recognizer says that it settled them.
    private static let lateWords = Duration.milliseconds(80)
    private static let mostToGetReady = Duration.seconds(120)

    private static var languages: [String] {
        Locale.preferredLanguages.filter { Locale(identifier: $0).language.languageCode == .english } + ["en-US"]
    }

    private static var models: URL? {
        let folder = Bundle.main.bundleURL.appending(path: "Talk", directoryHint: .isDirectory)
        return FileManager.default.fileExists(atPath: folder.appending(path: "model.q8.gguf").path) ? folder : nil
    }

    init(commands: CommandSink, runtime: RuntimeHandle) {
        self.commands = commands
        self.runtime = runtime
    }

    func findAvailable() async {
        guard !available, Self.models != nil else { return }
        available = await TalkRecognizer.available(languages: Self.languages)
    }

    func begin(with computer: DosiComputer, names: [String]) {
        guard phase == .off else { return }
        trouble = nil
        phase = .starting
        attempt += 1
        let attempt = attempt
        // The talk before this one lets go of the microphone and the audio first.
        let earlier = [opening, stopping]
        opening = Task {
            for task in earlier {
                await task?.value
            }
            await open(with: computer, names: names, attempt: attempt)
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
        case "talk.result":
            if phase == .starting, startingTalk, event.string("operation") == "talk.start" {
                startingTalk = false
                phase = .on
            }
        case "talk.state":
            if let problem = event.string("problem") {
                notify(problem)
            }
            // Before the runtime has this talk, an end is the end of the talk before it.
            guard phase == .on else { return }
            guard let shown = try event.value("talk", as: Shown?.self) else { return close() }
            self.shown = shown
            sound?.lower(shown.low)
        case "talk.finish":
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

    private func open(with computer: DosiComputer, names: [String], attempt: Int) async {
        do {
            MessageReader.shared.stop()
            await ChatTalk.releaseMicrophone()
            guard current(attempt) else { return }
            guard await AVAudioApplication.requestRecordPermission() else {
                return fail(.microphone, attempt: attempt)
            }
            guard current(attempt) else { return }
            DosiTalkPresence.show()
            guard let models = Self.models else { throw Failure.noModels }
            let words = try await TalkRecognizer.prepare(languages: Self.languages, names: names)
            guard current(attempt) else { return await words.stop() }
            recognizer = words
            readyLimit = Task { [weak self] in
                try? await Task.sleep(for: Self.mostToGetReady)
                guard !Task.isCancelled else { return }
                self?.notReady(attempt)
            }
            try await words.start(heard: { [weak self] in self?.hear($0) }, ended: { [weak self] in self?.recognizerEnded($0) })
            guard current(attempt) else { return }
            let session = TalkAudio()
            audio = session
            let voice = try DosiTalkSound(
                runtime: runtime, words: words.format, hearWords: { words.hear($0) },
                loudness: { [weak self] decibels in Task { @MainActor in self?.hearSound(decibels) } },
            )
            sound = voice
            watch(voice, session)
            try await voice.start(audio: session)
            guard current(attempt) else { return }
            guard runtime.talkPlay(through: voice) else { throw Failure.noRuntime }
            ScreenAwake.talk(on: true)
            startingTalk = true
            _ = try await commands.request("talk.start", ["device": .string(computer.device), "models": .string(models.path)])
            startingTalk = false
            guard current(attempt) else {
                commands.send("talk.stop")
                return
            }
            phase = .on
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

    private func notReady(_ attempt: Int) {
        guard current(attempt), shown == nil else { return }
        Logger.app.error("A talk with Dosi did not get ready in time.")
        fail(.failed, attempt: attempt)
    }

    /// The person can be away from the screen, so they hear the end of a talk that stops by itself.
    private func lose(audible: Bool) {
        guard phase != .off, !ending else { return }
        if !heardWords {
            trouble = .failed
        }
        guard audible, phase == .on, CommandSink.didAcceptSynchronously(commands.send("talk.stop", ["cue": .bool(true)])) else {
            return end()
        }
        ending = true
    }

    private func close() {
        phase = .off
        shown = nil
        level = 0
        pending = ""
        settled = false
        heardWords = false
        ending = false
        startingTalk = false
        opening?.cancel()
        readyLimit?.cancel()
        settling?.cancel()
        settling = nil
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
        observers = []
        ScreenAwake.talk(on: false)
        let (recognizer, sound, audio) = (recognizer, sound, audio)
        (self.recognizer, self.sound, self.audio) = (nil, nil, nil)
        runtime.talkPlayEnded()
        let (earlier, presence) = (stopping, DosiTalkPresence.end())
        stopping = Task {
            await earlier?.value
            if let sound {
                await sound.stop(audio: audio)
            } else if let audio {
                await Task.detached { audio.restore() }.value
            }
            await recognizer?.stop()
            await presence.value
        }
        changed()
    }

    private func hear(_ result: TalkResult) {
        guard phase != .off else { return }
        heardWords = heardWords || result.words.contains { $0.isLetter || $0.isNumber }
        if result.final {
            // A recognizer can settle speech as punctuation alone; the words that it heard stay.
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
        guard phase != .off else { return }
        level = min(max((decibels + 50) / 45, 0), 1)
    }

    private func recognizerEnded(_ error: any Error?) {
        Logger.app.error("The recognizer of a talk with Dosi stopped: \(error?.localizedDescription ?? "no error", privacy: .public)")
        lose(audible: true)
    }

    private func watch(_ sound: DosiTalkSound, _ audio: TalkAudio) {
        observers = audio.watch { [weak self] _ in self?.end() }
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            let gone = (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt) == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
            MainActor.assumeIsolated {
                if gone {
                    self?.end()
                }
            }
        })
        observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: sound.engine, queue: .main) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, let sound = self.sound else { return }
                do {
                    try await sound.restart()
                } catch {
                    Logger.app.error("A talk with Dosi lost its audio: \(error.localizedDescription, privacy: .public)")
                    lose(audible: false)
                }
            }
        })
    }
}
