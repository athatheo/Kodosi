import CoreText
import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

public struct PersonAvatar: View {
    static let ringWidth: CGFloat = 2
    private static let letterScale: CGFloat = 0.38

    @Environment(\.theme) private var theme
    public let name: String
    public var key: String?
    public var size: CGFloat = 28
    public var isSelf = false
    public var ring: Color?
    public var online = false
    public var color: Color?

    public init(
        name: String, key: String? = nil, size: CGFloat = 28, isSelf: Bool = false, ring: Color? = nil, online: Bool = false,
        color: Color? = nil,
    ) {
        self.name = name
        self.key = key
        self.size = size
        self.isSelf = isSelf
        self.ring = ring
        self.online = online
        self.color = color
    }

    static func initials(of name: String) -> String {
        let letters = name.split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined().uppercased()
        return letters.isEmpty ? "·" : letters
    }

    static func letters(size: CGFloat) -> Font {
        .system(size: size * letterScale, weight: .semibold, design: .rounded)
    }

    /// Uses CoreText ink bounds so overlapping avatars adapt to narrow vs. wide initials.
    static func initialsReachRightOfMiddle(of name: String, size: CGFloat) -> CGFloat {
        let points = size * letterScale
        let line = CTLineCreateWithAttributedString(NSAttributedString(
            string: initials(of: name), attributes: [.font: roundedSemibold(points)],
        ))
        let advance = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        return CTLineGetImageBounds(line, nil).maxX - advance / 2
    }

    private static func roundedSemibold(_ points: CGFloat) -> CTFont {
        #if os(macOS)
            let plain = NSFont.systemFont(ofSize: points, weight: .semibold)
            return (plain.fontDescriptor.withDesign(.rounded).flatMap { NSFont(descriptor: $0, size: points) } ?? plain) as CTFont
        #else
            let plain = UIFont.systemFont(ofSize: points, weight: .semibold)
            return (plain.fontDescriptor.withDesign(.rounded).map { UIFont(descriptor: $0, size: points) } ?? plain) as CTFont
        #endif
    }

    private var tint: Color {
        color ?? (isSelf ? theme.colors.accent : PersonTint.color(for: key ?? name))
    }

    public var body: some View {
        Text(Self.initials(of: name))
            .font(Self.letters(size: size))
            .foregroundStyle(isSelf ? theme.colors.onAccent : .white)
            .frame(width: size, height: size)
            .background {
                Circle().fill(LinearGradient(
                    colors: [tint.mix(with: .white, by: 0.18), tint, tint.mix(with: .black, by: 0.16)],
                    startPoint: .topLeading, endPoint: .bottomTrailing,
                ))
            }
            .overlay { Circle().strokeBorder(.white.opacity(0.22), lineWidth: 0.5) }
            .overlay {
                if let ring {
                    Circle().stroke(ring, lineWidth: Self.ringWidth).padding(-Self.ringWidth / 2)
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if online {
                    Circle().fill(theme.colors.ready).frame(width: size * 0.3, height: size * 0.3)
                        .overlay { Circle().stroke(ring ?? theme.colors.surface, lineWidth: 1.5) }
                        .offset(x: 1, y: 1)
                }
            }
            .accessibilityLabel(name)
    }
}

public struct AvatarStack: View {
    @Environment(\.theme) private var theme
    @Environment(\.cardFill) private var cardFill
    public struct Person: Identifiable, Sendable {
        public let id: String
        public let name: String
        public var isSelf = false

        public init(id: String, name: String, isSelf: Bool = false) {
            self.id = id
            self.name = name
            self.isSelf = isSelf
        }
    }

    public let people: [Person]
    public var size: CGFloat = 24
    public var limit = 4
    public var ring: Color?

    public init(people: [Person], size: CGFloat = 24, limit: Int = 4, ring: Color? = nil) {
        self.people = people
        self.size = size
        self.limit = limit
        self.ring = ring
    }

