import Foundation
import KodosiKit
import Observation

@MainActor
@Observable
public final class CanvasStore {
    /// What the runtime's canvas view says to draw for one session.
    private struct Drawn: Decodable, Equatable {
        let current: String?
        let new: [String]
        let emptyFiles: Bool
        let shelf: Bool
        let opening: Bool
    }

    private struct Step: Decodable {
        let drawn: Drawn
        let revealed: Bool
        let arrived: String?
        let marks: Bool
    }

    struct Observed: Equatable {
        let canvas: Canvas?
        let connected: Bool
        #if os(macOS)
            var code = false
        #endif

        var held: JSONValue? {
            #if os(macOS)
                if code {
                    var state = canvas?.held ?? [:]
                    state["code"] = .uint(canvas?.code?.at ?? 0)
                    return state
                }
            #endif
            return canvas?.held
        }
    }

    struct FeedState {
        let offline: Bool
        let browser: CanvasBrowser.State?
        let problem: String?
        let screen: Bool?

        init(_ session: RuntimeSession) {
            offline = session.hostOffline
            browser = session.canvas?.browser?.state
            problem = session.canvas?.browser?.problem
            screen = session.canvas?.screen?.shared
        }
    }

    @ObservationIgnored public let commands: CommandSink
    let links: PipeLinks
    public let files: CanvasFiles
    private var drawn: [String: Drawn] = [:]
    @ObservationIgnored private var views: [String: RuleState<Step>] = [:]
    @ObservationIgnored private var observed: [String: Observed] = [:]
    #if os(macOS)
        public var codeEnabled = false {
            didSet {
                if !codeEnabled { codeSessions.removeAll() }
            }
        }

        /// Whether a jump in Code asks the language's server on the session computer.
        public var codeServers = true
        @ObservationIgnored var codeSessions: [String: CanvasCodeSession] = [:]
    #endif
    private let started: UInt64
    @ObservationIgnored private var feeds: [String: BrowserFeed] = [:]
    @ObservationIgnored private var screens: [String: ScreenFeed] = [:]
    private var desktops: [String: DesktopControl] = [:]
    @ObservationIgnored private var seen: [String: FeedState] = [:]
    @ObservationIgnored var hot = false {
        didSet {
            guard hot != oldValue else { return }
            for feed in feeds.values {
                feed.sendSize()
            }
            for screen in screens.values {
                screen.sendSize()
            }
            for desktop in desktops.values where desktop.watching {
                desktop.feed.sendSize()
            }
        }
    }

