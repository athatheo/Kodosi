import KodosiBridge
import SwiftUI

public struct ComputerCaption: View {
    let title: String
    let system: ComputerPower.System?
    let ownerName: String?
    let ownerKey: String?
    let away: Bool
    let size: CGFloat
    let style: AppTextStyle

    public init(title: String, system: ComputerPower.System?, ownerName: String? = nil, ownerKey: String? = nil, away: Bool = false,
                size: CGFloat = 13, style: AppTextStyle = .caption)
    {
        self.title = title
        self.system = system
        self.ownerName = ownerName
        self.ownerKey = ownerKey
        self.away = away
        self.size = size
        self.style = style
    }

    public var body: some View {
        if let ownerName {
            PersonAvatar(name: ownerName, key: ownerKey, size: size)
        } else {
            Image(icon: .computer(system)).font(.system(size: size * 9 / 13, weight: .semibold)).frame(width: size)
        }
        Text(title).appTextStyle(style).lineLimit(1).layoutPriority(1)
        if away {
            Image(icon: .offline).font(.system(size: size * 8 / 13, weight: .bold))
                .accessibilityRepresentation { Text("Offline", bundle: .module) }
        }
    }
}

public struct SessionLocation: View {
    @Environment(\.theme) private var theme
    let host: String?
    let system: ComputerPower.System?
    let glyph: KodosiIcon
    let name: String?

    public init(host: String?, system: ComputerPower.System?, glyph: KodosiIcon, name: String?) {
        self.host = host
        self.system = system
        self.glyph = glyph
        self.name = name
    }

    public var body: some View {
        HStack(spacing: 4) {
            if let host {
                Image(icon: .computer(system)).font(scaled: 9.5, weight: .semibold)
                Text(host).lineLimit(1)
            }
            if host != nil, name != nil {
                Image(icon: .chevronRight).font(scaled: 11, weight: .medium)
                    .foregroundStyle(theme.colors.inkFaint).padding(.horizontal, 1)
            }
            if let name {
                HStack(spacing: 4) {
                    Image(icon: glyph).font(scaled: 9.5, weight: .semibold)
                    Text(name).lineLimit(1).truncationMode(.middle)
                }
                .foregroundStyle(theme.colors.ink.mix(with: theme.colors.inkMuted, by: 0.35))
                // A stack offers its two names equal widths, which cuts the wider one at the line's own width.
                .layoutPriority(1)
            }
        }
        .appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(label))
    }

    private var label: String {
        switch (host, name) {
        case let (host?, name?): String(localized: "\(name) on \(host)", bundle: .module)
        case let (host?, nil): host
        case let (nil, name?): name
        case (nil, nil): ""
        }
    }
}

public struct BranchChangesKey: View {
    @Environment(\.theme) private var theme
    let changes: BranchChanges
    let show: () -> Void

    public static var title: String {
        String(localized: "Show the changes", bundle: .module)
    }

    public init(changes: BranchChanges, show: @escaping () -> Void) {
        self.changes = changes
        self.show = show
    }

    public var body: some View {
        Button(action: show) {
            GhostKeyFace {
                Text(verbatim: "+\(changes.added) \u{2212}\(changes.removed)")
                    .appTextStyle(.caption).monospacedDigit().lineLimit(1)
                    .foregroundStyle(theme.colors.inkMuted)
            }
        }
        .buttonStyle(.plain)
        .fixedSize()
        .help(Self.title)
        .accessibilityLabel(Text("Lines added: \(changes.added). Lines removed: \(changes.removed).", bundle: .module))
        .accessibilityHint(Text("Shows the changes on the canvas", bundle: .module))
    }
}

public struct ActionsKey: View {
    @Environment(\.theme) private var theme
    let lit: Bool

    public init(lit: Bool) {
        self.lit = lit
    }

    public var body: some View {
        Image(icon: .menu)
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(theme.colors.accentStrong)
            .frame(width: 26, height: 26)
            .background {
                if lit {
                    BezelBackground(
                        shape: RoundedRectangle(cornerRadius: Radius.xs, style: .continuous),
                        fill: theme.colors.accentSoft,
                        bezel: .quiet,
                    )
                }
            }
            .contentShape(Rectangle())
    }
}

public struct GhostKeyFace<Content: View>: View {
    @Environment(\.theme) private var theme
    @Environment(\.bezelPressed) private var pressed
    let lit: Bool
    let content: Content

    public init(lit: Bool = false, @ContentBuilder content: () -> Content) {
        self.lit = lit
        self.content = content()
    }

    private var shown: Bool {
        #if os(iOS)
            lit || pressed
        #else
            lit
        #endif
    }

    public var body: some View {
        content.padding(.horizontal, 6).controlHeight(24)
            .background {
                if shown {
                    RoundedRectangle(cornerRadius: Radius.xs, style: .continuous).fill(theme.buttonFace(lit: true))
                }
            }
            .padding(.horizontal, -6)
            .contentShape(Rectangle())
    }
}
