import Foundation
import Observation

public enum CanvasNews: Equatable, Sendable {
    case shown(CanvasShown)
    case changed(CanvasShown)

    public var shown: CanvasShown {
        switch self {
        case let .shown(shown), let .changed(shown): shown
        }
    }
}

@MainActor
@Observable
public final class CanvasStore {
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

    private struct Stored: Hashable {
        let session: String
        let key: String
        let revision: UInt64
    }

    private struct Reading {
        let task: Task<(UInt64, Data), any Error>
        var readers = 1
    }

    private struct Answer: Decodable {
        let answer: String
        let key: String?
        let revision: UInt64?
        let offset: UInt64?
        let total: UInt64?
        let data: String?
    }

    private static let mostStoredBytes = 64 * 1024 * 1024

    private let commands: CommandSink
    private let videoPipes: VideoPipes
    private var marks: [String: [String: UInt64]] = [:]
    private var firstSeen: [String: UInt64] = [:]
    public private(set) var picks: [String: String] = [:]
    public private(set) var shelves: Set<String> = []
    private var lastFiles: [String: String] = [:]
    public private(set) var reads: [String: Double] = [:]
    private var opening: [String: CanvasSection] = [:]
    private var closed: [String: [CanvasSection: UInt64]] = [:]
    private var opened: [String: UInt64] = [:]
    private var noticed: [String: UInt64] = [:]
    private var shut: Set<String> = []
    private let started: UInt64
    @ObservationIgnored private var stored: [Stored: Data] = [:]
    @ObservationIgnored private var storedOrder: [Stored] = []
    @ObservationIgnored private var reading: [Stored: Reading] = [:]
    @ObservationIgnored private var feeds: [String: BrowserFeed] = [:]
    @ObservationIgnored private var screens: [String: ScreenFeed] = [:]
    private var desktops: [String: DesktopControl] = [:]
    @ObservationIgnored private var seen: [String: FeedState] = [:]
    @ObservationIgnored private var chats: [String: SessionChat] = [:]
    @ObservationIgnored private let documents = NSHashTable<DocumentLink>.weakObjects()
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

