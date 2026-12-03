import KodosiBridge
import SwiftUI

public extension UsageLevel {
    func color(_ colors: AppTheme.Colors) -> Color {
        switch self {
        case .normal: colors.inkMuted
        case .near: colors.caution
        case .reached: colors.danger
        }
    }
}

public struct UsageRing: View {
    @Environment(\.theme) private var theme
    let used: Int?
    let level: UsageLevel
    var lineWidth: CGFloat = 2
    var loading = false
    @State private var drawn = 0.0

    public init(limit: UsageLimit?, lineWidth: CGFloat = 2, loading: Bool = false) {
        used = limit?.used
        level = limit?.level ?? .normal
        self.lineWidth = lineWidth
        self.loading = loading
    }

    public init(used: Int, level: UsageLevel, lineWidth: CGFloat = 2) {
        self.used = used
        self.level = level
        self.lineWidth = lineWidth
    }

    private var fraction: Double {
        Double(used ?? 0) / 100
    }

    public var body: some View {
        ZStack {
            Circle().inset(by: lineWidth / 2).stroke(
                theme.colors.ink.opacity(used == nil ? 0.24 : 0.12),
                style: StrokeStyle(lineWidth: lineWidth, dash: used == nil && !loading ? [lineWidth * 1.1, lineWidth * 1.5] : []),
            )
            if let used, used > 0 {
                Circle().inset(by: lineWidth / 2)
                    .trim(from: 0, to: drawn)
                    .stroke(level.color(theme.colors), style: StrokeStyle(lineWidth: lineWidth, lineCap: .round))
                    .rotationEffect(.degrees(-90))
            }
            if used == nil, loading {
                LoadingArc(lineWidth: lineWidth).transition(.opacity)
            }
        }
        .onAppear {
            withAnimation(theme.motion.soft?.delay(0.06)) { drawn = fraction }
        }
        .onChange(of: fraction) { _, now in
            withAnimation(theme.motion.soft) { drawn = now }
        }
        .animation(theme.motion.fade, value: used == nil ? nil : level)
        .animation(theme.motion.fade, value: loading)
        .accessibilityHidden(true)
    }
}

private struct LoadingArc: View {
    @Environment(\.theme) private var theme
    let lineWidth: CGFloat

    var body: some View {
        LayerArt(setup: Turn(color: theme.colors.inkMuted, lineWidth: lineWidth, turns: !theme.motion.reduced), draw: Turn.draw)
    }
}

private struct Turn: Hashable {
    static let period: TimeInterval = 1.1

    let color: Color
    let lineWidth: CGFloat
    let turns: Bool

    @MainActor
    static func draw(_ turn: Turn, _ canvas: LayerCanvas) {
        let side = min(canvas.size.width, canvas.size.height)
        let frame = CGRect(x: (canvas.size.width - side) / 2, y: (canvas.size.height - side) / 2, width: side, height: side)
        let arc = CAShapeLayer()
        arc.path = CGPath(ellipseIn: CGRect(origin: .zero, size: frame.size).insetBy(dx: turn.lineWidth / 2, dy: turn.lineWidth / 2),
                          transform: nil)
        arc.fillColor = nil
        arc.strokeColor = canvas.color(turn.color)
        arc.lineWidth = turn.lineWidth
        arc.lineCap = .round
        arc.strokeEnd = 0.24
        canvas.place(arc, frame)
        arc.transform = CATransform3DMakeRotation(-.pi / 2, 0, 0, 1)
        guard turn.turns else { return }
        let spin = CABasicAnimation(keyPath: "transform.rotation.z")
        spin.fromValue = -Double.pi / 2
        spin.toValue = 1.5 * Double.pi
        spin.timingFunction = CAMediaTimingFunction(name: .linear)
        arc.add(spin.looping(period: period), forKey: "turn")
    }
}

public struct UsageDial: View {
    @Environment(\.theme) private var theme
    let limit: UsageLimit?
    var size: CGFloat = 26
    var loading = false

    public init(limit: UsageLimit?, size: CGFloat = 26, loading: Bool = false) {
        self.limit = limit
        self.size = size
        self.loading = loading
    }

    public var body: some View {
        ZStack {
            UsageRing(limit: limit, lineWidth: max(1.75, size * 0.085), loading: loading)
            if let limit {
                Text(verbatim: "\(limit.used)")
                    .font(.system(size: size * 0.37, weight: .semibold, design: .rounded).monospacedDigit())
                    .foregroundStyle(limit.level == .normal ? theme.colors.ink : limit.level.color(theme.colors))
                    .minimumScaleFactor(0.7)
                    .lineLimit(1)
                    .padding(size * 0.15)
                    .animation(theme.motion.snappy, value: limit.used)
            }
        }
        .frame(width: size, height: size)
        .squash(trigger: limit?.level, when: limit.map { $0.level != .normal } ?? false)
        .accessibilityElement()
        .accessibilityLabel(limit.map { Text(verbatim: $0.spoken) } ?? (loading ? Text("Loading", bundle: .module) : Text("Not read yet", bundle: .module)))
    }
}

public struct UsagePercent: View {
    @Environment(\.theme) private var theme
    let limit: UsageLimit

    public init(limit: UsageLimit) {
        self.limit = limit
    }

    public var body: some View {
        Text(verbatim: "\(limit.used)%")
            .appTextStyle(.monoCaption)
            .foregroundStyle(limit.level == .normal ? theme.colors.inkFaint : limit.level.color(theme.colors))
            .animation(theme.motion.snappy, value: limit.used)
    }
}

public enum ResetTime {
    public static func left(_ limit: UsageLimit, now: Date = .now) -> TimeInterval? {
        guard let resets = limit.resetsAt, resets > now else { return nil }
        return resets.timeIntervalSince(now)
    }

    public static func short(_ left: TimeInterval, locale: Locale = .autoupdatingCurrent) -> String {
        format(left, width: .narrow, locale: locale)
    }

    public static func spoken(_ left: TimeInterval, locale: Locale = .autoupdatingCurrent) -> String {
        format(left, width: .wide, locale: locale)
    }

    private static func format(_ left: TimeInterval, width: Duration.UnitsFormatStyle.UnitWidth, locale: Locale) -> String {
        let minutes = max(1, (left / 60).rounded(.up))
        let (rounded, units): (TimeInterval, Set<Duration.UnitsFormatStyle.Unit>) = switch minutes {
        case (24 * 60)...: ((left / 3600).rounded(.up) * 3600, [.days, .hours])
        case 60...: (minutes * 60, [.hours, .minutes])
        default: (minutes * 60, [.minutes])
        }
        return Duration.seconds(rounded).formatted(.units(allowed: units, width: width).locale(locale))
    }
}