    private var shown: ArraySlice<Person> {
        people.prefix(limit)
    }

    private var overlap: CGFloat {
        let covered = people.count > limit ? shown : shown.dropLast()
        let reach = covered.map { PersonAvatar.initialsReachRightOfMiddle(of: $0.name, size: size) }.max() ?? 0
        return max(0, min(size * 0.28, size / 2 - reach - PersonAvatar.ringWidth))
    }

    public var body: some View {
        let ring = ring ?? cardFill ?? theme.colors.surface
        HStack(spacing: -overlap) {
            ForEach(shown) { person in
                PersonAvatar(name: person.name, key: person.id, size: size, isSelf: person.isSelf, ring: ring)
                    .transition(AnyTransition.pop)
            }
            if people.count > limit {
                Text(verbatim: "+\(people.count - limit)")
                    .font(PersonAvatar.letters(size: size))
                    .foregroundStyle(theme.colors.inkMuted)
                    .frame(width: size, height: size)
                    .background(theme.colors.well, in: Circle())
                    .overlay { Circle().stroke(ring, lineWidth: PersonAvatar.ringWidth).padding(-PersonAvatar.ringWidth / 2) }
            }
        }
        .animation(theme.motion.snappy, value: people.map(\.id))
    }
}

public struct AgentMark: View {
    public enum Activity: Equatable, Sendable { case asleep, awake, working, progress(Int) }

    @Environment(\.theme) private var theme
    public let kind: AgentKind
    public var account: Int?
    public var size: CGFloat = 22
    public var activity: Activity = .awake
    public var root = false

    public init(kind: AgentKind, account: Int? = nil, size: CGFloat = 22, activity: Activity = .awake, root: Bool = false) {
        self.kind = kind
        self.account = account
        self.size = size
        self.activity = activity
        self.root = root
    }

    private var shape: RoundedRectangle {
        RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
    }

    private var asleep: Bool {
        activity == .asleep
    }

    private var tint: Color {
        kind.tint(account: account)
    }

    public var body: some View {
        ZStack {
            shape.fill(LinearGradient(
                colors: asleep
                    ? [theme.colors.raised.mix(with: tint, by: 0.14), theme.colors.raised.mix(with: tint, by: 0.3)]
                    : [tint.mix(with: .white, by: 0.2), tint, tint.mix(with: .black, by: 0.2)],
                startPoint: .topLeading, endPoint: .bottomTrailing,
            ))
            shape.strokeBorder(
                LinearGradient(colors: [.white.opacity(asleep ? 0.12 : 0.4), .clear, .black.opacity(0.18)],
                               startPoint: .topLeading, endPoint: .bottomTrailing),
                lineWidth: max(0.5, size * 0.03),
            )
            light
            glyph.foregroundStyle(asleep ? tint.mix(with: theme.colors.ink, by: 0.35) : .white)
        }
        .frame(width: size, height: size)
        .shadow(color: theme.colors.shadow.opacity(asleep ? 0 : (theme.isDark ? 0.45 : 0.2)), radius: size * 0.1, x: size * 0.03, y: size * 0.07)
        .animation(theme.motion.fade, value: activity)
        .accessibilityElement(children: .ignore)
        .accessibilityHidden(true)
    }

    @ContentBuilder
    private var light: some View {
        let width = max(1.5, size * 0.07)
        switch activity {
        case .working:
            LightRim(onTile: .working, cornerRadius: size * 0.3, lineWidth: width).transition(.opacity)
        case let .progress(percent):
            LightRim(onTile: .progress(Double(percent) / 100), cornerRadius: size * 0.3, lineWidth: width).transition(.opacity)
        case .asleep, .awake:
            EmptyView()
        }
    }

