import AVFoundation
import Foundation

@MainActor
package final class ListenSession {
    private let microphone: Microphone
    private let tap: CallTap?
    private let feeds: [SoundBatcher]
    private let sides: [Task<Void, Never>]
    private let events: @Sendable (ListenEvent) -> Void
    private var stopping: Task<Void, Never>?
    private var clock: Task<Void, Never>?

    private init(
        microphone: Microphone, tap: CallTap?, feeds: [SoundBatcher], sides: [Task<Void, Never>],
        events: @escaping @Sendable (ListenEvent) -> Void,
    ) {
        self.microphone = microphone
        self.tap = tap
        self.feeds = feeds
        self.sides = sides
        self.events = events
    }

    package static func allowMicrophone() async throws {
        guard await AVAudioApplication.requestRecordPermission() else { throw ListenFailure.microphoneDenied }
    }

    package static func start(
        _ source: ListenSource, language: Locale.Language, models: ListenModels,
        events: @escaping @Sendable (ListenEvent) -> Void,
    ) async throws -> ListenSession {
        var made: [any Recognizer] = []
        do {
            let others: any Recognizer
            let you: any Recognizer?
            if source.kind == .room {
                others = try await recognizer(language: language, models: models)
                made.append(others)
                you = nil
            } else {
                async let loadOthers: Result<any Recognizer, any Error> = {
                    do { return try await .success(recognizer(language: language, models: models)) }
                    catch { return .failure(error) }
                }()
                async let loadYou: Result<any Recognizer, any Error> = {
                    do { return try await .success(recognizer(language: language, models: models)) }
                    catch { return .failure(error) }
                }()
                let othersResult = await loadOthers
                let youResult = await loadYou
                if case let .success(loaded) = othersResult {
                    made.append(loaded)
                }
                if case let .success(loaded) = youResult {
                    made.append(loaded)
                }
                others = try othersResult.get()
                you = try youResult.get()
            }
            try Task.checkCancellation()
            let speakers = Speakers(models: models.speakers, config: ListenModels.speakersConfig)
            return try capture(source, others: others, you: you, speakers: speakers, events: events)
        } catch {
            for recognizer in made {
                _ = try? await recognizer.finish()
            }
            throw error
        }
    }

    package static func stream(
        _ source: ListenSource, others: any Recognizer, you: any Recognizer?,
        events: @escaping @Sendable (ListenEvent) -> Void,
    ) throws -> ListenSession {
        guard (source.kind == .room) == (you == nil) else { throw ListenFailure.noMicrophone }
        let session = try capture(source, others: others, you: you, speakers: nil, events: events)
        session.clock = Task.detached { [feeds = session.feeds] in
            while !Task.isCancelled {
                do { try await Task.sleep(for: .milliseconds(500)) }
                catch { return }
                let now = mach_absolute_time()
                for feed in feeds {
                    feed.advanceSilence(at: now)
                }
            }
        }
        return session
    }

    private static func capture(
        _ source: ListenSource, others: any Recognizer, you: any Recognizer?, speakers: Speakers?,
        events: @escaping @Sendable (ListenEvent) -> Void,
    ) throws -> ListenSession {
        let origin = mach_absolute_time()
        let interrupted: @Sendable () -> Void = {
            events(.ended(ListenFailure.noSound(kAudioHardwareUnspecifiedError)))
        }
        let voices = SoundBatcher(origin: origin, interrupted: interrupted)
        var listeners = [(voices, SideListener(side: .others, recognizer: others, speakers: speakers, events: events))]
        let microphone: Microphone
        let tap: CallTap?
        if let you {
            let local = SoundBatcher(origin: origin, interrupted: interrupted)
            listeners.append((local, SideListener(side: .you, recognizer: you, speakers: nil, events: events)))
            microphone = Microphone(batcher: local)
            if case let .app(bundleID) = source.kind {
                tap = try CallTap(app: bundleID, batcher: voices)
            } else {
                tap = try CallTap(app: nil, batcher: voices)
            }
        } else {
            microphone = Microphone(batcher: voices)
            tap = nil
        }
        do {
            try microphone.start { error in events(.ended(error)) }
        } catch {
            tap?.stop()
            throw error
        }
        let sides = listeners.map { feed, listener in
            Task.detached { [sound = feed.sound] in await listener.run(sound) }
        }
        return ListenSession(microphone: microphone, tap: tap, feeds: listeners.map(\.0), sides: sides, events: events)
    }

    private func stopCapture() {
        clock?.cancel()
        microphone.stop()
        tap?.stop()
        for feed in feeds {
            feed.finish()
        }
    }

    isolated deinit {
        if stopping == nil {
            stopCapture()
        }
    }

    package func stop() async {
        if let stopping {
            await stopping.value
            return
        }
        stopCapture()
        let draining = Task { [sides, events] in
            for side in sides {
                await side.value
            }
            events(.ended(nil))
        }
        stopping = draining
        await draining.value
    }

    private static func recognizer(language: Locale.Language, models: ListenModels) async throws -> any Recognizer {
        if let words = models.words, ListenModels.usesParakeet(language) {
            return try await ParakeetRecognizer(models: words)
        }
        return try await AppleRecognizer(language: language)
    }
}

private let silentFor = 15.0
private let quietTell = 1.0

struct SideListener {
    let side: ListenSide
    let recognizer: any Recognizer
    let speakers: Speakers?
    let events: @Sendable (ListenEvent) -> Void

    func run(_ sound: AsyncStream<[Float]>) async {
        var pending: [ListenWord] = []
        var told = 0.0
        var position = 0
        var loud = false
        var warned = false
        var failure: any Error?
        do {
            for await samples in sound {
                position += samples.count
                loud = loud || samples.contains { $0 != 0 }
                events(.level(side: side, level: level(of: samples)))
                if !loud, !warned, Double(position) / sampleRate >= silentFor {
                    warned = true
                    events(.silent(side: side))
                }
                async let diarized: Void = speakers?.hear(samples) ?? ()
                async let heard = recognizer.hear(samples)
                let recognized = try await heard
                pending += recognized.words
                try await diarized
                let words = await release(&pending, all: false)
                let until = min(recognized.until, pending.first?.start ?? recognized.until)
                if !words.isEmpty || until - told >= quietTell {
                    events(.heard(side: side, words: words, until: until))
                    told = until
                }
            }
        } catch {
            failure = error
        }
        do {
            try await speakers?.finish()
        } catch {
            failure = failure ?? error
        }
        do {
            pending += try await recognizer.finish().words
        } catch {
            failure = failure ?? error
        }
        let words = await release(&pending, all: true)
        events(.heard(side: side, words: words, until: Double(position) / sampleRate))
        if let failure {
            events(.ended(failure))
        }
    }

    private func release(_ pending: inout [ListenWord], all: Bool) async -> [ListenWord] {
        guard !pending.isEmpty else { return [] }
        guard let speakers else {
            defer { pending = [] }
            return pending
        }
        let released = await speakers.named(pending, all: all)
        pending.removeFirst(released.count)
        return released
    }
}
