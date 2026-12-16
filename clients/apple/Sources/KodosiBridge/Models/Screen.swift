import CoreGraphics
import Foundation
import ImageIO

public struct ScreenSources: Decodable, Equatable, Sendable {
    public struct Display: Decodable, Equatable, Identifiable, Sendable {
        public let id: UInt32
        public let width: Double
        public let height: Double
    }

    public struct Window: Decodable, Equatable, Identifiable, Sendable {
        public let id: UInt32
        public let app: String
        public let title: String
    }

    public var displays: [Display] = []
    public var windows: [Window] = []

    public init() {}
}

public enum ScreenSource: Codable, Hashable, Sendable {
    case display(UInt32)
    case window(UInt32)

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: Field.self)
        let id = try container.decode(UInt32.self, forKey: .id)
        switch try container.decode(String.self, forKey: .kind) {
        case "window": self = .window(id)
        default: self = .display(id)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: Field.self)
        switch self {
        case let .display(id):
            try container.encode("display", forKey: .kind)
            try container.encode(id, forKey: .id)
        case let .window(id):
            try container.encode("window", forKey: .kind)
            try container.encode(id, forKey: .id)
        }
    }

    private enum Field: String, CodingKey { case kind, id }
}

public struct ScreenAccess: Decodable, Equatable, Sendable {
    public let screen: Bool
    public let input: Bool
}

public enum ScreenAway: String, Decodable, Sendable {
    case locked
    case asleep
    case anotherAccount
}

public struct ScreenPointer: Decodable, Equatable, Sendable {
    public let x: Double
    public let y: Double
    public let shape: UInt64
}

public struct ScreenShape: Sendable {
    public let image: CGImage
    public let hotspot: CGPoint
    public let size: CGSize
}

public struct VideoPlacement: Equatable, Sendable {
    public let source: CGSize
    public let look: CGRect

    public init(source: CGSize, look: CGRect) {
        self.source = source
        self.look = look
    }

    public func fit(in view: CGSize) -> CGFloat {
        guard look.width > 0, look.height > 0 else { return 0 }
        return min(view.width / look.width, view.height / look.height)
    }

    public func viewPoint(_ point: CGPoint, in view: CGSize) -> CGPoint {
        let fit = fit(in: view)
        return CGPoint(x: (view.width - look.width * fit) / 2 + (point.x - look.minX) * fit,
                       y: (view.height - look.height * fit) / 2 + (point.y - look.minY) * fit)
    }

    func trackpadPoint(from pointer: CGPoint?, by delta: CGPoint, in view: CGSize, panning: Bool) -> CGPoint? {
        let scale = fit(in: view)
        let desktop = CGRect(origin: .zero, size: source)
        let visible = look.intersection(desktop)
        guard scale > 0, !visible.isEmpty else { return nil }
        let start = pointer.flatMap { visible.contains($0) ? $0 : nil } ?? CGPoint(x: visible.midX, y: visible.midY)
        // Reserve the last half pixel so a trip through view coordinates cannot
        // round up to the exclusive far edge.
        let bounds = panning ? desktop : visible
        return CGPoint(x: min(max(start.x + delta.x / scale, bounds.minX), max(bounds.minX, bounds.maxX - 0.5)),
                       y: min(max(start.y + delta.y / scale, bounds.minY), max(bounds.minY, bounds.maxY - 0.5)))
    }

    public func viewRect(_ rect: CGRect, in view: CGSize) -> CGRect {
        let fit = fit(in: view)
        return CGRect(origin: viewPoint(rect.origin, in: view), size: CGSize(width: rect.width * fit, height: rect.height * fit))
    }

    public func sourcePoint(_ point: CGPoint, in view: CGSize, clamped: Bool = false) -> CGPoint? {
        let fit = fit(in: view)
        guard fit > 0, source.width > 0, source.height > 0 else { return nil }
        var x = look.minX + (point.x - (view.width - look.width * fit) / 2) / fit
        var y = look.minY + (point.y - (view.height - look.height * fit) / 2) / fit
        if clamped {
            x = min(max(x, 0), source.width.nextDown)
            y = min(max(y, 0), source.height.nextDown)
        }
        guard x >= 0, y >= 0, x < source.width, y < source.height else { return nil }
        return CGPoint(x: x, y: y)
    }
}

struct VideoZoom {
    private(set) var scale: CGFloat = 1
    private var center = CGPoint.zero

    func placement(of source: CGSize, in view: CGSize) -> VideoPlacement? {
        guard source.width > 0, source.height > 0, view.width > 0, view.height > 0 else { return nil }
        if scale == 1 {
            return VideoPlacement(source: source, look: CGRect(origin: .zero, size: source))
        }
        let fit = min(view.width / source.width, view.height / source.height) * scale
        let width = min(view.width / fit, source.width)
        let height = min(view.height / fit, source.height)
        let look = CGRect(x: min(max(center.x - width / 2, 0), source.width - width),
                          y: min(max(center.y - height / 2, 0), source.height - height), width: width, height: height)
        return VideoPlacement(source: source, look: look)
    }

