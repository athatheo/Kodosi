import CoreGraphics
import Foundation
import ImageIO
import Observation
import os

@MainActor
@Observable
public final class BrowserFeed {
    private static let settle = Duration.milliseconds(250)
    #if os(macOS)
        private static let hostsLayer = NSClassFromString("CALayerHost") != nil
    #else
        private static let hostsLayer = false
    #endif

    public private(set) var window = BrowserWindow()
    public private(set) var pointers: [BrowserWindow.Pointer] = []
    public private(set) var icons: [String: CGImage] = [:]
    public private(set) var picture = VideoPicture.waiting
    public private(set) var failure: String?
    public private(set) var problem: String?
    public private(set) var offline = false
    public var still: VideoStill?
    public private(set) var touches = 0
    private var framing = VideoZoom()
    public var dismissedHighlight: UInt64?
    private var downloadNotices: [BrowserWindow.Download]?
    @ObservationIgnored public var viewSize = CGSize.zero {
        didSet {
            if viewSize != oldValue {
                settleSize()
            }
        }
    }

    @ObservationIgnored public var viewScale: CGFloat = 1 {
        didSet {
            if viewScale != oldValue {
                settleSize()
            }
        }
    }

    @ObservationIgnored private weak var store: CanvasStore?
    @ObservationIgnored private let session: String
    private let channel = VideoChannel<BrowserMessage>()
    private var listener: BrowserSound?
    @ObservationIgnored private var nextListener: UInt32 = 0
    @ObservationIgnored private weak var surface: AnyObject?
    @ObservationIgnored private var surfaces = 0
    @ObservationIgnored private var sentSize: VideoSize?
    @ObservationIgnored private var settling: Task<Void, Never>?
    @ObservationIgnored private var holding = false
    @ObservationIgnored private var joined = false
    @ObservationIgnored private var opened = false
    @ObservationIgnored private var asleep = false
    @ObservationIgnored private var woken = false

    init(store: CanvasStore, session: String) {
        self.store = store
        self.session = session
    }

    public var showing: VideoShowing {
        if offline {
            return .away(.offline)
        }
        if failure != nil || problem != nil {
            return .failed
        }
        if picture == .live {
            return .live
        }
        return picture == .kept || still != nil ? .resting : .opening
    }

    public func watch(copied: (String) -> Void = { _ in }) async {
        guard let link = store?.browser(of: session), let heard = await channel.start(link) else { return }
        failure = nil
        defer {
            channel.stop()
            disconnect()
            opened = false
            if picture == .live {
                picture = .kept
            }
        }
        do {
            try await link.open()
        } catch {
            if !Task.isCancelled {
                failure = error.localizedDescription
            }
            return
        }
        for await item in heard {
            guard !Task.isCancelled else { return }
            switch item {
            case .news(.open):
                join()
            case .news(.closed):
                return
            default:
                take(item, copied: copied)
            }
        }
    }

    public var download: BrowserWindow.Download? {
        downloadNotices?.last
    }

    public func dismissDownload(_ download: BrowserWindow.Download) {
        downloadNotices?.removeAll { $0 == download }
    }

    public var listening: Bool {
        listener != nil
    }

    public private(set) var waitingForSound = false

    public func toggleSound() {
        if listening {
            mute()
            return
        }
        guard joined, !offline, let selection = window.selection else { return }
        nextListener &+= 1
        let stream = nextListener
        waitingForSound = true
        let sound = BrowserSound(stream: stream, started: { [weak self] in
            Task { @MainActor in
                if self?.listener?.stream == stream {
                    self?.waitingForSound = false
                }
            }
        }) { [weak self] in
            Task { @MainActor in
                if self?.listener?.stream == stream {
                    self?.mute()
                }
            }
        }
        listener = sound
        channel.listen(sound)
        channel.post(ToBrowserWindow.listen(selection, stream))
    }

    public func mute() {
        guard let listener else { return }
        listener.stop()
        waitingForSound = false
        self.listener = nil
        channel.listen(nil)
        if joined, let selection = window.selection {
            channel.post(ToBrowserWindow.listen(selection, nil))
        }
    }