    public init(commands: CommandSink, videoPipes: VideoPipes = VideoPipes(),
                started: UInt64 = UInt64(Date.now.timeIntervalSince1970 * 1000))
    {
        self.commands = commands
        self.videoPipes = videoPipes
        self.started = started
        #if os(iOS)
            hot = Self.heated
            heat = NotificationCenter.default.addObserver(
                forName: ProcessInfo.thermalStateDidChangeNotification, object: nil, queue: .main,
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.hot = Self.heated }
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
        private static var heated: Bool {
            [.serious, .critical].contains(ProcessInfo.processInfo.thermalState)
        }
    #endif

    private func releaseCachedContent() {
        stored.removeAll()
        storedOrder.removeAll()
        for chat in chats.values {
            chat.releaseIdleHistory()
        }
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

    func browser(of session: String) -> DocumentLink {
        video(CanvasShown.browserKey, of: session)
    }

    func screen(of session: String, window: Bool = false) -> DocumentLink {
        video(window ? "desktop-window" : CanvasShown.screenKey, of: session)
    }

    private func video(_ key: String, of session: String) -> DocumentLink {
        let link = DocumentLink(commands: commands, session: session, key: key, videoPipes: videoPipes)
        documents.add(link)
        return link
    }

    func chatLink(of session: String) -> DocumentLink {
        let link = DocumentLink(commands: commands, session: session, key: Self.chatKey)
        documents.add(link)
        return link
    }

    private static let chatKey = "chat"

    public func chat(_ session: String) -> SessionChat {
        if let chat = chats[session] {
            return chat
        }
        let chat = SessionChat(store: self, session: session)
        chats[session] = chat
        return chat
    }

    public func document(_ item: CanvasItem, in session: String) -> DocumentLink {
        let link = DocumentLink(commands: commands, session: session, key: item.key)
        documents.add(link)
        return link
    }

    public func receive(_ event: RuntimeEvent) {
        for link in documents.allObjects {
            link.receive(event)
        }
    }

    public func renewPipes() {
        for link in documents.allObjects {
            link.renewAfterLoss()
        }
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
        for session in sessions where firstSeen[session.id] == nil {
            firstSeen[session.id] = session.canvas?.newest?.changed ?? 0
        }
        for session in sessions where opened[session.id] == nil {
            if session.kind == .remote {
                guard session.isConnected || session.canvas != nil else { continue }
                opened[session.id] = session.canvas?.open?.at ?? 0
                noticed[session.id] = session.canvas?.change?.at ?? 0
            } else {
                opened[session.id] = started
                noticed[session.id] = started
            }
        }
        drop(\.firstSeen, except: ids)
        drop(\.opened, except: ids)
        drop(\.noticed, except: ids)
        drop(\.marks, except: ids)
        for session in sessions {
            if let section = opening[session.id], session.canvas?.sections.contains(section) == true {
                opening[session.id] = nil
                place(section, in: session)
                use(session)
            }
            if let pick = picks[session.id], session.canvas?.shown(pick) == nil {
                picks[session.id] = nil
            }
        }
        drop(\.opening, except: ids)
        drop(\.closed, except: ids)
        drop(\.picks, except: ids)
        drop(\.lastFiles, except: ids)
        if !shut.isSubset(of: ids) {
            shut.formIntersection(ids)
        }
        if !shelves.isSubset(of: ids) {
            shelves.formIntersection(ids)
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
        for id in chats.keys where !ids.contains(id) {
            chats[id] = nil
        }
        for key in stored.keys where !ids.contains(key.session) {
            forget(key)
        }
    }

    private func drop(_ map: ReferenceWritableKeyPath<CanvasStore, [String: some Any]>, except ids: Set<String>) {
        if self[keyPath: map].keys.contains(where: { !ids.contains($0) }) {
            self[keyPath: map] = self[keyPath: map].filter { ids.contains($0.key) }
        }
    }

    public func isNew(_ shown: CanvasShown, in session: String) -> Bool {
        shown.changed > (marks[session]?[shown.key] ?? firstSeen[session] ?? 0)
    }

    public func hasNews(_ session: RuntimeSession) -> Bool {
        session.canvas?.shown.contains { isNew($0, in: session.id) } ?? false
    }

    public func saw(_ shown: CanvasShown, in session: String) {
        if picks[session] == nil {
            picks[session] = shown.key
        }
        guard isNew(shown, in: session) else { return }
        marks[session, default: [:]][shown.key] = shown.changed
    }

    public func current(_ session: RuntimeSession) -> CanvasShown? {
        guard let canvas = session.canvas, !watchingWindow(session) else { return nil }
        let open = sections(session)
        if let pick = picks[session.id].flatMap(canvas.shown), open.contains(pick.section) {
            return pick
        }
        return canvas.shown.filter { open.contains($0.section) }.max { $0.changed < $1.changed }
    }

    public func sections(_ session: RuntimeSession) -> [CanvasSection] {
        guard let canvas = session.canvas else { return [] }
        return canvas.sections.filter { section in
            closed[session.id]?[section].map { (canvas.changed(of: section) ?? 0) > $0 } ?? true
        }
    }

    public func showsSomething(_ session: RuntimeSession) -> Bool {
        watchingWindow(session) || !sections(session).isEmpty
    }

    public func watchingWindow(_ session: RuntimeSession) -> Bool {
        session.hasDesktopRun && desktop(session).watching
    }

    public func closedSections(_ session: RuntimeSession) -> [CanvasSection] {
        let open = sections(session)
        return [CanvasSection.files, .browser, .screen].filter { section in
            guard !open.contains(section) else { return false }
            return switch section {
            case .files: session.canvas?.sections.contains(.files) == true
            case .browser: true
            case .screen: session.canvas?.screen != nil || session.showsScreen == true
            }
        }
    }

    public func close(_ section: CanvasSection, in session: RuntimeSession) {
        guard let canvas = session.canvas else { return }
        settle(session)
        closed[session.id, default: [:]][section] = canvas.changed(of: section) ?? 0
        if picks[session.id].flatMap(canvas.shown)?.section == section {
            picks[session.id] = nil
        }
        if section == .files {
            shelves.remove(session.id)
        }
    }

    public func open(_ session: RuntimeSession, at section: CanvasSection? = nil) {
        shut.remove(session.id)
        if let section {
            place(section, in: session)
        } else if !showsSomething(session), let newest = session.canvas?.newest {
            place(newest.section, in: session)
        }
        use(session)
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

    public func news(_ session: RuntimeSession) -> [CanvasNews] {
        guard let canvas = session.canvas, !watchingWindow(session) else { return [] }
        var news: [(at: UInt64, news: CanvasNews)] = []
        if let open = canvas.open, open.at > opened[session.id] ?? started {
            opened[session.id] = open.at
            if let shown = canvas.shown(open.key) {
                shut.remove(session.id)
                news.append((open.at, .shown(shown)))
            }
        }
        if let change = canvas.change, change.at > noticed[session.id] ?? started {
            noticed[session.id] = change.at
            if let shown = canvas.shown(change.key) {
                news.append((change.at, .changed(shown)))
            }
        }
        return news.sorted { $0.at < $1.at }.map(\.news)
    }

    public func reveal(_ shown: CanvasShown, in session: RuntimeSession) {
        settle(session)
        shut.remove(session.id)
        closed[session.id]?[shown.section] = nil
        pick(shown.key, in: session.id)
    }

    public func closeCanvas(_ session: String) {
        stopWatching(session)
        shut.insert(session)
    }

    public func stopWatching(_ session: String) {
        desktops[session]?.hide()
    }

    public func isShut(_ session: String) -> Bool {
        shut.contains(session)
    }

    private func settle(_ session: RuntimeSession) {
        if let at = session.canvas?.open?.at {
            opened[session.id] = max(opened[session.id] ?? started, at)
        }
        if let at = session.canvas?.change?.at {
            noticed[session.id] = max(noticed[session.id] ?? started, at)
        }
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

    public func pick(_ key: String?, in session: String) {
        desktops[session]?.hide()
        picks[session] = key
        if let key, key != CanvasShown.browserKey, key != CanvasShown.screenKey {
            lastFiles[session] = key
            shelves.remove(session)
        }
    }

    public func show(_ section: CanvasSection, in session: RuntimeSession) {
        place(section, in: session)
        use(session)
    }

    private func place(_ section: CanvasSection, in session: RuntimeSession) {
        desktops[session.id]?.hide()
        settle(session)
        shut.remove(session.id)
        closed[session.id]?[section] = nil
        switch section {
        case .browser:
            pick(CanvasShown.browserKey, in: session.id)
        case .screen:
            pick(CanvasShown.screenKey, in: session.id)
        case .files:
            let canvas = session.canvas
            picks[session.id] = lastFiles[session.id].flatMap { canvas?.shown($0) == nil ? nil : $0 }
                ?? canvas?.items.max { $0.changed < $1.changed }?.key
        }
    }

    public func showsShelf(_ session: String) -> Bool {
        shelves.contains(session)
    }

    public func showShelf(_ shown: Bool, in session: String) {
        if shown {
            shelves.insert(session)
        } else {
            shelves.remove(session)
        }
    }

    public func stored(_ item: CanvasItem, in session: String) -> Data? {
        stored[Stored(session: session, key: item.key, revision: item.revision)]
    }

    public func read(_ key: String, in session: String) -> Double? {
        reads[Self.place(session, key)]
    }

    private static func place(_ session: String, _ key: String) -> String {
        session + "\u{1F}" + key
    }

    public func content(of item: CanvasItem, in session: String) async throws -> (revision: UInt64, data: Data) {
        try Task.checkCancellation()
        let key = Stored(session: session, key: item.key, revision: item.revision)
        if let data = stored[key] {
            storedOrder.removeAll { $0 == key }
            storedOrder.append(key)
            return (item.revision, data)
        }
        let task: Task<(UInt64, Data), any Error>
        if let current = reading[key], !current.task.isCancelled {
            task = current.task
            reading[key]?.readers += 1
        } else {
            task = Task {
                let (revision, data) = try await read(item, in: session)
                store(Stored(session: session, key: item.key, revision: revision), data)
                return (revision, data)
            }
            reading[key] = Reading(task: task)
        }
        defer {
            if reading[key]?.task == task {
                reading[key] = nil
                reads[Self.place(session, item.key)] = nil
            }
        }
        return try await withTaskCancellationHandler {
            let result = try await task.value
            try Task.checkCancellation()
            return result
        } onCancel: {
            Task { @MainActor in
                guard self.reading[key]?.task == task else { return }
                self.reading[key]?.readers -= 1
                if self.reading[key]?.readers == 0 { task.cancel() }
            }
        }
    }

    public func browserStatus() async throws -> BrowserStatus {
        let event = try await commands.request("browser.status", [:])
        return try BrowserStatus(sources: event.value("sources"), sites: event.value("sites"), engine: event.string("engine"),
                                 getting: try? event.value("getting", as: Int.self),
                                 formPredictions: event.value("formPredictions"), crossSiteCookies: event.value("crossSiteCookies"),
                                 adblock: event.value("adblock"), excludedHosts: event.value("excludedHosts"))
    }

    public func setBrowserPrivacy(formPredictions: Bool, crossSiteCookies: Bool, adblock: Bool, excludedHosts: [String]) async throws {
        _ = try await commands.request("browser.set", ["formPredictions": .bool(formPredictions),
                                                       "crossSiteCookies": .bool(crossSiteCookies),
                                                       "adblock": .bool(adblock),
                                                       "excludedHosts": .array(excludedHosts.map(JSONValue.string))])
    }

    public func getBrowser() async throws {
        _ = try await commands.request("browser.get", [:])
    }

    public enum SignInScope: Sendable {
        case site(String)
        case all
    }

    public func copySignIns(from source: String, scope: SignInScope) async throws -> Int {
        let selection: JSONValue = switch scope {
        case let .site(domain): .object(["site": .string(domain)])
        case .all: .string("all")
        }
        return try await commands.request("browser.copy", ["name": .string(source), "scope": selection]).value("sites")
    }

    public func removeCopiedSignIns() async throws -> Int {
        try await commands.request("browser.forget", [:]).value("sites")
    }

    public func removeBrowsingData() async throws {
        _ = try await commands.request("browser.clear", [:])
    }

    public func isOpening(_ session: String) -> Bool {
        opening[session] != nil
    }

    public func openBrowser(of session: RuntimeSession) async throws {
        guard session.canvas?.browser == nil else {
            show(.browser, in: session)
            return
        }
        try await open(.browser, of: session) {
            try await self.act(.wake, in: session.id)
        }
    }

    public func openScreen(of session: RuntimeSession) async throws {
        guard session.canvas?.screen == nil else {
            show(.screen, in: session)
            return
        }
        try await open(.screen, of: session) {
            _ = try await self.ask(session.id, .object(["type": .string("showScreen")]))
        }
    }

    private func open(_ section: CanvasSection, of session: RuntimeSession, by asking: () async throws -> Void) async throws {
        desktops[session.id]?.hide()
        shut.remove(session.id)
        closed[session.id]?[section] = nil
        opening[session.id] = section
        do {
            try await asking()
        } catch {
            opening[session.id] = nil
            throw error
        }
    }

    func shareScreen() async throws -> ScreenSharing {
        try await commands.shareScreen(true)
    }

    func screenSharing() async throws -> ScreenSharing {
        try await commands.screenSharing()
    }

    public func act(_ act: BrowserAct, in session: String) async throws {
        _ = try await ask(session, .object(["type": .string("act"), "action": act.json]))
    }

    public func attach(_ file: URL, in session: String) async throws {
        try await pick(upload(file, to: session), in: session)
    }

    func upload(_ file: URL, to session: String, page: Bool = false) async throws -> String? {
        #if os(iOS)
            let given = try await FileCopy.make(of: file)
            defer { FileCopy.remove([given]) }
        #else
            let given = file
        #endif
        if !page {
            closed[session]?[.files] = nil
        }
        let event = try await commands.request("canvas.attach", [
            "sessionId": .string(session), "path": .string(given.path), "page": .bool(page),
        ])
        return try event.value("answer", as: Answer.self).key
    }

    public func remove(_ keys: [String], in session: String) async throws {
        _ = try await ask(session, .object(["type": .string("remove"), "keys": .array(keys.map(JSONValue.string))]))
    }

    public func removeAll(in session: String) async throws {
        try await remove([], in: session)
    }

    public func trash(_ item: CanvasItem, in session: String) async throws {
        _ = try await ask(session, .object(["type": .string("trash"), "key": .string(item.key)]))
    }

    private func ask(_ session: String, _ request: JSONValue) async throws -> Answer {
        let event = try await commands.request("canvas.request", ["sessionId": .string(session), "request": request])
        return try event.value("answer", as: Answer.self)
    }

    private func read(_ item: CanvasItem, in session: String) async throws -> (UInt64, Data) {
        let place = Self.place(session, item.key)
        var revision = item.revision
        var data = Data()
        var total: UInt64?
        for _ in 0 ..< 4 {
            while total.map({ UInt64(data.count) < $0 }) ?? true {
                let offset = UInt64(data.count)
                let answer = try await ask(session, .object([
                    "type": .string("read"), "key": .string(item.key), "revision": .uint(revision), "offset": .uint(offset),
                ]))
                try Task.checkCancellation()
                if answer.answer == "stale", let newer = answer.revision {
                    revision = newer
                    data = Data()
                    total = nil
                    break
                }
                guard answer.answer == "part", answer.key == item.key, answer.revision == revision,
                      answer.offset == offset, let size = answer.total, total == nil || total == size,
                      let encoded = answer.data, let part = Data(base64Encoded: encoded),
                      offset + UInt64(part.count) <= size, !part.isEmpty || size == offset
                else { throw CanvasError.unreadable }
                data.append(part)
                total = size
                reads[place] = size > 0 ? Double(data.count) / Double(size) : 1
            }
            if let total, UInt64(data.count) == total {
                return (revision, data)
            }
        }
        throw CanvasError.unreadable
    }

    private func store(_ key: Stored, _ data: Data) {
        forget(key)
        stored[key] = data
        storedOrder.append(key)
        var bytes = stored.values.reduce(0) { $0 + $1.count }
        while bytes > Self.mostStoredBytes, storedOrder.count > 1 {
            let oldest = storedOrder.removeFirst()
            bytes -= stored.removeValue(forKey: oldest)?.count ?? 0
        }
    }

    private func forget(_ key: Stored) {
        stored[key] = nil
        storedOrder.removeAll { $0 == key }
    }
}