    @discardableResult
    mutating func zoom(by factor: CGFloat, at anchor: CGPoint, in view: CGSize, from before: VideoPlacement, maximum: CGFloat) -> Bool {
        let next = min(max(scale * factor, 1), maximum)
        guard next != scale, let held = before.sourcePoint(anchor, in: view, clamped: true) else { return false }
        scale = next
        let fit = min(view.width / before.source.width, view.height / before.source.height) * next
        center = CGPoint(x: held.x - (anchor.x - view.width / 2) / fit, y: held.y - (anchor.y - view.height / 2) / fit)
        return true
    }

    /// Follow the edge the finger approaches. Keep the other axis still.
    func following(_ point: CGPoint, by delta: CGPoint, from before: VideoPlacement) -> VideoZoom? {
        let look = before.look
        let margin = min(look.width, look.height) / 20
        func shift(_ position: CGFloat, _ movement: CGFloat, _ low: CGFloat, _ high: CGFloat, _ end: CGFloat) -> CGFloat {
            if movement < 0 { return max(-low, min(0, position - margin - low)) }
            if movement > 0 { return max(0, min(end - high, position + margin - high)) }
            return 0
        }
        let dx = shift(point.x, delta.x, look.minX, look.maxX, before.source.width)
        let dy = shift(point.y, delta.y, look.minY, look.maxY, before.source.height)
        guard dx != 0 || dy != 0 else { return nil }
        var moved = self
        moved.center = CGPoint(x: look.midX + dx, y: look.midY + dy)
        return moved
    }

    mutating func pan(by distance: CGSize, in view: CGSize, from before: VideoPlacement) {
        let fit = before.fit(in: view)
        center = CGPoint(x: before.look.midX + distance.width / fit, y: before.look.midY + distance.height / fit)
    }

    mutating func follow(_ target: CGRect, in source: CGSize, view: CGSize) {
        guard let current = placement(of: source, in: view) else { return }
        let whole = min(view.width / source.width, view.height / source.height)
        let readable = min(1.85, view.width / (target.width + 96), view.height / (target.height + 128))
        let next = min(4, max(1, readable / whole))
        if abs(scale - next) < 0.2, current.look.insetBy(dx: 18, dy: 18).contains(target) { return }
        scale = next
        center = CGPoint(x: target.midX, y: target.midY)
    }
}

enum ScreenMessage: Decodable, Sendable {
    case motion(ScreenPointer?)
    case windowMark(DesktopState.Marker?)
    case state(ScreenState)

    private enum CodingKeys: String, CodingKey { case move, windowMark }

    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        if container.contains(.move) {
            self = try .motion(container.decodeIfPresent(ScreenPointer.self, forKey: .move))
        } else if container.contains(.windowMark) {
            self = try .windowMark(container.decodeIfPresent(DesktopState.Marker.self, forKey: .windowMark))
        } else {
            self = try .state(ScreenState(from: decoder))
        }
    }
}

struct ScreenState: Decodable, Sendable {
    struct Shape: Decodable, Sendable {
        let id: UInt64
        let png: String
        let x: Double
        let y: Double
        let width: Double
        let height: Double

        var picture: ScreenShape? {
            guard let data = Data(base64Encoded: png), let source = CGImageSourceCreateWithData(data as CFData, nil),
                  let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else { return nil }
            return ScreenShape(image: image, hotspot: CGPoint(x: x, y: y), size: CGSize(width: width, height: height))
        }
    }

    let sources: ScreenSources?
    let source: ScreenSource?
    let width: Double
    let height: Double
    let pointer: ScreenPointer?
    let shapes: [Shape]
    let access: ScreenAccess
    let away: ScreenAway?
    let control: Bool
    let generation: UInt64?
    let copied: String?

    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        sources = try container.decodeIfPresent(ScreenSources.self, forKey: .sources)
        source = try container.decodeIfPresent(ScreenSource.self, forKey: .source)
        width = try container.decode(Double.self, forKey: .width)
        height = try container.decode(Double.self, forKey: .height)
        pointer = try container.decodeIfPresent(ScreenPointer.self, forKey: .pointer)
        shapes = try container.decodeIfPresent([Shape].self, forKey: .shapes) ?? []
        access = try container.decode(ScreenAccess.self, forKey: .access)
        away = try? container.decodeIfPresent(ScreenAway.self, forKey: .away)
        control = try container.decode(Bool.self, forKey: .control)
        generation = try container.decodeIfPresent(UInt64.self, forKey: .generation)
        copied = try container.decodeIfPresent(String.self, forKey: .copied)
    }

    private enum CodingKeys: String, CodingKey { case sources, source, width, height, pointer, shapes, access, away, control, generation, copied }
}

public struct ScreenSharing: Equatable, Sendable {
    public let allowed: Bool
    public let available: Bool
    public let access: ScreenAccess?

    init(_ event: RuntimeEvent) throws {
        allowed = try event.value("allowed")
        available = try event.value("available")
        access = try? event.value("access", as: ScreenAccess.self)
    }
}

public extension CommandSink {
    func screenSharing() async throws -> ScreenSharing {
        try await ScreenSharing(request("screen.status"))
    }

    func shareScreen(_ allowed: Bool) async throws -> ScreenSharing {
        try await ScreenSharing(request("screen.allow", ["allowed": .bool(allowed)]))
    }
}
