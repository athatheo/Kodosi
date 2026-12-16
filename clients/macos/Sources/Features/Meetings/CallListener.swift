import AppKit
import CoreAudio
import KodosiBridge
import KodosiDesign
import KodosiKit
import KodosiListen
import Network
import Observation

@MainActor
@Observable
final class CallListener {
    enum Phase: Equatable {
        case off
        case preparing(Double)
        case listening
        case stopping
        case stopFailed(String)
    }

    enum AudioIssue {
        case microphone, systemAudio, noCallAudio, quiet
    }

    private(set) var phase = Phase.off
    private(set) var target: MeetingTarget?
    private(set) var recordingOnHost = false
    private(set) var usingSoniox = false
    private(set) var problem: String?
    private(set) var source: ListenSource?
    private(set) var since: Date?
    private(set) var levels: [ListenSide: Double] = [:]
    var audioIssue: AudioIssue?
    private(set) var modelsReady: Bool?
    private(set) var downloading: Double?
    private(set) var downloadError: (message: String, retryable: Bool)?
    var notes: Bool {
        didSet { defaults.set(notes, forKey: Self.notesKey) }
    }

    var language: String {
        didSet {
            guard language != oldValue else { return }
            defaults.set(language, forKey: Self.languageKey)
            modelsReady = nil
            downloadError = nil
            cachedModels = nil
        }
    }

    var failed: ((String) -> Void)?
    var started: ((MeetingTarget?) -> Void)?

    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private let folder: URL
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var session: ListenSession?
    @ObservationIgnored private(set) var call: Meeting?
    @ObservationIgnored private var starting: Task<Void, Never>?
    @ObservationIgnored private var awaitingCall = false
    @ObservationIgnored private var unsent: [(side: ListenSide, words: [ListenWord], until: Double)] = []
    @ObservationIgnored private var events: AsyncStream<ListenEvent>.Continuation?
    @ObservationIgnored private var hearing: Task<Void, Never>?
    @ObservationIgnored private var sleeps: any NSObjectProtocol?
    @ObservationIgnored private var download: (language: String, task: Task<ListenModels, any Error>)?
    @ObservationIgnored private var cachedModels: (language: String, models: ListenModels)?
    @ObservationIgnored private let network = NWPathMonitor()
    @ObservationIgnored private var thrifty = false

    private static let notesKey = "listen.notes"
    private static let languageKey = "listen.language"

    init(commands: CommandSink, folder: URL, defaults: UserDefaults) {
        self.commands = commands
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

    isolated deinit {
        if let sleeps {
            NSWorkspace.shared.notificationCenter.removeObserver(sleeps)
        }
        network.cancel()
    }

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
        let locale = Locale.Language(identifier: download?.language ?? language)
        return ByteCountFormatter.string(fromByteCount: ListenModels.size(for: locale), countStyle: .file)
    }

    var busy: Bool {
        phase != .off
    }

    func prepare(retry: Bool = false) async {
        if let active = download {
            guard active.language != language else { return }
            _ = await active.task.result
            guard !Task.isCancelled else { return }
            if download?.task == active.task {
                download = nil
                downloading = nil
            }
        }
        guard !Task.isCancelled else { return }
        let chosen = language
        let locale = Locale.Language(identifier: chosen)
        let ready = await ListenModels.ready(in: folder, language: locale)
        guard !Task.isCancelled, chosen == language else { return }
        modelsReady = ready
        if ready {
            downloadError = nil
        }
        guard !ready, download == nil, phase == .off, !thrifty || retry,
              downloadError == nil || (retry && downloadError?.retryable == true) else { return }
        let task = Task<ListenModels, any Error> { [folder, weak self] in
            try await ListenModels.load(in: folder, language: locale) { share in
                Task { @MainActor in self?.downloaded(share, for: chosen) }
            }
        }
        download = (chosen, task)
        downloadError = nil
        downloading = 0
        let result = await task.result
        guard download?.task == task else { return }
        download = nil
        downloading = nil
        guard chosen == language else { return }
        switch result {
        case let .success(loaded):
            cachedModels = (chosen, loaded)
        case let .failure(error):
            if case .languageUnsupported = error as? ListenFailure {
                downloadError = (Self.message(error), false)
            } else {
                downloadError = (String(localized: "Could not prepare the speech models."), true)
            }
            return
        }
        let done = await ListenModels.ready(in: folder, language: locale)
        if !Task.isCancelled, chosen == language {
            modelsReady = done
        }
    }

