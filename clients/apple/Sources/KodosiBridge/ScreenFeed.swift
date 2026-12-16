import CoreGraphics
import Foundation
import Observation

@MainActor
@Observable
public final class ScreenFeed {
    private static let settle = Duration.milliseconds(250)
    private static let lookEvery = Duration.milliseconds(200)
    private static let closest: CGFloat = 4
    private static let mostClipboard = 1024 * 1024

    public private(set) var picture = VideoPicture.waiting
    public private(set) var failure: String?
    // Off and on can arrive in the same SwiftUI update. A new share must
    // replace the old surface even if the view never observed the off state.
    public private(set) var shareID: UUID?
    public var shared: Bool {
        shareID != nil
    }

    public private(set) var offline = false
    public private(set) var away: ScreenAway?
    public private(set) var control = true
    public let window: Bool
    private var generation: UInt64?
    private var authorized: UInt64?
    private var presented: UInt64?
    private var followed: CGRect?
    public var still: VideoStill?
    public private(set) var sources = ScreenSources()
    public private(set) var source: ScreenSource?
    public private(set) var size = CGSize.zero
    public private(set) var pointer: ScreenPointer?
    public private(set) var windowMark: DesktopState.Marker?
    public private(set) var windowClicks = 0
    public private(set) var followsAgent = false
    public var trackpad = false
    public var aiming: CGPoint?
    public private(set) var shapes: [UInt64: ScreenShape] = [:]
    @ObservationIgnored private var shapeOrder: [UInt64] = []
    private static let maxShapes = 256
    public private(set) var access: ScreenAccess?
    private var framing = VideoZoom()
    public var zoom: CGFloat {
        framing.scale
    }

