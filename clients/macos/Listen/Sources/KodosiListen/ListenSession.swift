import AVFoundation
import Foundation

/// Listens to a call: the person's microphone is one side, the sound of the call app is the other.
/// Each side gets its own recognizer; the other people's side also gets the speaker model, which
/// tells their voices apart. In a room the microphone is the only side, the others', and the speaker
/// model tells all voices apart. Words leave a side in the order of their times.
@MainActor
public final class ListenSession {
    private let microphone: Microphone
    private let tap: CallTap?
    private let feeds: [AsyncStream<[Float]>.Continuation]
    private let sides: [Task<Void, Never>]
    private let events: @Sendable (ListenEvent) -> Void
    private var stopped = false

    private init(
        microphone: Microphone, tap: CallTap?, feeds: [AsyncStream<[Float]>.Continuation], sides: [Task<Void, Never>],
        events: @escaping @Sendable (ListenEvent) -> Void,
    ) {
        self.microphone = microphone
        self.tap = tap
        self.feeds = feeds
        self.sides = sides
        self.events = events
    }

    /// macOS asks the person the first time and remembers the answer. Ask before `start`.
    public static func allowMicrophone() async throws {
        guard await AVAudioApplication.requestRecordPermission() else { throw ListenFailure.microphoneDenied }
    }

    public static func start(
        _ source: ListenSource, language: Locale.Language, models: ListenModels,
        events: @escaping @Sendable (ListenEvent) -> Void,
    ) async throws -> ListenSession {
        var made: [any Recognizer] = []
        do {
            let others = try await recognizer(language: language, models: models)
            made.append(others)
            let speakers = Speakers(models: models.speakers, config: ListenModels.speakersConfig)
            let origin = mach_absolute_time()
            let (othersSound, othersFeed) = AsyncStream<[Float]>.makeStream(bufferingPolicy: .bufferingNewest(buffered))
            let voices = SoundBatcher(origin: origin) { othersFeed.yield($0) }
            var feeds = [othersFeed]
            var listeners = [(SideListener(side: .others, recognizer: others, speakers: speakers, events: events), othersSound)]
            let microphone: Microphone
            let tap: CallTap?
            if source.kind == .room {
                microphone = Microphone(batcher: voices)
                tap = nil
            } else {
                let you = try await recognizer(language: language, models: models)
                made.append(you)
                let (youSound, youFeed) = AsyncStream<[Float]>.makeStream(bufferingPolicy: .bufferingNewest(buffered))
                feeds.append(youFeed)
                listeners.append((SideListener(side: .you, recognizer: you, speakers: nil, events: events), youSound))
                microphone = Microphone(batcher: SoundBatcher(origin: origin) { youFeed.yield($0) })
                if case let .app(bundleID) = source.kind {
                    tap = try CallTap(app: bundleID, batcher: voices)
                } else {
                    tap = try CallTap(app: nil, batcher: voices)
                }
            }
            do {
                try microphone.start { error in events(.ended(error)) }
            } catch {
                tap?.stop()
                throw error
            }
            let sides = listeners.map { listener, sound in Task.detached { await listener.run(sound) } }
            return ListenSession(microphone: microphone, tap: tap, feeds: feeds, sides: sides, events: events)
        } catch {
            for recognizer in made {
                _ = try? await recognizer.finish()
            }
            throw error
        }
    }

    /// Gives the words of the last sound, then ends.
    public func stop() async {
        guard !stopped else { return }
        stopped = true
        microphone.stop()
        tap?.stop()
        for feed in feeds {
            feed.finish()
        }
        for side in sides {
            await side.value
        }
        events(.ended(nil))
    }

    private static func recognizer(language: Locale.Language, models: ListenModels) async throws -> any Recognizer {
        if let words = models.words, ListenLanguage.usesParakeet(language) {
            return try await ParakeetRecognizer(models: words)
        }
        return try await AppleRecognizer(language: language)
    }
}

private let silentFor = 15.0
private let quietTell = 1.0
/// Ten minutes of sound in pieces of a tenth of a second: a side's time counts the sound that it
/// got, so it keeps every piece unless its recognizer stops working.
private let buffered = 6000

/// Turns the sound of one side into words with times, and tells them as `ListenEvent.heard`.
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
        do {
            for await samples in sound {
                position += samples.count
                loud = loud || samples.contains { $0 != 0 }
                events(.level(side: side, level: level(of: samples)))
                if !loud, !warned, Double(position) / sampleRate >= silentFor {
                    warned = true
                    events(.silent(side: side))
                }
                try await speakers?.hear(samples)
                let recognized = try await recognizer.hear(samples)
                pending += recognized.words
                let words = await release(&pending, all: false)
                let until = min(recognized.until, pending.first?.start ?? recognized.until)
                if !words.isEmpty || until - told >= quietTell {
                    events(.heard(side: side, words: words, until: until))
                    told = until
                }
            }
            try await speakers?.finish()
            pending += try await recognizer.finish().words
            let words = await release(&pending, all: true)
            events(.heard(side: side, words: words, until: Double(position) / sampleRate))
        } catch {
            events(.ended(error))
        }
    }

    /// The words that the speaker model has reached, each with the voice that said it.
    private func release(_ pending: inout [ListenWord], all: Bool) async -> [ListenWord] {
        guard let speakers else {
            defer { pending = [] }
            return pending
        }
        let covered = await speakers.covered
        var released: [ListenWord] = []
        while let word = pending.first, all || word.end <= covered {
            pending.removeFirst()
            var named = word
            named.speaker = await speakers.speaker(from: word.start, to: word.end)
            released.append(named)
        }
        return released
    }
}