    @ContentBuilder
    private var glyph: some View {
        if let asset = kind.asset {
            Image(asset, bundle: .module).renderingMode(.template).resizable().scaledToFit().frame(width: size * 0.6, height: size * 0.6)
        } else {
            HStack(spacing: size * 0.05) {
                if root {
                    Text(verbatim: "#").font(.system(size: size * 0.46, weight: .heavy, design: .rounded))
                        .foregroundStyle(asleep ? AppTheme.dark.colors.caution.opacity(0.7) : AppTheme.dark.colors.caution)
                } else {
                    Image(icon: .chevronRight).font(.system(size: size * 0.38, weight: .heavy))
                }
                RoundedRectangle(cornerRadius: size * 0.03)
                    .fill(asleep ? theme.colors.accent.opacity(0.6) : theme.colors.accent.mix(with: .white, by: 0.25))
                    .frame(width: size * 0.15, height: size * 0.36)
            }
        }
    }
}

/// The helpers that an agent started and that work now: a small squircle in the agent's color for
/// each, up to three. It stays still, because the agent's own mark carries the light of work.
public struct HelperMarks: View {
    @Environment(\.theme) private var theme
    public let kind: AgentKind
    public var account: Int?
    public let count: Int

    public init(kind: AgentKind, account: Int? = nil, count: Int) {
        self.kind = kind
        self.account = account
        self.count = count
    }

    public var body: some View {
        HStack(spacing: 2) {
            ForEach(0 ..< min(count, 3), id: \.self) { _ in
                RoundedRectangle(cornerRadius: 2, style: .continuous).fill(kind.tint(account: account))
                    .frame(width: 6, height: 6)
                    .transition(AnyTransition.pop)
            }
        }
        .animation(theme.motion.snappy, value: min(count, 3))
        .accessibilityElement()
        .accessibilityLabel(Text("\(count) helpers work", bundle: .module))
        .tip(Text("\(count) helpers work", bundle: .module))
    }
}

public struct StatusSign: View {
    public enum Form: Equatable, Sendable {
        case changed, hand, question, key, done, failed

        public var label: String {
            switch self {
            case .changed: String(localized: "New activity", bundle: .module)
            case .hand: String(localized: "Needs your approval", bundle: .module)
            case .question: String(localized: "Needs your answer", bundle: .module)
            case .key: String(localized: "Needs you to sign in", bundle: .module)
            case .done: String(localized: "Done", bundle: .module)
            case .failed: String(localized: "Failed", bundle: .module)
            }
        }
    }

    @Environment(\.theme) private var theme
    public let form: Form
    public var size: CGFloat = 11
    public var backing: Color?

    public init(form: Form, size: CGFloat = 11, backing: Color? = nil) {
        self.form = form
        self.size = size
        self.backing = backing
    }

    public var body: some View {
        ZStack {
            if let backing {
                Circle().fill(backing)
            }
            glyph.id(form).transition(.asymmetric(insertion: .scale(scale: 0.6).combined(with: .opacity), removal: .opacity))
        }
        .frame(width: size + 5, height: size + 5)
        // A drawn check and a dot have no baseline, so a line of words would carry them on their
        // bottom edge; each form sits where a symbol of its size sits.
        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + size * 0.36 }
        .alignmentGuide(.lastTextBaseline) { $0[VerticalAlignment.center] + size * 0.36 }
        .animation(theme.motion.snappy, value: form)
        .accessibilityElement()
        .accessibilityLabel(Text(form.label))
        .tip(verbatim: form.label)
    }

    @ContentBuilder
    private var glyph: some View {
        switch form {
        case .changed:
            BreathingDot(color: theme.colors.accent, size: size * 0.62)
        case .hand:
            symbol(.wave.fill, theme.colors.accent)
                .symbolEffect(.wiggle.byLayer, options: .nonRepeating, isActive: !theme.motion.reduced)
        case .question:
            symbol(.ask.fill, theme.colors.accent)
        case .key:
            symbol(.key.fill, theme.colors.accent)
        case .done:
            DrawnCheck(lineWidth: max(1.5, size * 0.17)).frame(width: size, height: size)
        case .failed:
            symbol(.warning.fill, theme.colors.caution)
        }
    }

