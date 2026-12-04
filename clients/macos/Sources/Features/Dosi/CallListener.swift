import AppKit
import KodosiBridge
import KodosiListen
import Observation

/// Lets Dosi listen to a call on this Mac. The engine hears the call here, and the runtime keeps
/// its transcript on Dosi's canvas and gives it to Dosi when the call ends.
@MainActor
@Observable
final class CallListener {
    enum Phase: Equatable {
        case off
        /// The speech models download, with the share that is done.
        case preparing(Double)
        case listening
        case stopping
    }

    private(set) var phase = Phase.off
    private(set) var source: ListenSource?
    private(set) var since: Date?
    private(set) var levels: [ListenSide: Double] = [:]
    /// The call's side gives only silence, as when macOS lets Kodosi record no sound or when nobody
    /// in the call speaks yet.
    private(set) var silent = false
    var notes: Bool {
        didSet { defaults.set(notes, forKey: Self.notesKey) }
    }

    var language: String {
        didSet { defaults.set(language, forKey: Self.languageKey) }
    }

    var failed: ((String) -> Void)?

    @ObservationIgnored private let dosi: DosiStore
    @ObservationIgnored private let folder: URL
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var session: ListenSession?
    @ObservationIgnored private var call: DosiListen?
    @ObservationIgnored private var starting: Task<Void, Never>?
    @ObservationIgnored private var events: AsyncStream<ListenEvent>.Continuation?
    @ObservationIgnored private var sleeps: any NSObjectProtocol?

    private static let notesKey = "listen.notes"
    private static let languageKey = "listen.language"

    init(dosi: DosiStore, folder: URL, defaults: UserDefaults) {
        self.dosi = dosi
        self.folder = folder
        self.defaults = defaults
        notes = defaults.object(forKey: Self.notesKey) as? Bool ?? true
        language = defaults.string(forKey: Self.languageKey) ?? Self.languages.first ?? "en"
        sleeps = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.willSleepNotification, object: nil, queue: .main,
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.stop() }
        }
    }

    /// The languages that the person reads, in their order, with English last when it is not one.
    static var languages: [String] {
        var codes: [String] = []
        for identifier in Locale.preferredLanguages + ["en"] {
            if let code = Locale.Language(identifier: identifier).languageCode?.identifier, !codes.contains(code) {
                codes.append(code)
            }
        }
        return codes
    }

    var modelsReady: Bool {
        ListenModels.ready(in: folder, language: Locale.Language(identifier: language))
    }

    var busy: Bool {
        phase != .off
    }

    func start(_ source: ListenSource) {
        guard phase == .off else { return }
        self.source = source
        silent = false
        levels = [:]
        phase = .preparing(modelsReady ? 1 : 0)
        let (stream, events) = AsyncStream<ListenEvent>.makeStream()
        self.events = events
        Task { [weak self] in
            for await event in stream {
                self?.take(event)
            }
        }
        starting = Task { await open(source, events: events) }
    }

    func stop() {
        switch phase {
        case .off, .stopping:
            return
        case .preparing:
            starting?.cancel()
            finish()
        case .listening:
            phase = .stopping
            if let session {
                Task { await session.stop() }
            }
        }
    }

    /// The engine stops when the runtime ends the call, as at its time limit or when Dosi turns off.
    func follow(_ listen: DosiListen?) {
        if let call, listen?.call != call.call {
            self.call = nil
            stop()
        }
    }

    private func open(_ source: ListenSource, events: AsyncStream<ListenEvent>.Continuation) async {
        do {
            try await ListenSession.allowMicrophone()
            let language = Locale.Language(identifier: language)
            let models = try await ListenModels.load(in: folder, language: language) { [weak self] share in
                Task { @MainActor in
                    if case .preparing = self?.phase {
                        self?.phase = .preparing(share)
                    }
                }
            }
            try Task.checkCancellation()
            let name = source.kind == .everything ? String(localized: "the sound of this Mac") : source.name
            let call = try await dosi.listen(to: name, utcOffsetMinutes: TimeZone.current.secondsFromGMT() / 60, notes: notes)
            guard !Task.isCancelled else {
                try? await dosi.stopListening(call.call)
                return
            }
            self.call = call
            let session = try await ListenSession.start(source, language: language, models: models) { events.yield($0) }
            guard !Task.isCancelled else {
                await session.stop()
                return
            }
            self.session = session
            since = Date()
            phase = .listening
        } catch {
            guard !Task.isCancelled else { return }
            failed?(Self.message(error))
            finish()
        }
    }

    private func take(_ event: ListenEvent) {
        switch event {
        case let .heard(side, words, until):
            guard let call else { return }
            let heard = words.map { word in
                DosiHeardWord(text: word.text, start: Self.milliseconds(word.start), end: Self.milliseconds(word.end), speaker: word.speaker)
            }
            dosi.hear(call: call.call, others: side == .others, words: heard, until: Self.milliseconds(until))
        case let .level(side, level):
            levels[side] = level
            if side == .others, level > 0 {
                silent = false
            }
        case let .silent(side):
            silent = silent || side == .others
        case let .ended(error?):
            failed?(Self.message(error))
            if phase == .listening {
                phase = .stopping
                if let session {
                    Task { await session.stop() }
                }
            }
        case .ended(nil):
            finish()
        }
    }

    private func finish() {
        if let call {
            let dosi = dosi
            Task { try? await dosi.stopListening(call.call) }
        }
        call = nil
        session = nil
        starting = nil
        events?.finish()
        events = nil
        since = nil
        levels = [:]
        phase = .off
    }

    private static func milliseconds(_ seconds: Double) -> Int {
        Int((seconds * 1000).rounded())
    }

    private static func message(_ error: any Error) -> String {
        switch error as? ListenFailure {
        case .microphoneDenied:
            String(localized: "Allow the microphone for Kodosi in System Settings.")
        case .noMicrophone:
            String(localized: "This Mac has no microphone that Kodosi can use.")
        case .languageUnsupported:
            String(localized: "This Mac cannot write down this language. Choose another language.")
        case .noSound, nil:
            String(localized: "Dosi could not listen to the call: \(error.localizedDescription)")
        }
    }
}