    private func disconnect() {
        joined = false
        mute()
        window.selection = nil
        settling?.cancel()
        if !pointers.isEmpty {
            pointers.removeAll()
        }
        if window.chooser != nil {
            window.chooser = nil
        }
        holding = false
    }

    public func open() {
        opened = true
        if joined {
            join()
        }
    }

    public func requestMissingPicture() {
        guard joined, showing == .opening || showing == .resting else { return }
        channel.restart()
    }

    public func show(on surface: AnyObject, _ display: any VideoDisplay) {
        let fresh = surface !== self.surface
        if fresh {
            self.surface = surface
            surfaces += 1
            if window.layer == nil {
                picture = .waiting
            }
        }
        channel.show(on: surfaces, display)
        if fresh {
            channel.restart()
        }
    }

    @discardableResult
    public func hide(from surface: AnyObject) -> Bool {
        guard surface === self.surface else { return false }
        self.surface = nil
        channel.hide()
        return true
    }

    public func wake() async {
        open()
        await run(.wake)
    }

    public func wakeIfAsleep() async {
        guard asleep, problem == nil, !woken else { return }
        woken = true
        await run(.wake)
    }

    func see(_ state: CanvasStore.FeedState) {
        asleep = state.browser == .asleep
        if asleep || state.offline || state.problem != nil {
            mute()
        }
        if !asleep {
            woken = false
        }
        if state.problem != problem {
            problem = state.problem
        }
        if state.offline != offline {
            offline = state.offline
        }
    }

    public func run(_ act: BrowserAct) async {
        guard let store else { return }
        do {
            try await store.act(act, in: session)
            failure = nil
        } catch is CancellationError {
        } catch {
            failure = error.localizedDescription
        }
    }

    public func send(_ event: ViewerInput) {
        send(.viewer(event))
    }

    public func send(_ event: BrowserInput) {
        if case let .viewer(input) = event {
            guard showing != .resting || input.isRelease else { return }
            channel.post(ToBrowserWindow.input(event), motion: input.isMotion)
            if input.isPlainMove { return }
        } else {
            channel.post(ToBrowserWindow.input(event))
        }
        touches += 1
        switch event {
        case .viewer(.mouse(.mousePressed, _, _, _, _, _, _, _)):
            holding = true
        case .viewer(.mouse(.mouseReleased, _, _, _, _, _, _, _)), .cancelInput:
            holding = false
        default:
            break
        }
        sendSize()
    }

    public func give(_ files: [URL], to chooser: BrowserWindow.Chooser) async {
        guard let store else { return }
        var keys: [String] = []
        do {
            for file in files.prefix(chooser.several ? files.count : 1) {
                guard joined, window.chooser == chooser, !Task.isCancelled else { return }
                if let key = try await store.upload(file, to: session, page: true) {
                    keys.append(key)
                }
            }
        } catch {
            keys.removeAll()
            Logger.app.error("A file did not go to the shared browser: \(error.localizedDescription, privacy: .public)")
        }
        guard joined, window.chooser == chooser, !Task.isCancelled else { return }
        send(.files(keys, chooser: chooser.id))
    }

    public func viewPoint(x: Double, y: Double, in size: CGSize) -> CGPoint? {
        placement(in: size)?.viewPoint(CGPoint(x: x, y: y), in: size)
    }

    public func placement(in size: CGSize) -> VideoPlacement? {
        framing.placement(of: window.size, in: size)
    }

    #if os(iOS)
        public func zoom(by factor: CGFloat, at anchor: CGPoint, in view: CGSize) {
            guard let before = placement(in: view) else { return }
            framing.zoom(by: factor, at: anchor, in: view, from: before, maximum: 4)
        }

        public func pan(by distance: CGSize, in view: CGSize) {
            guard framing.scale > 1, let before = placement(in: view) else { return }
            framing.pan(by: distance, in: view, from: before)
        }
    #endif

    private func join() {
        failure = nil
        joined = true
        let size = currentSize
        sentSize = size
        channel.post(ToBrowserWindow.watch(size, decoders: DeviceDecoder.here, opened: opened, layer: Self.hostsLayer))
        opened = false
    }

