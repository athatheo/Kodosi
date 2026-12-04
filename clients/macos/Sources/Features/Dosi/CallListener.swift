import AppKit
import KodosiBridge
import KodosiListen
import Network
import Observation

/// Lets Dosi listen to a call, or to a meeting in the room, on this Mac. The engine hears it here,
/// and the runtime keeps its transcript on Dosi's canvas and gives it to Dosi when it ends.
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
    /// macOS lets Kodosi use no microphone, so the last start ended before the call.
    var refusedMicrophone = false
    /// Whether the models of the chosen language are on this Mac, once Kodosi has looked.
    private(set) var modelsReady: Bool?
    /// The share of the models that a download before the start has, while it runs.
    private(set) var downloading: Double?
    var notes: Bool {
        didSet { defaults.set(notes, forKey: Self.notesKey) }
    }

    var language: String {
        didSet { defaults.set(language, forKey: Self.languageKey) }
    }

    var failed: ((String) -> Void)?
    /// The call is on the runtime, and its transcript on Dosi's canvas.
    var started: (() -> Void)?

    @ObservationIgnored private let dosi: DosiStore
    @ObservationIgnored private let folder: URL
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var session: ListenSession?
    @ObservationIgnored private var call: DosiListen?
    @ObservationIgnored private var starting: Task<Void, Never>?
    @ObservationIgnored private var events: AsyncStream<ListenEvent>.Continuation?
    @ObservationIgnored private var sleeps: any NSObjectProtocol?
    @ObservationIgnored private var download: Task<Void, Never>?
    @ObservationIgnored private let network = NWPathMonitor()
    /// The network costs money or saves data, as a phone's hotspot or Low Data Mode does.
    @ObservationIgnored private var thrifty = false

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
        network.pathUpdateHandler = { [weak self] path in
            MainActor.assumeIsolated { self?.thrifty = path.isExpensive || path.isConstrained }
        }
        network.start(queue: .main)
    }

    /// The languages that the person reads, in their order, with English last when it is not one.
    /// A language keeps its script, as Chinese does.
    static var languages: [String] {
        var codes: [String] = []
        for identifier in Locale.preferredLanguages + ["en"] {
            let language = Locale.Language(identifier: identifier)
            guard let code = language.languageCode?.identifier else { continue }
            let named = language.script.map { "\(code)-\($0.identifier)" } ?? code
            if !codes.contains(named) {
                codes.append(named)
            }
        }
        return codes
    }

    var downloadSize: String {
        ByteCountFormatter.string(fromByteCount: ListenModels.size(for: Locale.Language(identifier: language)), countStyle: .file)
    }

    var busy: Bool {
        phase != .off
    }

    /// Downloads the models of the chosen language while the person picks the call, so that it
    /// starts at once. On a network that costs money or saves data, the download waits for the start.
    func prepare() async {
        await download?.value
        let chosen = Locale.Language(identifier: language)
        let ready = await ListenModels.ready(in: folder, language: chosen)
        guard !Task.isCancelled else { return }
        modelsReady = ready
        guard !ready, download == nil, !thrifty, phase == .off else { return }
        let task = Task { [folder, weak self] in
            _ = try? await ListenModels.download(in: folder, language: chosen) { share in
                Task { @MainActor in self?.downloaded(share) }
            }
        }
        download = task
        downloading = 0
        await task.value
        if download == task {
            download = nil
            downloading = nil
        }
        let done = await ListenModels.ready(in: folder, language: chosen)
        if !Task.isCancelled {
            modelsReady = done
        }
    }

    func start(_ source: ListenSource) {
        guard phase == .off else { return }
        self.source = source
        silent = false
        refusedMicrophone = false
        levels = [:]
        phase = .preparing(downloading ?? (modelsReady == true ? 1 : 0))
        let (stream, events) = AsyncStream<ListenEvent>.makeStream()
        self.events = events
        Task { [weak self] in
            for await event in stream {
                self?.take(event)
            }
        }
        let before = starting
        starting = Task {
            await before?.value
            await open(source, events: events)
        }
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

    /// The engine stops when the runtime ends the call, as at its time limit, or when Dosi is off.
    func follow(_ listen: DosiListen?, on: Bool) {
        if !on || (call != nil && listen?.call != call?.call) {
            call = nil
            stop()
        }
    }

    /// Stops hearing at once, as when the app leaves the runtime, which then ends the call.
    func drop() {
        call = nil
        stop()
    }

    /// Gives the last words to the runtime before the app quits, for at most `limit`.
    func end(within limit: Duration) async {
        stop()
        let deadline = ContinuousClock.now + limit
        while phase != .off, ContinuousClock.now < deadline {
            try? await Task.sleep(for: .milliseconds(50))
        }
    }

    private func open(_ source: ListenSource, events: AsyncStream<ListenEvent>.Continuation) async {
        do {
            try await ListenSession.allowMicrophone()
            await download?.value
            let language = Locale.Language(identifier: language)
            let models = try await ListenModels.load(in: folder, language: language) { [weak self] share in
                Task { @MainActor in
                    if case .preparing = self?.phase {
                        self?.phase = .preparing(share)
                    }
                }
            }
            try Task.checkCancellation()
            let name = switch source.kind {
            case .everything: String(localized: "the sound of this Mac")
            case .room: String(localized: "this room")
            case .app: source.name
            }
            let (dosi, offset, notes, room) = (dosi, TimeZone.current.secondsFromGMT() / 60, notes, source.kind == .room)
            // A cancelled request would leave its call on the runtime with nobody to end it.
            let call = try await Task { try await dosi.listen(to: name, utcOffsetMinutes: offset, notes: notes, room: room) }.value
            guard !Task.isCancelled else {
                Task { try? await dosi.stopListening(call.call) }
                return
            }
            self.call = call
            started?()
            let session = try await ListenSession.start(source, language: language, models: models) { events.yield($0) }
            guard !Task.isCancelled else {
                await session.stop()
                return
            }
            self.session = session
            since = Date()
            phase = .listening
        } catch ListenFailure.microphoneDenied {
            guard !Task.isCancelled else { return }
            refusedMicrophone = true
            finish()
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
            silent = silent || (side == .others && source?.kind != .room)
        case let .ended(error?):
            failed?(Self.message(error))
            stop()
        case .ended(nil):
            finish()
        }
    }

    private func downloaded(_ share: Double) {
        guard download != nil else { return }
        downloading = share
        if case .preparing = phase {
            phase = .preparing(share)
        }
    }

    private func finish() {
        if let call {
            let dosi = dosi
            Task { try? await dosi.stopListening(call.call) }
        }
        call = nil
        session = nil
        events?.finish()
        events = nil
        since = nil
        levels = [:]
        silent = false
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
        case .noSound:
            String(localized: "macOS gave Kodosi no sound of the call. Try again, or choose All sound of this Mac.")
        case nil:
            String(localized: "Dosi could not listen to the call: \(error.localizedDescription)")
        }
    }
}
