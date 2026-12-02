import QuartzCore
import SwiftUI

public struct ProgressCaption: View {
    @Environment(\.theme) private var theme
    public let text: String

    public init(text: String) {
        self.text = text
    }

    public var body: some View {
        HStack(spacing: 8) {
            BreathingDot(color: theme.colors.glowOrange)
            Text(text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
        }
    }
}

/// A file on its way to `computer`: a pasted picture without a `name`, or a file with one.
public struct FileNotice: View {
    @Environment(\.theme) private var theme
    #if os(iOS)
        @Environment(\.dynamicTypeSize) private var typeSize
    #endif
    public let name: String?
    public let computer: String
    public let fraction: Double
    public let arrived: Bool

    public init(name: String?, computer: String, fraction: Double, arrived: Bool) {
        self.name = name
        self.computer = computer
        self.fraction = fraction
        self.arrived = arrived
    }

    public var body: some View {
        HStack(spacing: 9) {
            ProgressRing(value: arrived ? 1 : fraction, size: 15, lineWidth: 2.4)
            words.appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                .lineLimit(1).truncationMode(.middle)
            if !arrived {
                Text(fraction, format: .percent.precision(.fractionLength(0)))
                    .appTextStyle(.footnote).monospacedDigit().foregroundStyle(theme.colors.inkMuted)
                    .animation(theme.motion.snappy, value: fraction)
            }
        }
        .padding(.leading, 10).padding(.trailing, 14).controlHeight(34)
        #if os(iOS)
            .padding(.vertical, wraps ? 8 : 0)
            .background {
                if wraps {
                    RaisedBackground(shape: RoundedRectangle(cornerRadius: Radius.lg, style: .continuous), fill: theme.colors.lifted,
                                     elevation: .floating)
                } else {
                    RaisedBackground(shape: Capsule(), fill: theme.colors.lifted, elevation: .floating)
                }
            }
        #else
            .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
        #endif
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("terminal.file")
    }

    private var words: Text {
        switch (name, arrived) {
        case let (name?, true): Text("\(name) sent to \(computer)", bundle: .module)
        case let (name?, false): Text("Sending \(name) to \(computer)", bundle: .module)
        case (nil, true): Text("Picture sent to \(computer)", bundle: .module)
        case (nil, false): Text("Sending picture to \(computer)", bundle: .module)
        }
    }

    #if os(iOS)
        private var wraps: Bool {
            typeSize.isAccessibilitySize
        }
    #endif
}

public struct ReconnectingNotice: View {
    @Environment(\.theme) private var theme
    private let identifier: String

    public init(identifier: String) {
        self.identifier = identifier
    }

    public var body: some View {
        HStack(spacing: 8) {
            BreathingDot(color: theme.colors.glowOrange)
            Text("Reconnecting", bundle: .module).appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
        }
        .padding(.leading, 12).padding(.trailing, 14).controlHeight(34)
        .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(identifier)
        .allowsHitTesting(false)
        .transition(Self.arrival)
    }

    private static var arrival: AnyTransition {
        .opacity.combined(with: .offset(y: -8))
    }
}

public struct ErrorNote: View {
    @Environment(\.theme) private var theme
    public let message: String

    public init(message: String) {
        self.message = message
    }

    public var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Circle().fill(theme.colors.caution).frame(width: 6, height: 6).offset(y: -1).accessibilityHidden(true)
            Text(message).appTextStyle(.footnote).foregroundStyle(theme.colors.ink).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(theme.colors.cautionSoft, in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
    }
}

/// Names a project member whose terminals wait for a friendship, with the step that gets them.
public struct FriendOnlyNote: View {
    @Environment(\.theme) private var theme
    public let name: String
    public let asked: Bool
    public let add: () -> Void

    public init(name: String, asked: Bool, add: @escaping () -> Void) {
        self.name = name
        self.asked = asked
        self.add = add
    }