    func start(_ source: ListenSource, target: MeetingTarget?, notes: Bool, speech: UInt64? = nil) {
        guard !busy, !recordingOnHost, speech != nil || downloadError?.retryable != false else { return }
        usingSoniox = speech != nil
        self.target = target
        self.source = source
        problem = nil
        audioIssue = nil
        levels = [:]
        phase = .preparing(usingSoniox ? 1 : downloading ?? (modelsReady == true ? 1 : 0))
        let (stream, events) = AsyncStream<ListenEvent>.makeStream()
        self.events = events
        hearing = Task { [weak self] in
            for await event in stream {
                guard !Task.isCancelled else { return }
                self?.take(event)
            }
        }
        let before = starting
        starting = Task {
            await before?.value
            await open(source, target: target, notes: notes, events: events, speech: speech)
        }
    }

    func stop() {
        switch phase {
        case .off, .stopping:
            return
        case .preparing:
            starting?.cancel()
            if awaitingCall {
                phase = .stopping
            } else {
                finish()
            }
        case .stopFailed:
            finish()
        case .listening:
            phase = .stopping
            if let session {
                Task { await session.stop() }
            }
        }
    }

    func follow(_ id: String?) {
        if let call, call.call != id {
            if phase == .stopping, session == nil {
                self.call = nil
                unsent.removeAll()
                phase = .off
            } else {
                drop()
            }
        }
        recordingOnHost = id != nil
    }

    func drop() {
        awaitingCall = false
        call = nil
        target = nil
        unsent.removeAll()
        if phase == .stopping, session == nil {
            finish()
        } else {
            stop()
        }
        audioIssue = nil
        problem = nil
    }

    func end(within limit: Duration) async {
        stop()
        let deadline = ContinuousClock.now + limit
        while phase != .off, ContinuousClock.now < deadline {
            try? await Task.sleep(for: .milliseconds(50))
        }
    }

    private func open(_ source: ListenSource, target: MeetingTarget?, notes: Bool, events: AsyncStream<ListenEvent>.Continuation, speech: UInt64?) async {
        do {
            try Task.checkCancellation()
            MessageReader.shared.stop()
            await TalkMicrophone.releaseCurrent()
            try Task.checkCancellation()
            try await ListenSession.allowMicrophone()
            let chosen = language
            let locale = Locale.Language(identifier: chosen)
            var loaded: ListenModels?
            if speech == nil, let cached = cachedModels, cached.language == chosen {
                loaded = cached.models
            }
            cachedModels = nil
            if speech == nil, loaded == nil, let active = download {
                if active.language == chosen {
                    loaded = try await active.task.value
                } else {
                    _ = await active.task.result
                }
            }
            try Task.checkCancellation()
            let models: ListenModels? = if speech != nil {
                nil
            } else if let loaded {
                loaded
            } else {
                try await ListenModels.load(in: folder, language: locale) { [weak self] share in
                    Task { @MainActor in
                        if case .preparing = self?.phase {
                            self?.phase = .preparing(share)
                        }
                    }
                }
            }
            try Task.checkCancellation()
            let name = switch source.kind {
            case .everything: String(localized: "the sound of this Mac")
            case .room: String(localized: "this room")
            case .app: source.name
            }
            awaitingCall = true
            let result = await Task { [commands] in
                try await commands.startMeeting(name, target: target, notes: notes, room: source.kind == .room)
            }.result
            guard awaitingCall else { return }
            awaitingCall = false
            guard !Task.isCancelled else {
                call = try? result.get()
                finish()
                return
            }
            let active = try result.get()
            call = active
            let session: ListenSession
            if let speech {
                session = try await streaming(source, call: active.call, revision: speech, events: events)
            } else if let models {
                session = try await ListenSession.start(source, language: locale, models: models) { events.yield($0) }
            } else {
                throw RuntimeError.unavailable
            }
            guard !Task.isCancelled else {
                await session.stop()
                return
            }
            self.session = session
            since = Date()
            phase = .listening
            started?(target)
        } catch {
            guard !Task.isCancelled else { return }
            report(error)
            finish()
        }
    }

