import CoreGraphics
import Foundation
import Observation
import os

@MainActor
@Observable
public final class ScreenFeed {
    private static let settle = Duration.milliseconds(250)
    private static let lookEvery = Duration.milliseconds(200)
    private static let closest: CGFloat = 4
    private static let mostClipboard = 1024 * 1024

    public private(set) var picture = VideoPicture.waiting
    public private(set) var failure: String?
    public private(set) var shared = true
    public private(set) var offline = false
    public private(set) var away: ScreenAway?
    public private(set) var control = true
    private var followed: CGRect?
    public var still: VideoStill?
    @ObservationIgnored public var copied: (String) -> Void = { _ in }
    public private(set) var sources = ScreenSources()
    public private(set) var source: ScreenSource?
    public private(set) var size = CGSize.zero
    public private(set) var pointer: ScreenPointer?
    public private(set) var shapes: [UInt64: ScreenShape] = [:]
    public private(set) var access: ScreenAccess?
    /// What macOS lets Kodosi do with this computer's own screen, once Kodosi has looked.
    public private(set) var here: ScreenAccess?
    public private(set) var zoom: CGFloat = 1
    private var center = CGPoint.zero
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

    @ObservationIgnored private let store: CanvasStore
    @ObservationIgnored private let session: String
    private let channel = VideoChannel<ScreenMessage>()
    @ObservationIgnored private weak var surface: AnyObject?
    @ObservationIgnored private var surfaces = 0
    @ObservationIgnored private var sentSize: VideoSize?
    @ObservationIgnored private var settling: Task<Void, Never>?
    @ObservationIgnored private var sentLook: CGRect?
    @ObservationIgnored private var lookSent: ContinuousClock.Instant?
    @ObservationIgnored private var looking: Task<Void, Never>?
    @ObservationIgnored private var holding = false
    @ObservationIgnored private var taking = false
    @ObservationIgnored private var joined = false
    @ObservationIgnored private var opened = false

    init(store: CanvasStore, session: String) {
        self.store = store
        self.session = session
    }

    public var showing: VideoShowing {
        if offline {
            return .away(.offline)
        }
        if !shared {
            return .away(.sharingOff)
        }
        switch away {
        case .locked: return .away(.locked)
        case .anotherAccount: return .away(.anotherAccount)
        case .asleep: return .away(.asleep)
        case nil: break
        }
        if access?.screen == false {
            return .away(.unrecorded)
        }
        if failure != nil {
            return .failed
        }
        if picture == .live {
            return .live
        }
        return picture == .kept || still != nil ? .resting : .opening
    }

    public func watch() async {
        guard shared else { return }
        let link = store.screen(of: session)
        guard let heard = channel.start(link) else { return }
        failure = nil
        defer {
            channel.stop()
            joined = false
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
            switch item {
            case .news(.open):
                sentLook = nil
                taking = false
                join()
            case .news(.closed):
                return
            default:
                take(item)
            }
        }
    }

    public func open() {
        opened = true
        if joined {
            join()
        }
    }