    public var body: some View {
        HStack(spacing: 10) {
            Image(icon: .friends).font(scaled: 12, weight: .medium).foregroundStyle(theme.colors.inkMuted)
            Text("\(name) shares sessions here with friends only.", bundle: .module)
                .appTextStyle(.footnote).foregroundStyle(theme.colors.ink).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            if asked {
                Text("Request sent", bundle: .module).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            } else {
                Button(action: add) { Text("Add friend", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("project.friendOnly.add")
            }
        }
        .padding(.leading, 12).padding(.trailing, asked ? 12 : 8).padding(.vertical, 7)
        .background(theme.colors.raised, in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("project.friendOnly")
    }
}

public struct NoticePill: View {
    public enum Sign: Equatable {
        case caution
        case status(StatusSign.Form)
    }

    @Environment(\.theme) private var theme
    @State private var expanded = false
    public let message: String
    public var identifier = "notice"
    public var sign: Sign
    public var action: (() -> Void)?
    public var actionTitle: Text
    public let dismiss: () -> Void

    public init(message: String, identifier: String = "notice", sign: Sign = .caution, action: (() -> Void)? = nil,
                actionTitle: Text? = nil, dismiss: @escaping () -> Void)
    {
        self.message = message
        self.identifier = identifier
        self.sign = sign
        self.action = action
        self.actionTitle = actionTitle ?? Text("Try again", bundle: .module)
        self.dismiss = dismiss
    }

    public var body: some View {
        HStack(spacing: 10) {
            switch sign {
            case .caution:
                Circle().fill(theme.colors.caution).frame(width: 7, height: 7).accessibilityHidden(true)
            case let .status(form):
                StatusSign(form: form, size: 12)
            }
            Button { expanded.toggle() } label: {
                Text(message).appTextStyle(.footnote).lineLimit(1).truncationMode(.tail)
            }
            .buttonStyle(.plain)
            .kodosiPopover(isPresented: $expanded, arrowEdge: .bottom) {
                Text(message).appTextStyle(.body).textSelection(.enabled).padding(16).frame(maxWidth: 380)
                    .fixedSize(horizontal: false, vertical: true).popoverSheet()
            }
            if let action {
                Button(action: action) { actionTitle }.buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("\(identifier).action")
            }
            IconButton(title: "Dismiss", bundle: .module, symbol: .close, identifier: "\(identifier).dismiss", size: 22, action: dismiss)
        }
        .foregroundStyle(theme.colors.ink)
        .padding(.leading, sign == .caution ? 14 : 10).padding(.trailing, 6).controlHeight(36)
        #if os(macOS)
            .frame(maxWidth: 520)
            .fixedSize(horizontal: true, vertical: false)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
        #else
            .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
            .frame(maxWidth: 520)
        #endif
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(identifier)
    }
}

public struct EmptyState<Art: View, Actions: View>: View {
    @Environment(\.theme) private var theme
    public let title: LocalizedStringKey
    private let message: Text?

    @ContentBuilder public let art: () -> Art
    @ContentBuilder public let actions: () -> Actions

    public init(
        title: LocalizedStringKey,
        message: LocalizedStringKey? = nil,
        @ContentBuilder art: @escaping () -> Art,
        @ContentBuilder actions: @escaping () -> Actions,
    ) {
        self.title = title
        self.message = message.map { Text($0) }
        self.art = art
        self.actions = actions
    }

    /// An empty state whose message comes in words that are already translated.
    public init(
        title: LocalizedStringKey,
        note: String,
        @ContentBuilder art: @escaping () -> Art,
        @ContentBuilder actions: @escaping () -> Actions,
    ) {
        self.title = title
        message = Text(verbatim: note)
        self.art = art
        self.actions = actions
    }

    public var body: some View {
        VStack(spacing: 18) {
            art().arrive()
            VStack(spacing: 6) {
                Text(title).appTextStyle(.headline).foregroundStyle(theme.colors.ink)
                if let message {
                    message.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .multilineTextAlignment(.center).frame(maxWidth: 300)
                }
            }.arrive(delay: 0.05)
            HStack(spacing: 8) { actions() }.arrive(delay: 0.1)
        }
        .padding(28)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

public struct SkeletonBlock: View {
    @Environment(\.theme) private var theme
    public var width: CGFloat?
    public var height: CGFloat = 10
    public var radius: CGFloat = 5

    public init(width: CGFloat? = nil, height: CGFloat = 10, radius: CGFloat = 5) {
        self.width = width
        self.height = height
        self.radius = radius
    }

    public var body: some View {
        RoundedRectangle(cornerRadius: radius, style: .continuous)
            .fill(theme.colors.ink.opacity(0.07))
            .frame(width: width, height: height)
            .frame(maxWidth: width == nil ? .infinity : nil)
            .overlay {
                if !theme.motion.reduced {
                    LayerArt(setup: Sweep(color: theme.colors.ink.opacity(0.08), radius: radius), draw: Sweep.draw)
                }
            }
    }
}

struct Sweep: Hashable {
    let color: Color
    let radius: CGFloat

    @MainActor
    static func draw(_ sweep: Sweep, _ canvas: LayerCanvas) {
        canvas.layer.cornerRadius = sweep.radius
        canvas.layer.cornerCurve = .continuous
        canvas.layer.masksToBounds = true
        let light = canvas.color(sweep.color)
        let band = CAGradientLayer()
        band.colors = [light.copy(alpha: 0) ?? light, light, light.copy(alpha: 0) ?? light]
        band.startPoint = CGPoint(x: 0, y: 0.5)
        band.endPoint = CGPoint(x: 1, y: 0.5)
        let width = canvas.size.width * 0.6
        canvas.place(band, CGRect(x: -width, y: 0, width: width, height: canvas.size.height))
        let pass = CABasicAnimation(keyPath: "position.x")
        pass.fromValue = -width / 2
        pass.toValue = canvas.size.width + width / 2
        pass.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        band.add(pass.looping(period: 1.5), forKey: "sweep")
    }
}

public struct DashedSlot<Content: View>: View {
    @Environment(\.theme) private var theme
    @State private var hovered = false
    public var radius: CGFloat = Radius.xl

    @ContentBuilder public let content: () -> Content

    public init(radius: CGFloat = Radius.xl, @ContentBuilder content: @escaping () -> Content) {
        self.radius = radius
        self.content = content
    }

    public var body: some View {
        content()
            .background {
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    .fill(theme.colors.accent.opacity(hovered ? 0.07 : 0))
            }
            .overlay {
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    .strokeBorder(
                        hovered ? theme.colors.accent.opacity(0.7) : theme.colors.inkFaint.opacity(0.5),
                        style: StrokeStyle(lineWidth: 1.2, dash: [5, 5]),
                    )
            }
            .contentShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
    }
}

public struct SessionStateCard<Actions: View>: View {
    @Environment(\.theme) private var theme
    let symbol: KodosiIcon?
    let title: String
    let message: String?
    let working: Bool
    @ContentBuilder let actions: () -> Actions

    public init(symbol: KodosiIcon?, title: String, message: String?, working: Bool, @ContentBuilder actions: @escaping () -> Actions) {
        self.symbol = symbol
        self.title = title
        self.message = message
        self.working = working
        self.actions = actions
    }

    public var body: some View {
        VStack(spacing: 14) {
            if let symbol {
                Image(icon: symbol)
                    .font(.system(size: 20, weight: .medium))
                    .foregroundStyle(theme.colors.inkMuted)
                    .frame(width: 48, height: 48)
                    .well(Radius.lg)
            } else {
                CursorBlock(width: 12, height: 22)
            }
            VStack(spacing: 5) {
                Text(title).appTextStyle(.headline).foregroundStyle(theme.colors.ink).shimmer(working)
                if let message {
                    Text(message).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .multilineTextAlignment(.center).frame(maxWidth: 320).textSelection(.enabled)
                }
            }
            actions()
        }
        .padding(20)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .contain)
    }
}