    #if os(iOS)
        @ObservationIgnored private var heat: any NSObjectProtocol?
    #endif
    @ObservationIgnored private let pressure = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)

    public init(commands: CommandSink, links: PipeLinks? = nil,
                started: UInt64 = UInt64(Date.now.timeIntervalSince1970 * 1000))
    {
        self.commands = commands
        self.links = links ?? PipeLinks(commands: commands)
        files = CanvasFiles(commands: commands)
        self.started = started
        #if os(iOS)
            followHeat()
            heat = NotificationCenter.default.addObserver(
                forName: ProcessInfo.thermalStateDidChangeNotification, object: nil, queue: .main,
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.followHeat() }
            }
        #endif
        pressure.setEventHandler { [weak self] in
            MainActor.assumeIsolated { self?.releaseCachedContent() }
        }
        pressure.resume()
    }

    isolated deinit {
        pressure.cancel()
        #if os(iOS)
            if let heat {
                NotificationCenter.default.removeObserver(heat)
            }
        #endif
    }

    #if os(iOS)
        /// A hot phone gets smaller pictures until it is cool again, so that they do not change back and forth.
        private func followHeat() {
            let state = ProcessInfo.processInfo.thermalState
            hot = [.serious, .critical].contains(state) || (hot && state == .fair)
        }
    #endif

    private func releaseCachedContent() {
        files.release()
        for feed in feeds.values {
            feed.still = nil
        }
        for screen in screens.values {
            screen.still = nil
        }
        for desktop in desktops.values {
            desktop.feed.still = nil
        }
    }

    func browser(of session: String) -> PipeLink {
        links.link(to: CanvasShown.browserKey, of: session, video: true)
    }

    func screen(of session: String, window: Bool = false) -> PipeLink {
        links.link(to: window ? "desktop-window" : CanvasShown.screenKey, of: session, video: true)
    }

    public func document(_ item: CanvasItem, in session: String) -> PipeLink {
        links.link(to: item.key, of: session)
    }

    public func observe(_ sessions: [RuntimeSession]) {
        seen = Dictionary(sessions.lazy.map { ($0.id, FeedState($0)) }) { _, last in last }
        let ids = Set(seen.keys)
        for id in desktops.keys where !ids.contains(id) {
            desktops.removeValue(forKey: id)?.retire()
        }
        for session in sessions {
            guard let control = desktops[session.id] else { continue }
            if !session.isOwner || !session.isConnected || session.incarnationId != control.incarnation {
                desktops.removeValue(forKey: session.id)?.retire()
            } else {
                control.observe(session)
            }
        }
        for session in sessions {
            #if os(macOS)
                let now = Observed(canvas: session.canvas, connected: session.isConnected, code: offersCode(session))
                if let code = codeSessions[session.id] {
                    let next = code.continuing(session, account: commands.account)
                    if next !== code { codeSessions[session.id] = next }
                }
            #else
                let now = Observed(canvas: session.canvas, connected: session.isConnected)
            #endif
            guard observed[session.id] != now else { continue }
            observed[session.id] = now
            let waited = isOpening(session.id)
            step(session.id, ["type": "observe", "connected": .bool(now.connected), "canvas": now.held,
                              "started": session.kind == .remote ? nil : .uint(started)])
            if waited, !isOpening(session.id) {
                use(session)
            }
        }
        if observed.keys.contains(where: { !ids.contains($0) }) {
            #if os(macOS)
                codeSessions = codeSessions.filter { ids.contains($0.key) }
            #endif
            observed = observed.filter { ids.contains($0.key) }
            views = views.filter { ids.contains($0.key) }
            drawn = drawn.filter { ids.contains($0.key) }
        }
        for (id, feed) in feeds {
            if let state = seen[id], state.browser != nil {
                feed.see(state)
            } else {
                feeds[id] = nil
            }
        }
        for (id, screen) in screens {
            if let state = seen[id], state.screen != nil {
                screen.see(state)
            } else {
                screen.endShare()
                screens[id] = nil
            }
        }
        files.observe(observed)
    }

    /// The runtime's rule for a canvas view (`runtime/src/canvas/view.rs`).
    @ObservationIgnored public var viewStep = runtimeRule(kodosi_canvas_step)

    /// Takes one action on a session's canvas view and keeps what the rule says to draw.
    @discardableResult
    private func step(_ session: String, _ action: JSONValue) -> Step? {
        guard let step = views[session, default: RuleState("view")].take(action, by: viewStep) else { return nil }
        if drawn[session] != step.drawn {
            drawn[session] = step.drawn
        }
        return step
    }

    public func isNew(_ shown: CanvasShown, in session: String) -> Bool {
        drawn[session]?.new.contains(shown.key) == true
    }

    public func hasNews(_ session: RuntimeSession) -> Bool {
        drawn[session.id]?.new.isEmpty == false
    }

    public func saw(_ shown: CanvasShown, in session: String) {
        step(session, ["type": "saw", "key": .string(shown.key)])
    }

    public func current(_ session: RuntimeSession) -> CanvasShown? {
        guard !watchingWindow(session), let key = drawn[session.id]?.current else { return nil }
        #if os(macOS)
            if key == CanvasShown.codeKey, offersCode(session) { return .code }
        #endif
        return session.canvas?.shown(key)
    }

    public func showsSomething(_ session: RuntimeSession) -> Bool {
        #if os(macOS)
            if hasCode(session) { return true }
        #endif
        return watchingWindow(session) || showsEmptyFiles(session.id) || session.canvas?.sections.isEmpty == false
    }

    public func watchingWindow(_ session: RuntimeSession) -> Bool {
        session.window != nil && desktop(session).watching
    }

    public func open(_ session: RuntimeSession, at section: CanvasSection? = nil) {
        if let section {
            show(section, in: session)
        } else {
            step(session.id, ["type": "open"])
            use(session)
        }
    }

    public func open(_ shown: CanvasShown, in session: RuntimeSession) {
        reveal(shown, in: session)
        use(session)
    }

    public func use(_ session: RuntimeSession) {
        switch current(session) {
        case .browser:
            feed(session.id).open()
        case .screen where session.kind == .remote:
            screenFeed(session.id).open()
        default:
            break
        }
    }

    /// Takes what the host announced since the last time. `open` says the canvas is on screen and
    /// `opens` that this app opens it by itself. `revealed` asks the app to show the canvas;
    /// `arrived` is left for the person to open.
    public func follow(_ session: RuntimeSession, open: Bool, opens: Bool) -> (revealed: Bool, arrived: CanvasShown?) {
        guard let canvas = session.canvas, !watchingWindow(session),
              let step = step(session.id, ["type": "follow", "open": .bool(open), "opens": .bool(opens)])
        else { return (false, nil) }
        #if os(macOS)
            if step.arrived == CanvasShown.codeKey, offersCode(session) { return (step.revealed, .code) }
        #endif
        return (step.revealed, step.arrived.flatMap(canvas.shown))
    }

    public func reveal(_ shown: CanvasShown, in session: RuntimeSession) {
        stopWatching(session.id)
        step(session.id, ["type": "reveal", "key": .string(shown.key)])
    }

    public func closeCanvas(_ session: String) {
        stopWatching(session)
        step(session, ["type": "shut"])
    }

    public func stopWatching(_ session: String) {
        desktops[session]?.hide()
    }

    public func feed(_ session: String) -> BrowserFeed {
        if let feed = feeds[session] {
            return feed
        }
        let feed = BrowserFeed(store: self, session: session)
        seen[session].map(feed.see)
        feeds[session] = feed
        return feed
    }

    public func screenFeed(_ session: String) -> ScreenFeed {
        if let feed = screens[session] {
            return feed
        }
        let feed = ScreenFeed(store: self, session: session)
        seen[session].map(feed.see)
        screens[session] = feed
        return feed
    }

    public var usingMicrophone: Bool {
        desktops.values.contains(where: \.usingMicrophone)
    }

    public func desktop(_ session: RuntimeSession) -> DesktopControl {
        if let desktop = desktops[session.id], desktop.incarnation == session.incarnationId {
            return desktop
        }
        desktops[session.id]?.retire()
        let desktop = DesktopControl(session: session, store: self, commands: commands)
        desktops[session.id] = desktop
        desktop.observe(session)
        return desktop
    }

    public func pick(_ key: String, in session: String) {
        stopWatching(session)
        step(session, ["type": "pick", "key": .string(key)])
    }

    public func show(_ section: CanvasSection, in session: RuntimeSession) {
        stopWatching(session.id)
        step(session.id, ["type": "show", "kind": .string(section.rawValue)])
        use(session)
    }

    public func showsEmptyFiles(_ session: String) -> Bool {
        drawn[session]?.emptyFiles == true
    }

    public func showsShelf(_ session: String) -> Bool {
        drawn[session]?.shelf == true
    }

    public func showShelf(_ shown: Bool, in session: String) {
        step(session, ["type": "shelf", "shown": .bool(shown)])
    }

    /// The person sees what the canvas shows, with its marks closed. Says whether they open by themselves now.
    public func look(at session: String, typing: Bool) -> Bool {
        step(session, ["type": "look", "typing": .bool(typing)])?.marks == true
    }

    /// The person put the marks on this thing away. `drawn` says that there are some, which the canvas may hear of later.
    public func putAwayMarks(on key: String, in session: String, drawn: Bool) {
        step(session, ["type": "putAway", "key": .string(key), "drawn": .bool(drawn)])
    }

    public func isOpening(_ session: String) -> Bool {
        drawn[session]?.opening == true
    }

    public func openBrowser(of session: RuntimeSession) async throws {
        guard session.canvas?.browser == nil else {
            show(.browser, in: session)
            return
        }
        #if os(macOS)
            feed(session.id).asksAddress = true
        #endif
        do {
            try await open(.browser, of: session) {
                try await self.act(.wake, in: session.id)
            }
        } catch {
            #if os(macOS)
                feed(session.id).asksAddress = false
            #endif
            throw error
        }
    }

    public func openScreen(of session: RuntimeSession) async throws {
        guard session.canvas?.screen == nil else {
            show(.screen, in: session)
            return
        }
        try await open(.screen, of: session) {
            try await self.ask(session.id, ["type": "showScreen"])
        }
    }

    private func open(_ section: CanvasSection, of session: RuntimeSession, by asking: () async throws -> Void) async throws {
        stopWatching(session.id)
        step(session.id, ["type": "expect", "kind": .string(section.rawValue)])
        do {
            try await asking()
        } catch {
            step(session.id, ["type": "expect"])
            throw error
        }
    }

    public func act(_ act: BrowserAct, in session: String) async throws {
        try await ask(session, ["type": "act", "action": act.json])
    }

    public func attach(_ file: URL, in session: String) async throws {
        try await reveal(upload(file, to: session), in: session)
    }

    /// Puts a file of the session's computer on the canvas, as a link names it.
    public func show(file link: String, in session: String) async throws {
        try await reveal(commands.askCanvas(of: session, ["type": "show", "link": .string(link)]).key, in: session)
    }

    private func reveal(_ key: String?, in session: String) {
        guard let key else { return }
        stopWatching(session)
        step(session, ["type": "reveal", "key": .string(key)])
    }

    func upload(_ file: URL, to session: String, page: Bool = false) async throws -> String? {
        #if os(iOS)
            let given = try await FileCopy.make(of: file)
            defer { FileCopy.remove([given]) }
        #else
            let given = file
        #endif
        let event = try await commands.request("canvas.attach", [
            "sessionId": .string(session), "path": .string(given.path), "page": .bool(page),
        ])
        return try event.value("answer", as: CanvasAnswer.self).key
    }

    public func remove(_ keys: [String], in session: String) async throws {
        try await ask(session, ["type": "remove", "keys": .strings(keys)])
    }

    public func removeAll(in session: String) async throws {
        try await remove([], in: session)
    }

    public func trash(_ item: CanvasItem, in session: String) async throws {
        try await ask(session, ["type": "trash", "key": .string(item.key)])
    }

    private func ask(_ session: String, _ request: JSONValue) async throws {
        _ = try await commands.askCanvas(of: session, request)
    }
}