    private func symbol(_ name: KodosiIcon, _ color: Color) -> some View {
        Image(icon: name).font(.system(size: size, weight: .semibold)).foregroundStyle(color)
    }
}

private struct DrawnCheck: View {
    @Environment(\.theme) private var theme
    @State private var drawn = false
    let lineWidth: CGFloat

    var body: some View {
        CheckStroke().trim(from: 0, to: drawn ? 1 : 0)
            .stroke(theme.colors.ready, style: StrokeStyle(lineWidth: lineWidth, lineCap: .round, lineJoin: .round))
            .onAppear {
                withAnimation(theme.motion.fade?.delay(0.1)) { drawn = true }
            }
    }
}

struct CheckStroke: Shape {
    func path(in rect: CGRect) -> Path {
        let unit = min(rect.width, rect.height) / 24
        func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: rect.minX + x * unit, y: rect.minY + y * unit)
        }
        var path = Path()
        path.move(to: point(4.6, 12.8))
        path.addLine(to: point(9.6, 17.6))
        path.addLine(to: point(19.4, 6.8))
        return path
    }
}

public struct IconTile: View {
    @Environment(\.theme) private var theme
    public let symbol: KodosiIcon
    public var tint: Color?
    public var size: CGFloat = 28

    public init(symbol: KodosiIcon, tint: Color? = nil, size: CGFloat = 28) {
        self.symbol = symbol
        self.tint = tint
        self.size = size
    }

