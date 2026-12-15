import KodosiBridge
import SwiftUI

public struct ProjectDayDivider: View {
    #if os(iOS)
        private static let height: CGFloat = 22
        private static let top: CGFloat = 16
    #else
        private static let height: CGFloat = 20
        private static let top: CGFloat = 14
    #endif

    @Environment(\.theme) private var theme
    let date: Date

    public init(date: Date) {
        self.date = date
    }

    public var body: some View {
        Text(ProjectDates.day(date))
            .appTextStyle(.caption)
            .foregroundStyle(theme.colors.inkFaint)
            .padding(.horizontal, 10)
            .frame(minHeight: Self.height)
            .background(theme.colors.ink.opacity(0.06), in: Capsule())
            .frame(maxWidth: .infinity)
            .padding(.top, Self.top)
            .padding(.bottom, 4)
            .accessibilityAddTraits(.isHeader)
    }
}

public struct ProjectMessageFace: View {
    let message: ProjectMessage
    let terminal: RuntimeSession?

    public init(message: ProjectMessage, terminal: RuntimeSession?) {
        self.message = message
        self.terminal = terminal
    }

    public var body: some View {
        if message.agent != nil {
            AgentMark(
                kind: AgentKind(agentName: message.agent, program: terminal?.program), size: 28,
                activity: terminal?.mark(rested: .awake) ?? .awake,
            )
        } else {
            PersonAvatar(name: message.authorName, key: message.authorId, size: 28)
        }
    }
}

public struct ProjectMessageAuthor: View {
    @Environment(\.theme) private var theme
    let message: ProjectMessage
    let handle: String?

    public init(message: ProjectMessage, handle: String?) {
        self.message = message
        self.handle = handle
    }

    public var body: some View {
        Text(message.agent ?? message.authorName)
            .appTextStyle(.subhead)
            .foregroundStyle(theme.colors.ink)
            .lineLimit(1)
        if message.agent != nil {
            Text("for \(message.authorName)", bundle: .module)
                .appTextStyle(.caption)
                .fontWeight(.regular)
                .foregroundStyle(theme.colors.inkFaint)
                .lineLimit(1)
        } else if let handle {
            Text(verbatim: "@\(handle)")
                .appTextStyle(.caption)
                .fontWeight(.regular)
                .foregroundStyle(theme.colors.inkFaint)
                .lineLimit(1)
        }
    }
}

public struct ProjectMessageTime: View {
    @Environment(\.theme) private var theme
    let date: Date
    let pending: Bool

    public init(date: Date, pending: Bool = false) {
        self.date = date
        self.pending = pending
    }

    public var body: some View {
        Group {
            if pending {
                Image(icon: .clock).accessibilityLabel(Text("waiting", bundle: .module))
            } else {
                Text(date, format: .dateTime.hour().minute())
            }
        }
        .appTextStyle(.caption2)
        .foregroundStyle(theme.colors.inkFaint)
    }
}

public struct ProjectMessageBody: View {
    #if os(iOS)
        private static let lineSpacing: CGFloat = 2
    #else
        private static let lineSpacing: CGFloat = 2.5
    #endif

    @Environment(\.theme) private var theme
    let text: String
    let targets: [ProjectMention]

    public init(text: String, targets: [ProjectMention]) {
        self.text = text
        self.targets = targets
    }

    public var body: some View {
        ProjectMessageText(text: text, targets: targets)
            .appTextStyle(.body)
            .lineSpacing(Self.lineSpacing)
            .foregroundStyle(theme.colors.ink)
            .tint(theme.colors.accentStrong)
        #if os(macOS)
            .textSelection(.enabled)
        #endif
    }
}

public struct ProjectBubble: InsettableShape {
    private var inset: CGFloat = 0

    public init() {}

    public func inset(by amount: CGFloat) -> Self {
        var copy = self
        copy.inset += amount
        return copy
    }

    public func path(in rect: CGRect) -> Path {
        UnevenRoundedRectangle(
            topLeadingRadius: max(0, 14 - inset),
            bottomLeadingRadius: max(0, 14 - inset),
            bottomTrailingRadius: max(0, 4 - inset),
            topTrailingRadius: max(0, 14 - inset),
            style: .continuous,
        )
        .path(in: rect.insetBy(dx: inset, dy: inset))
    }
}

public struct ProjectSessionChip: View {
    #if os(iOS)
        private static let spacing: CGFloat = 5
        private static let inset: CGFloat = 8
        private static let height: CGFloat = 22
    #else
        private static let spacing: CGFloat = 4
        private static let inset: CGFloat = 7
        private static let height: CGFloat = 18
    #endif

    @Environment(\.theme) private var theme
    #if os(iOS)
        @ScaledMetric(relativeTo: .caption) private var glyph: CGFloat = 9
    #else
        private let glyph: CGFloat = 8
    #endif
    let name: String
    let sign: StatusSign.Form?

    public init(name: String, sign: StatusSign.Form? = nil) {
        self.name = name
        self.sign = sign
    }

    public var body: some View {
        HStack(spacing: Self.spacing) {
            Image(icon: .terminal).font(scaled: glyph, weight: .bold)
            Text(name).lineLimit(1)
            if let sign {
                StatusSign(form: sign, size: 9)
            }
        }
        .appTextStyle(.caption)
        .foregroundStyle(theme.colors.inkMuted)
        .padding(.horizontal, Self.inset)
        .frame(minHeight: Self.height)
        .background(theme.colors.ink.opacity(0.08), in: Capsule())
    }
}

public extension View {
    func projectBubble() -> some View {
        modifier(ProjectBubbleFill())
    }

    func projectMention(_ mentioned: Bool) -> some View {
        modifier(ProjectMentionTint(mentioned: mentioned))
    }
}

private struct ProjectBubbleFill: ViewModifier {
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background { RaisedBackground(shape: ProjectBubble(), fill: theme.colors.lifted, elevation: .resting) }
    }
}

private struct ProjectMentionTint: ViewModifier {
    @Environment(\.theme) private var theme
    let mentioned: Bool

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, mentioned ? 8 : 0)
            .padding(.vertical, mentioned ? 6 : 0)
            .background {
                if mentioned {
                    RoundedRectangle(cornerRadius: Radius.md, style: .continuous).fill(theme.colors.accentSoft.opacity(0.6))
                }
            }
    }
}