    private var currentSize: VideoSize {
        VideoSize(viewSize, scale: viewScale, hot: store?.hot ?? false)
    }

    private func settleSize() {
        settling?.cancel()
        guard joined else { return }
        settling = Task { [weak self] in
            try? await Task.sleep(for: Self.settle)
            guard !Task.isCancelled else { return }
            self?.sendSize()
        }
    }

    func sendSize() {
        let size = currentSize
        guard joined, !holding, size != sentSize else { return }
        sentSize = size
        channel.post(ToBrowserWindow.size(size))
    }

    private func take(_ heard: VideoChannel<BrowserMessage>.Heard, copied: (String) -> Void) {
        switch heard {
        case let .news(.lost(reason)):
            disconnect()
            if picture == .live {
                picture = .kept
            }
            failure = reason
        case let .message(.motion(changes)):
            for pointer in changes {
                if let index = pointers.firstIndex(where: { $0.viewer == pointer.viewer }) {
                    pointers[index] = pointer
                } else {
                    pointers.append(pointer)
                }
            }
        case let .message(.snapshot(state, visible, words, updatedIcons)):
            if state.selection != window.selection {
                mute()
            }
            if pointers != visible {
                pointers = visible
            }
            if framing.scale > 1 {
                let old = window.tabs.first(where: \.active)
                let next = state.tabs.first(where: \.active)
                if old?.id != next?.id || old?.address != next?.address {
                    framing = VideoZoom()
                }
            }
            keep(updatedIcons, of: state.tabs)
            updateDownloads(state.downloads)
            if window != state {
                window = state
            }
            if state.layer != nil, picture != .live || still != nil {
                picture = .live
                still = nil
            }
            if let words {
                copied(words)
            }
        case let .shown(number, _):
            if number == surfaces, surface != nil {
                picture = .live
                still = nil
            }
        case let .stale(stale):
            if window.layer == nil {
                picture = picture.stale(stale)
            }
        case .news(.open), .news(.closed):
            break
        }
    }

    private func updateDownloads(_ downloads: [BrowserWindow.Download]) {
        guard downloadNotices != nil else {
            downloadNotices = downloads.filter { !$0.done }
            return
        }
        guard downloads != window.downloads else { return }
        downloadNotices?.removeAll { !downloads.contains($0) }
        downloadNotices?.append(contentsOf: downloads.filter { !window.downloads.contains($0) })
    }

    private func keep(_ changed: [String: String], of tabs: [BrowserWindow.Tab]) {
        if changed.isEmpty, icons.isEmpty || window.tabs.elementsEqual(tabs, by: { $0.id == $1.id }) {
            return
        }
        let open = Set(tabs.lazy.map(\.id))
        var kept = icons.filter { open.contains($0.key) }
        for (tab, png) in changed where open.contains(tab) {
            kept[tab] = Data(base64Encoded: png).flatMap { data in
                CGImageSourceCreateWithData(data as CFData, nil).flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) }
            }
        }
        if kept.keys != icons.keys || !changed.isEmpty {
            icons = kept
        }
    }
}

private enum ToBrowserWindow: Encodable {
    case watch(VideoSize, decoders: [DeviceDecoder], opened: Bool, layer: Bool)
    case size(VideoSize)
    case input(BrowserInput)
    case listen(UInt32, UInt32?)

    func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: Field.self)
        switch self {
        case let .watch(size, decoders, opened, layer):
            try container.encode("watch", forKey: .type)
            try container.encode(size, forKey: .size)
            try container.encode(decoders, forKey: .decoders)
            try container.encode(true, forKey: .anchors)
            try container.encode(opened, forKey: .opened)
            try container.encode(layer, forKey: .layer)
        case let .size(size):
            try container.encode("size", forKey: .type)
            try container.encode(size, forKey: .size)
        case let .listen(selection, stream):
            try container.encode("listen", forKey: .type)
            try container.encode(selection, forKey: .selection)
            try container.encodeIfPresent(stream, forKey: .stream)
        case let .input(input):
            try container.encode("input", forKey: .type)
            try container.encode(input, forKey: .input)
        }
    }

    private enum Field: String, CodingKey { case type, size, input, decoders, anchors, opened, layer, selection, stream }
}