    private func streaming(_ source: ListenSource, call: String, revision: UInt64, events: AsyncStream<ListenEvent>.Continuation) async throws -> ListenSession {
        func make(_ side: ListenSide) throws -> SpeechStream {
            let stream = try SpeechStream(revision: revision, source: [
                "kind": .string("meeting"), "call": .string(call), "side": .string(side.rawValue),
                "languages": SpeechStream.languages,
            ])
            stream.onClose = { error in
                if let error { events.yield(.ended(error)) }
            }
            return stream
        }
        let others = try make(.others)
        let you = try source.kind == .room ? nil : make(.you)
        do {
            try await others.open()
            try await you?.open()
            try Task.checkCancellation()
            return try ListenSession.stream(source, others: SonioxSide(stream: others), you: you.map { SonioxSide(stream: $0) }) {
                events.yield($0)
            }
        } catch {
            others.cancel()
            you?.cancel()
            throw error
        }
    }

    private func report(_ error: any Error) {
        switch error as? ListenFailure {
        case .microphoneDenied:
            audioIssue = .microphone
        case let .noSound(status) where source?.kind != .room:
            audioIssue = status == kAudioDevicePermissionsError ? .systemAudio : .noCallAudio
        default:
            let message = Self.message(error)
            problem = message
            failed?(message)
            return
        }
        problem = audioIssue?.message
    }

    private func take(_ event: ListenEvent) {
        switch event {
        case let .heard(side, words, until):
            guard let call else { return }
            unsent.append((side, words, until))
            do {
                try sendWords(to: call.call)
            } catch RuntimeError.rejected(Int32(KODOSI_FFI_BUSY)) {
                // These words go with the next ones, or when the recording ends.
            } catch {
                stop()
            }
        case let .level(side, level):
            levels[side] = level
            if side == .others, level > 0, audioIssue == .quiet {
                audioIssue = nil
            }
        case let .silent(side):
            if side == .others, source?.kind != .room, audioIssue == nil {
                audioIssue = .quiet
            }
        case let .ended(error?):
            report(error)
            stop()
        case .ended(nil):
            finish()
        }
    }

    private func sendWords(to id: String) throws {
        while let batch = unsent.first {
            try commands.hear(call: id, side: batch.side, words: batch.words, until: batch.until)
            unsent.removeFirst()
        }
    }

    private func downloaded(_ share: Double, for chosen: String) {
        guard download?.language == chosen else { return }
        downloading = share
        if case .preparing = phase {
            phase = .preparing(share)
        }
    }

    private func finish() {
        session = nil
        cachedModels = nil
        events?.finish()
        events = nil
        hearing?.cancel()
        hearing = nil
        since = nil
        levels = [:]
        if audioIssue == .quiet { audioIssue = nil }
        guard let id = call?.call else {
            phase = .off
            return
        }
        phase = .stopping
        Task { [weak self] in
            let delays = [0, 60, 180, 500]
            for delay in delays {
                if delay > 0 { try? await Task.sleep(for: .milliseconds(delay)) }
                guard let self, call?.call == id else { return }
                do {
                    try sendWords(to: id)
                    try await commands.stopMeeting(id, incomplete: usingSoniox && problem != nil)
                    if call?.call == id { follow(nil) }
                    return
                } catch {
                    guard call?.call == id else { return }
                    if error as? RuntimeError == .rejected(Int32(KODOSI_FFI_BUSY)), delay != delays.last { continue }
                    phase = .stopFailed(error.localizedDescription)
                    failed?(error.localizedDescription)
                    return
                }
            }
        }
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
            String(localized: "Couldn't start audio capture.")
        case nil:
            error.localizedDescription
        }
    }
}

private actor SonioxSide: Recognizer {
    private let stream: SpeechStream
    private var next = ContinuousClock.now

    init(stream: SpeechStream) {
        self.stream = stream
    }

    func hear(_ samples: [Float]) async throws -> Recognized {
        // Catch up after a delayed tap at most twice as fast as real time.
        let now = ContinuousClock.now
        if next > now + .milliseconds(500) {
            try await Task.sleep(until: next - .milliseconds(500))
        }
        next = max(now, next) + .seconds(Double(samples.count) / (2 * 16000))
        let pcm = samples.map { Int16(clamping: Int(max(-1, min(1, $0)) * 32767)) }
        try pcm.withUnsafeBytes { try stream.audio(Data($0)) }
        // The recording runtime applies final words directly on the same call clock.
        return Recognized()
    }

    func finish() async throws -> Recognized {
        try await stream.finish()
        return Recognized()
    }
}