    @ObservationIgnored public var viewSize = CGSize.zero {
        didSet {
            if viewSize != oldValue {
                followMark()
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
    private let channel = VideoChannel<ScreenMessage>()
    @ObservationIgnored private weak var surface: AnyObject?
    @ObservationIgnored private var surfaces = 0
    @ObservationIgnored private var sentSize: VideoSize?
    @ObservationIgnored private var settling: Task<Void, Never>?
    @ObservationIgnored private var sentLook: CGRect?
    @ObservationIgnored private var lookSent: ContinuousClock.Instant?
    @ObservationIgnored private var looking: Task<Void, Never>?
    @ObservationIgnored private var joined = false
    @ObservationIgnored private var opened = false

    init(store: CanvasStore, session: String, window: Bool = false) {
        self.store = store
        self.session = session
        self.window = window
        shareID = window ? nil : UUID()
    }

    func beginWindow() {
        if window, !shared { shareID = UUID() }
    }

    func authorize(_ current: UInt64?) {
        guard window else { return }
        authorized = current
        if current == nil { aiming = nil }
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

    public func watch(copied: (String) -> Void = { _ in }) async {
        guard let shareID, let link = store?.screen(of: session, window: window),
              let heard = await channel.start(link, turn: { [window] message in
                  guard window, case let .state(state) = message else { return nil }
                  return state.generation ?? 0
              }) else { return }
        guard shareID == self.shareID else {
            channel.stop()
            return
        }
        failure = nil
        defer {
            if shareID == self.shareID {
                disconnect()
            }
        }
        do {
            try await link.open()
        } catch {
            if !Task.isCancelled, shareID == self.shareID {
                failure = error.localizedDescription
            }
            return
        }
        for await item in heard {
            guard shareID == self.shareID, !Task.isCancelled else { return }
            switch item {
            case .news(.open):
                sentLook = nil
                join()
            case .news(.closed):
                return
            default:
                take(item, copied: copied)
            }
        }
    }

    private func disconnect() {
        generation = nil
        presented = nil
        windowMark = nil
        followsAgent = false
        channel.stop()
        settling?.cancel()
        looking?.cancel()
        looking = nil
        lookSent = nil
        aiming = nil
        joined = false
        opened = false
        if picture == .live {
            picture = .kept
        }
    }

    public func open() {
        opened = true
        if joined {
            join()
        }
    }

    public func show(on surface: AnyObject, _ display: any VideoDisplay) {
        guard shared else { return }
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
        presented = nil
        channel.hide()
        return true
    }

    public var canControl: Bool {
        showing == .live && access?.input != false && (!window || authorized != nil && (generation == nil || authorized == generation))
    }

    public func send(_ input: ViewerInput) {
        // The picture can stop in the middle of a drag. The button must still come up.
        guard canControl || input.isRelease && (!window || authorized != nil) else { return }
        if window, !control, input.isPlainMove { return }
        if window, case let .mouse(event, x, y, _, _, _, _, _) = input, event != .mouseWheel {
            aiming = CGPoint(x: x, y: y)
            if event == .mousePressed { windowClicks += 1 }
        }
        channel.post(ToScreen.input(input, generation: window ? authorized : nil), motion: input.isMotion)
        if !input.isPlainMove {
            sendSize()
        }
    }

    public func sendClipboard(_ text: String) {
        guard !window, canControl, !text.isEmpty, text.utf8.count <= Self.mostClipboard else { return }
        channel.post(ToScreen.clipboard(text))
    }

    public func share() async throws {
        guard let result = try await store?.shareScreen(), result.available, result.allowed else { throw RuntimeError.unavailable }
    }

    public func accessHere() async -> ScreenAccess? {
        guard let result = try? await store?.screenSharing(), result.available, result.allowed else { return nil }
        return result.access
    }

    func see(_ state: CanvasStore.FeedState) {
        if state.screen == true {
            if !shared {
                shareID = UUID()
            }
        } else {
            endShare()
        }
        if state.offline != offline {
            offline = state.offline
        }
    }

    func endShare() {
        guard shared else { return }
        shareID = nil
        disconnect()
        channel.hide()
        surface = nil
        still = nil
        picture = .waiting
        pointer = nil
        shapes.removeAll()
        shapeOrder.removeAll()
        source = nil
        sources = ScreenSources()
        size = .zero
        followed = nil
        framing = VideoZoom()
        control = true
        authorized = nil
        away = nil
        access = nil
        failure = nil
    }

    public func show(_ source: ScreenSource) {
        guard !window else { return }
        channel.post(ToScreen.show(source))
    }

    public func placement(in view: CGSize) -> VideoPlacement? {
        guard size.width > 0, size.height > 0, view.width > 0, view.height > 0 else { return nil }
        guard control || window else { return VideoPlacement(source: size, look: followed ?? CGRect(origin: .zero, size: size)) }
        return framing.placement(of: size, in: view)
    }

    public func trackpadPoint(by delta: CGPoint, in view: CGSize) -> CGPoint? {
        guard let before = placement(in: view) else { return nil }
        let start = aiming ?? pointer.map { CGPoint(x: $0.x, y: $0.y) }
        let panning = control && zoom > 1
        guard let point = before.trackpadPoint(from: start, by: delta, in: view, panning: panning) else { return nil }
        if delta != .zero {
            aiming = point
            if panning, let moved = framing.following(point, by: delta, from: before) {
                framing = moved
                sendLook()
                return placement(in: view)?.viewPoint(point, in: view)
            }
        }
        return before.viewPoint(point, in: view)
    }

    public func zoom(by factor: CGFloat, at anchor: CGPoint, in view: CGSize) {
        guard let before = placement(in: view) else { return }
        followsAgent = false
        let most = max(1, Self.closest / min(view.width / size.width, view.height / size.height))
        guard framing.zoom(by: factor, at: anchor, in: view, from: before, maximum: most) else { return }
        sendLook(interacting: true)
    }

    public func pan(by distance: CGSize, in view: CGSize) {
        guard zoom > 1, let before = framing.placement(of: size, in: view) else { return }
        followsAgent = false
        framing.pan(by: distance, in: view, from: before)
        sendLook(interacting: true)
    }

    public func showWhole() {
        followsAgent = false
        guard zoom > 1 else { return }
        framing = VideoZoom()
        sendLook(interacting: true)
    }

    public func followAgent(_ follow: Bool) {
        guard window, !control else { return }
        followsAgent = follow
        if follow {
            followMark()
        } else {
            showWhole()
        }
    }

    private func followMark() {
        guard followsAgent, !control, let windowMark else { return }
        framing.follow(windowMark.frame(in: size), in: size, view: viewSize)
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
        VideoSize(viewSize, scale: viewScale, hot: store?.hot ?? false)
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

    private func sendLook(interacting: Bool = false) {
        if window, !control { return }
        guard joined, control || interacting, let source else { return }
        // Show an intentional zoom immediately. Resizing and timer callbacks
        // only refresh the current controller's crop.
        let claim = !control
        if claim {
            control = true
        }
        let look = zoom > 1 ? placement(in: viewSize)?.look : nil
        guard claim || look != sentLook else { return }
        let now = ContinuousClock.now
        if !claim, let lookSent, now - lookSent < Self.lookEvery {
            // One wakeup sends the latest view, even through a continuous drag.
            guard looking == nil else { return }
            looking = Task { [weak self] in
                try? await Task.sleep(until: lookSent + Self.lookEvery)
                guard !Task.isCancelled else { return }
                self?.looking = nil
                self?.sendLook()
            }
            return
        }
        looking?.cancel()
        looking = nil
        sentLook = look
        lookSent = now
        channel.post(ToScreen.look(look, of: source, claim: claim))
    }

    private func take(_ heard: VideoChannel<ScreenMessage>.Heard, copied: (String) -> Void) {
        switch heard {
        case let .news(.lost(reason)):
            joined = false
            generation = nil
            presented = nil
            if picture == .live {
                picture = .kept
            }
            failure = reason
        case let .message(.motion(at)):
            if pointer != at {
                pointer = at
            }
        case let .message(.windowMark(marker)):
            if window {
                windowMark = marker
                followMark()
            }
        case let .message(.state(state)):
            take(state)
            if !window, let text = state.copied {
                copied(text)
            }
        case let .shown(number, region):
            if number == surfaces, surface != nil {
                presented = generation
                followed = region
                picture = .live
                still = nil
            }
        case let .stale(stale):
            picture = picture.stale(stale)
        case .news(.open), .news(.closed):
            break
        }
    }

    private func take(_ message: ScreenState) {
        if window, generation != message.generation {
            generation = message.generation
            presented = nil
            if let generation {
                followsAgent = false
                Task { [weak self] in
                    try? await Task.sleep(for: .milliseconds(400))
                    guard let self, self.generation == generation, presented != generation else { return }
                    channel.restart()
                }
            }
        }
        if let sources = message.sources, sources != self.sources {
            self.sources = sources
        }
        if message.source != source {
            aiming = nil
            source = message.source
            framing = VideoZoom()
            sentLook = nil
        }
        let size = CGSize(width: message.width, height: message.height)
        if size != self.size {
            self.size = size
            followMark()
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
        if control != message.control {
            control = message.control
            if !control {
                looking?.cancel()
                looking = nil
                aiming = nil
            }
        }
        if control {
            sendLook()
        }
        for shape in message.shapes {
            if let existing = shapeOrder.firstIndex(of: shape.id) {
                shapeOrder.remove(at: existing)
            }
            shapeOrder.append(shape.id)
            shapes[shape.id] = shape.picture
            var attempts = shapeOrder.count
            while shapes.count > Self.maxShapes, attempts > 0, !shapeOrder.isEmpty {
                attempts -= 1
                let oldest = shapeOrder.removeFirst()
                if oldest == pointer?.shape {
                    shapeOrder.append(oldest)
                } else {
                    shapes.removeValue(forKey: oldest)
                }
            }
        }
    }
}

private enum ToScreen: Encodable {
    case watch(VideoSize, decoders: [DeviceDecoder], opened: Bool, commandKey: Bool)
    case size(VideoSize)
    case input(ViewerInput, generation: UInt64?)
    case show(ScreenSource)
    case look(CGRect?, of: ScreenSource, claim: Bool)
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
        case let .input(input, generation):
            try container.encode(generation == nil ? "input" : "windowInput", forKey: .type)
            try container.encodeIfPresent(generation, forKey: .generation)
            try container.encode(input, forKey: .input)
        case let .show(source):
            try container.encode("show", forKey: .type)
            try container.encode(source, forKey: .source)
        case let .look(look, source, claim):
            try container.encode(claim, forKey: .claim)
            try container.encode("look", forKey: .type)
            try container.encode(source, forKey: .source)
            try container.encode(look.map(Region.init), forKey: .region)
        case let .clipboard(text):
            try container.encode("clipboard", forKey: .type)
            try container.encode(text, forKey: .text)
        }
    }

    private enum Field: String, CodingKey { case type, size, decoders, anchors, opened, commandKey, input, generation, source, region, claim, text }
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