    public var body: some View {
        let color = tint ?? theme.colors.accent
        let shape = RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
        Image(icon: symbol)
            .font(.system(size: size * 0.46, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background {
                shape.fill(LinearGradient(
                    colors: [color.mix(with: .white, by: 0.22), color, color.mix(with: .black, by: 0.2)],
                    startPoint: .topLeading, endPoint: .bottomTrailing,
                ))
            }
            .overlay {
                shape.strokeBorder(
                    LinearGradient(colors: [.white.opacity(0.4), .clear, .black.opacity(0.18)], startPoint: .topLeading, endPoint: .bottomTrailing),
                    lineWidth: 0.75,
                )
            }
            .shadow(color: theme.colors.shadow.opacity(theme.isDark ? 0.4 : 0.18), radius: size * 0.08, x: 1, y: 2)
            .accessibilityHidden(true)
    }
}

public struct ProjectSigil: View {
    @Environment(\.theme) private var theme
    public let key: String
    public var size: CGFloat = 28

    public init(key: String, size: CGFloat = 28) {
        self.key = key
        self.size = size
    }

    public var body: some View {
        let tint = ProjectTint.color(for: key)
        let seed = StableHash.value(key)
        let shape = RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
        let gap = size * 0.07
        let inset = size * 0.2
        let cell = (size - inset * 2 - gap) / 2
        ZStack {
            shape.fill(LinearGradient(
                colors: [tint.mix(with: .white, by: 0.16), tint.mix(with: .black, by: 0.08), tint.mix(with: .black, by: 0.34)],
                startPoint: .topLeading, endPoint: .bottomTrailing,
            ))
            VStack(spacing: gap) {
                ForEach(0 ..< 2, id: \.self) { row in
                    HStack(spacing: gap) {
                        ForEach(0 ..< 2, id: \.self) { column in
                            let lit = (seed >> UInt64(row * 2 + column + 3)) & 1 == 1 || row * 2 + column == Int(seed % 4)
                            RoundedRectangle(cornerRadius: cell * 0.28, style: .continuous)
                                .fill(.white.opacity(lit ? 0.92 : 0.28))
                                .frame(width: cell, height: cell)
                        }
                    }
                }
            }
            shape.strokeBorder(
                LinearGradient(colors: [.white.opacity(0.42), .clear, .black.opacity(0.2)], startPoint: .topLeading, endPoint: .bottomTrailing),
                lineWidth: max(0.5, size * 0.03),
            )
        }
        .frame(width: size, height: size)
        .shadow(color: theme.colors.shadow.opacity(theme.isDark ? 0.45 : 0.2), radius: size * 0.1, x: size * 0.03, y: size * 0.07)
        .accessibilityHidden(true)
    }
}

public struct ShareBadge: View {
    @Environment(\.theme) private var theme
    public let project: String?
    public let ring: Color

    public init(project: String?, ring: Color) {
        self.project = project
        self.ring = ring
    }

    public var body: some View {
        RoundedRectangle(cornerRadius: 2.5, style: .continuous)
            .fill(project.map(ProjectTint.color(for:)) ?? theme.colors.inkFaint)
            .frame(width: 8, height: 8)
            .padding(2)
            .background(ring, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
            .accessibilityHidden(true)
    }
}

public struct PlaceGlyph: View {
    public let kind: TerminalPlace.Kind

    public init(kind: TerminalPlace.Kind) {
        self.kind = kind
    }

    public static func symbol(for kind: TerminalPlace.Kind) -> KodosiIcon {
        switch kind {
        case .remote: .server
        case .container, .vm: .repository
        }
    }

    public var body: some View {
        Image(icon: Self.symbol(for: kind)).accessibilityHidden(true)
    }
}

public struct DeviceGlyph: View {
    public let label: String

    public init(label: String) {
        self.label = label
    }

    public static func symbol(for label: String) -> KodosiIcon {
        let lower = label.lowercased()
        if lower.contains("iphone") || lower.contains("ipad") {
            return .phone
        }
        if lower.contains("book") || lower.contains("laptop") || lower.contains("lenovo") || lower.contains("thinkpad") {
            return .laptop
        }
        if lower.contains("studio") || lower.contains("mini") || lower.contains("server") || lower.contains("station") {
            return .server
        }
        if lower.contains("imac") || lower.contains("desktop") {
            return .machines
        }
        return .laptop
    }

    public var body: some View {
        Image(icon: Self.symbol(for: label)).accessibilityHidden(true)
    }
}

public struct KodosiWordmark: View {
    public var size: CGFloat = 17
    public var blinks = true

    public init(size: CGFloat = 17, blinks: Bool = true) {
        self.size = size
        self.blinks = blinks
    }

    public var body: some View {
        HStack(alignment: .top, spacing: size * 0.1) {
            Image("KodosiWordmark", bundle: .module)
                .resizable().interpolation(.high).scaledToFit().frame(height: size * 1.2)
            CursorBlock(width: size * 0.43, height: size * 0.86, blinks: blinks)
                .padding(.top, size * 0.32)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: "Kodosi"))
    }
}

public struct VerifiedSeal: View {
    @Environment(\.theme) private var theme
    let size: CGFloat

    public init(size: CGFloat = 13) {
        self.size = size
    }

    public var body: some View {
        Image(icon: .verified.fill)
            .font(scaled: size, weight: .semibold)
            .foregroundStyle(theme.colors.ready)
            .accessibilityLabel(Text("Verified", bundle: .module))
    }
}

public struct TogetherArt: View {
    @Environment(\.theme) private var theme
    let size: CGFloat
    let ring: Color?

    public init(size: CGFloat = 46, ring: Color? = nil) {
        self.size = size
        self.ring = ring
    }

    public var body: some View {
        let ring = ring ?? theme.colors.surface
        let center = size + 8
        HStack(spacing: -size * 0.22) {
            PersonAvatar(name: "A", key: "art.a", size: size, ring: ring)
            AgentMark(kind: .claude, size: center)
                .overlay { RoundedRectangle(cornerRadius: center * 0.3, style: .continuous).stroke(ring, lineWidth: 3).padding(-1.5) }
                .zIndex(1)
            AgentMark(kind: .shell, size: size)
                .overlay { RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).stroke(ring, lineWidth: 3).padding(-1.5) }
            PersonAvatar(name: "B", key: "art.d", size: size, ring: ring)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityHidden(true)
    }
}