    public func show(on surface: AnyObject, _ display: any VideoDisplay) {
        let fresh = surface !== self.surface
        if fresh {
            self.surface = surface
            surfaces += 1
            picture = .waiting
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

    public func send(_ input: ViewerInput) {
        channel.post(ToScreen.input(input))
        if case let .mouse(action, _, _, _, _, _, _, _) = input {
            if action == .mousePressed {
                holding = true
            } else if action == .mouseReleased {
                holding = false
            }
        }
        if input.acts {
            takeControl()
        }
        if !input.isPlainMove {
            sendSize()
        }
    }

    public func sendClipboard(_ text: String) {
        guard !text.isEmpty, text.utf8.count <= Self.mostClipboard else { return }
        channel.post(ToScreen.clipboard(text))
    }

    public func share() async {
        do {
            here = try await store.shareScreen().access
        } catch {
            Logger.app.error("The screen was not shared: \(error.localizedDescription, privacy: .public)")
        }
    }

    public func lookHere() async {
        here = try? await store.screenSharing().access
    }

    func see(_ session: RuntimeSession) {
        let shared = session.canvas?.screen?.shared ?? false
        if shared != self.shared {
            self.shared = shared
            if !shared {
                channel.stop()
            }
        }
        if session.hostOffline != offline {
            offline = session.hostOffline
        }
    }

    public func show(_ source: ScreenSource) {
        channel.post(ToScreen.show(source))
    }

    public func placement(in view: CGSize) -> VideoPlacement? {
        guard size.width > 0, size.height > 0, view.width > 0, view.height > 0 else { return nil }
        let whole = CGRect(origin: .zero, size: size)
        guard control else { return VideoPlacement(source: size, look: followed ?? whole) }
        guard zoom > 1 else { return VideoPlacement(source: size, look: whole) }
        let fit = Self.fit(size, in: view) * zoom
        let width = min(view.width / fit, size.width)
        let height = min(view.height / fit, size.height)
        let look = CGRect(x: min(max(center.x - width / 2, 0), size.width - width),
                          y: min(max(center.y - height / 2, 0), size.height - height), width: width, height: height)
        return VideoPlacement(source: size, look: look)
    }

    public func point(_ point: CGPoint, in view: CGSize) -> ViewerInput.Point? {
        placement(in: view)?.sourcePoint(point, in: view, clamped: holding).map { ViewerInput.Point(x: $0.x, y: $0.y) }
    }

    public func zoom(by factor: CGFloat, at anchor: CGPoint, in view: CGSize) {
        guard let before = placement(in: view), let held = before.sourcePoint(anchor, in: view, clamped: true) else { return }
        let most = max(1, Self.closest / Self.fit(size, in: view))
        let zoom = min(max(zoom * factor, 1), most)
        guard zoom != self.zoom else { return }
        takeControl()
        self.zoom = zoom
        let fit = Self.fit(size, in: view) * zoom
        center = CGPoint(x: held.x - (anchor.x - view.width / 2) / fit, y: held.y - (anchor.y - view.height / 2) / fit)
        looked(in: view)
    }

    public func pan(by distance: CGSize, in view: CGSize) {
        guard zoom > 1 else { return }
        takeControl()
        let fit = Self.fit(size, in: view) * zoom
        center = CGPoint(x: center.x + distance.width / fit, y: center.y + distance.height / fit)
        looked(in: view)
    }

    public func showWhole() {
        guard zoom > 1 else { return }
        takeControl()
        zoom = 1
        sendLook()
    }

    private func takeControl() {
        taking = true
        if !control {
            control = true
        }
    }

    private static func fit(_ source: CGSize, in view: CGSize) -> CGFloat {
        min(view.width / source.width, view.height / source.height)
    }

    private func looked(in view: CGSize) {
        if let look = placement(in: view)?.look {
            center = CGPoint(x: look.midX, y: look.midY)
        }
        sendLook()
    }

    private func join() {
        failure = nil
        joined = true
        let size = currentSize
        sentSize = size
        channel.post(ToScreen.watch(size, decoders: DeviceDecoder.here, opened: opened, commandKey: true))
        opened = false
    }

    private var currentSize: VideoSize {
        VideoSize(viewSize, scale: viewScale, hot: store.hot)
    }

    private func settleSize() {
        settling?.cancel()
        settling = Task { [weak self] in
            try? await Task.sleep(for: Self.settle)
            guard !Task.isCancelled else { return }
            self?.sendSize()
            self?.sendLook()
        }
    }

    func sendSize() {
        let size = currentSize
        guard joined, size != sentSize else { return }
        sentSize = size
        channel.post(ToScreen.size(size))
    }

    private func sendLook() {
        guard joined, control, let source else { return }
        let look = zoom > 1 ? placement(in: viewSize)?.look : nil
        guard look != sentLook else { return }
        looking?.cancel()
        let now = ContinuousClock.now
        if let lookSent, now - lookSent < Self.lookEvery {
            looking = Task { [weak self] in
                try? await Task.sleep(until: lookSent + Self.lookEvery)
                guard !Task.isCancelled else { return }
                self?.sendLook()
            }
            return
        }
        sentLook = look
        lookSent = now
        channel.post(ToScreen.look(look, of: source))
    }

    private func take(_ heard: VideoChannel<ScreenMessage>.Heard) {
        switch heard {
        case let .news(.lost(reason)):
            joined = false
            if picture == .live {
                picture = .kept
            }
            failure = reason
        case let .message(message):
            take(message)
        case let .shown(number):
            if number == surfaces {
                picture = .live
                still = nil
            }
        case let .region(region):
            followed = region
        case let .stale(stale):
            picture = picture.stale(stale)
        case .news(.open), .news(.closed):
            break
        }
    }

    private func take(_ message: ScreenMessage) {
        if let sources = message.sources, sources != self.sources {
            self.sources = sources
        }
        if message.source != source {
            source = message.source
            zoom = 1
            sentLook = nil
        }
        let size = CGSize(width: message.width, height: message.height)
        if size != self.size {
            self.size = size
        }
        if message.pointer != pointer {
            pointer = message.pointer
        }
        if message.access != access {
            access = message.access
        }
        if message.away != away {
            away = message.away
            if away != nil, picture == .live {
                picture = .kept
                channel.rest()
            }
        }
        if message.control {
            taking = false
        }
        let control = message.control || taking
        if control != self.control {
            self.control = control
        }
        if control {
            sendLook()
        }
        for shape in message.shapes {
            shapes[shape.id] = shape.picture
        }
        if let text = message.copied {
            copied(text)
        }
    }
}

private enum ToScreen: Encodable {
    case watch(VideoSize, decoders: [DeviceDecoder], opened: Bool, commandKey: Bool)
    case size(VideoSize)
    case input(ViewerInput)
    case show(ScreenSource)
    case look(CGRect?, of: ScreenSource)
    case clipboard(String)

    func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: Field.self)
        switch self {
        case let .watch(size, decoders, opened, commandKey):
            try container.encode("watch", forKey: .type)
            try container.encode(size, forKey: .size)
            try container.encode(decoders, forKey: .decoders)
            try container.encode(true, forKey: .anchors)
            try container.encode(opened, forKey: .opened)
            try container.encode(commandKey, forKey: .commandKey)
        case let .size(size):
            try container.encode("size", forKey: .type)
            try container.encode(size, forKey: .size)
        case let .input(input):
            try container.encode("input", forKey: .type)
            try container.encode(input, forKey: .input)
        case let .show(source):
            try container.encode("show", forKey: .type)
            try container.encode(source, forKey: .source)
        case let .look(look, source):
            try container.encode("look", forKey: .type)
            try container.encode(source, forKey: .source)
            try container.encode(look.map(Region.init), forKey: .region)
        case let .clipboard(text):
            try container.encode("clipboard", forKey: .type)
            try container.encode(text, forKey: .text)
        }
    }

    private enum Field: String, CodingKey { case type, size, decoders, anchors, opened, commandKey, input, source, region, text }
}

private struct Region: Encodable {
    let x: Double
    let y: Double
    let width: Double
    let height: Double

    init(_ rect: CGRect) {
        x = rect.minX
        y = rect.minY
        width = rect.width
        height = rect.height
    }
}
