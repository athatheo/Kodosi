import AppKit
import CoreAudio
import KodosiBridge
import KodosiDesign
import KodosiKit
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
    private(set) var problem: String?
    private(set) var source: CallListenSource?
    private(set) var since: Date?
    private(set) var levels: [CallListenSide: Double] = [:]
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
    @ObservationIgnored let driver: any CallListenDriver
    @ObservationIgnored private var session: any CallListenSessionHandle?
    @ObservationIgnored private(set) var call: Meeting?
    @ObservationIgnored private var starting: Task<Void, Never>?
    @ObservationIgnored private var awaitingCall = false
    @ObservationIgnored private var unsent: [(side: CallListenSide, words: [CallListenWord], until: Double)] = []
    @ObservationIgnored private var events: AsyncStream<CallListenEvent>.Continuation?
    @ObservationIgnored private var hearing: Task<Void, Never>?
    @ObservationIgnored private var sleeps: any NSObjectProtocol?
    @ObservationIgnored private var download: (language: String, task: Task<any Sendable, any Error>)?
    @ObservationIgnored private var cachedModels: (language: String, models: any Sendable)?
    @ObservationIgnored private let network = NWPathMonitor()
    @ObservationIgnored private var thrifty = false

    private static let notesKey = "listen.notes"
    private static let languageKey = "listen.language"

    init(commands: CommandSink, folder: URL, defaults: UserDefaults, driver: any CallListenDriver = NoopListenDriver()) {
        self.commands = commands
        self.folder = folder
        self.defaults = defaults
        self.driver = driver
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
        return ByteCountFormatter.string(fromByteCount: driver.modelSize(for: locale), countStyle: .file)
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
        let ready = await driver.modelsReady(in: folder, language: locale)
        guard !Task.isCancelled, chosen == language else { return }
        modelsReady = ready
        if ready {
            downloadError = nil
        }
        guard !ready, download == nil, phase == .off, !thrifty || retry,
              downloadError == nil || (retry && downloadError?.retryable == true) else { return }
        let driver = driver
        let task = Task<any Sendable, any Error> { [folder, weak self] in
            try await driver.loadModels(in: folder, language: locale) { share in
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
            if case .languageUnsupported = error as? CallListenFailure {
                downloadError = (Self.message(error), false)
            } else {
                downloadError = (String(localized: "Could not prepare the speech models."), true)
            }
            return
        }
        let done = await driver.modelsReady(in: folder, language: locale)
        if !Task.isCancelled, chosen == language {
            modelsReady = done
        }
    }

    func start(_ source: CallListenSource, target: MeetingTarget?, notes: Bool) {
        guard !busy, !recordingOnHost, downloadError?.retryable != false else { return }
        self.target = target
        self.source = source
        problem = nil
        audioIssue = nil
        levels = [:]
        phase = .preparing(downloading ?? (modelsReady == true ? 1 : 0))
        let (stream, events) = AsyncStream<CallListenEvent>.makeStream()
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
            await open(source, target: target, notes: notes, events: events)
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

    private func open(_ source: CallListenSource, target: MeetingTarget?, notes: Bool, events: AsyncStream<CallListenEvent>.Continuation) async {
        do {
            try Task.checkCancellation()
            MessageReader.shared.stop()
            await TalkMicrophone.releaseCurrent()
            try Task.checkCancellation()
            try await driver.allowMicrophone()
            let chosen = language
            let locale = Locale.Language(identifier: chosen)
            var loaded: any Sendable?
            if let cached = cachedModels, cached.language == chosen {
                loaded = cached.models
            }
            cachedModels = nil
            if loaded == nil, let active = download {
                if active.language == chosen {
                    loaded = try await active.task.value
                } else {
                    _ = await active.task.result
                }
            }
            try Task.checkCancellation()
            let models: any Sendable = if let loaded {
                loaded
            } else {
                try await driver.loadModels(in: folder, language: locale) { [weak self] share in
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
            // A cancelled request would leave its call on the runtime with nobody to end it.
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
            call = try result.get()
            let session = try await driver.start(source, language: locale, models: models) { events.yield($0) }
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

    private func report(_ error: any Error) {
        switch error as? CallListenFailure {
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

    private func take(_ event: CallListenEvent) {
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
                    try await commands.stopMeeting(id)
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
        switch error as? CallListenFailure {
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
