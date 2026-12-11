import KodosiBridge
import SwiftUI

enum CanvasBar {
    #if os(iOS)
        static let key: CGFloat = 40
    #else
        static let key: CGFloat = 26
    #endif
}

struct BrowserAdblockKey: View {
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled
    let adblock: BrowserWindow.Adblock
    let blocked: Int
    let address: String
    let size: CGFloat
    let onChange: (_ enabled: Bool, _ site: Bool) -> Void
    @State private var open = false
    @State private var hovered = false
    @State private var hoveringOff = false

    private enum Mode {
        case blocking, paused, off
    }

    private var mode: Mode {
        if !adblock.enabled {
            return .off
        }
        return adblock.paused ? .paused : .blocking
    }

    private var host: String? {
        guard let url = URL(string: address),
              let scheme = url.scheme?.lowercased(),
              scheme == "http" || scheme == "https",
              let raw = url.host(percentEncoded: false)?.trimmingCharacters(in: CharacterSet(charactersIn: ".")).lowercased(),
              !raw.isEmpty
        else { return nil }
        return raw
    }

    private var badge: String? {
        guard mode == .blocking, blocked > 0 else { return nil }
        return blocked > 99 ? "99+" : "\(blocked)"
    }

    private var icon: KodosiIcon {
        switch mode {
        case .blocking: open ? .shield.fill : .shield
        case .paused, .off: open ? .shieldOff.fill : .shieldOff
        }
    }

    private var iconColor: Color {
        guard isEnabled else { return theme.colors.inkFaint.opacity(0.45) }
        switch mode {
        case .blocking: return open ? theme.colors.accentStrong : hovered ? theme.colors.ink : theme.colors.inkMuted
        case .paused: return theme.colors.caution
        case .off: return open || hovered ? theme.colors.inkMuted : theme.colors.inkFaint
        }
    }

    private var keyWidth: CGFloat {
        guard badge != nil else { return size }
        let extra = blocked > 99 ? size * 0.38 : size * 0.27
        return size + extra
    }

    private var statusText: String {
        switch mode {
        case .blocking where blocked > 0: String(localized: "\(blocked) blocked", bundle: .module)
        case .blocking: String(localized: "Nothing blocked", bundle: .module)
        case .paused: String(localized: "Paused on this site", bundle: .module)
        case .off: String(localized: "Off everywhere", bundle: .module)
        }
    }

    var body: some View {
        Button { open.toggle() } label: { face }
            .buttonStyle(PressScaleStyle())
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
            .animation(theme.motion.snappy, value: open)
            .animation(theme.motion.snappy, value: badge)
            .tip(Text("Ad blocking", bundle: .module))
            .accessibilityLabel(Text("Ad blocking", bundle: .module))
            .accessibilityValue(Text(statusText))
            .accessibilityIdentifier("canvas.browser.adblock")
            .kodosiPopover(isPresented: $open, arrowEdge: .bottom, alignment: .trailing) {
                popover
            }
    }

    private var face: some View {
        let shape = RoundedRectangle(cornerRadius: min(Radius.md, size * 0.32), style: .continuous)
        let badgeHeight = max(11, size * 0.42)
        let badgeRadius = max(3, badgeHeight * 0.28)
        let cutoutGap = max(1.3, size * 0.05)
        let badgeTrailing = max(2.5, size * 0.095)
        let badgeBottom = max(2, size * 0.075)
        let shieldOffset: CGFloat = badge == nil ? 0 : -(keyWidth - size) * 0.40
        return ZStack {
            ZStack {
                Image(icon: icon)
                    .font(.system(size: size * 0.46, weight: .semibold))
                    .foregroundStyle(iconColor)
                    .offset(x: shieldOffset, y: badge == nil ? 0 : -0.5)
                if let badge {
                    badgeView(badge, height: badgeHeight, radius: badgeRadius)
                        .hidden()
                        .padding(-cutoutGap)
                        .background {
                            RoundedRectangle(cornerRadius: badgeRadius + cutoutGap, style: .continuous).fill(.black)
                        }
                        .blendMode(.destinationOut)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                        .padding(.trailing, badgeTrailing)
                        .padding(.bottom, badgeBottom)
                }
            }
            .compositingGroup()
            if let badge {
                badgeView(badge, height: badgeHeight, radius: badgeRadius)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                    .padding(.trailing, badgeTrailing)
                    .padding(.bottom, badgeBottom)
            }
        }
        .frame(width: keyWidth, height: size)
        .background {
            if open {
                RaisedBackground(shape: shape, fill: theme.colors.raised, elevation: .resting).transition(.opacity)
            } else if hovered, isEnabled {
                BezelBackground(shape: shape, fill: theme.buttonFace(lit: true), bezel: .quiet).transition(.opacity)
            }
        }
        .touchTarget(shape)
    }

    private func badgeView(_ text: String, height: CGFloat, radius: CGFloat) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        let fill = open ? theme.colors.accent : theme.colors.lifted
        let ink = open ? theme.colors.onAccent : theme.colors.ink
        return Text(text)
            .font(.system(size: max(8.5, size * 0.32), weight: .bold).monospacedDigit())
            .foregroundStyle(ink)
            .padding(.horizontal, max(3, size * 0.11))
            .frame(minWidth: height, minHeight: height, maxHeight: height)
            .background {
                shape.fill(fill)
                if !open {
                    shape.strokeBorder(theme.colors.hairline, lineWidth: 0.5)
                }
            }
    }

    private var popover: some View {
        let host = host
        let title = mode == .off ? String(localized: "Ad blocking", bundle: .module) : (host ?? String(localized: "Ad blocking", bundle: .module))
        let siteMode = adblock.enabled && host != nil
        let tileFill: Color = switch mode {
        case .blocking: theme.colors.readySoft
        case .paused: theme.colors.cautionSoft
        case .off: theme.colors.well
        }
        let tileInk: Color = switch mode {
        case .blocking: theme.colors.ready
        case .paused: theme.colors.caution
        case .off: theme.colors.inkFaint
        }
        let tileIcon: KodosiIcon = switch mode {
        case .blocking: .shield.fill
        case .paused: .shieldOff.fill
        case .off: .shieldOff
        }
        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Image(icon: tileIcon)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(tileInk)
                    .frame(width: 28, height: 28)
                    .background(tileFill, in: RoundedRectangle(cornerRadius: Radius.sm, style: .continuous))
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                        .appTextStyle(.footnote).fontWeight(.semibold)
                        .foregroundStyle(theme.colors.ink)
                        .lineLimit(1).truncationMode(.middle)
                    Text(statusText)
                        .appTextStyle(.caption).monospacedDigit()
                        .foregroundStyle(mode == .paused ? theme.colors.caution : theme.colors.inkMuted)
                }
                Spacer(minLength: 0)
            }
            Toggle(isOn: Binding(
                get: { siteMode ? !adblock.paused : adblock.enabled },
                set: { onChange($0, siteMode) },
            )) {
                Text(siteMode
                    ? String(localized: "Block on this site", bundle: .module)
                    : String(localized: "Block ads and trackers", bundle: .module))
                    .appTextStyle(.footnote).fontWeight(.medium)
                    .foregroundStyle(theme.colors.ink)
            }
            .toggleStyle(KodosiSwitchStyle())
            .padding(.horizontal, 12).padding(.vertical, 9)
            .background {
                RaisedBackground(
                    shape: RoundedRectangle(cornerRadius: Radius.md, style: .continuous),
                    fill: theme.colors.lifted,
                    elevation: .resting,
                )
            }
            .accessibilityIdentifier(siteMode ? "canvas.browser.adblock.site" : "canvas.browser.adblock.global")
            if host != nil {
                Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                HStack(spacing: 8) {
                    if adblock.enabled {
                        Button {
                            onChange(false, false)
                        } label: {
                            Text("Turn off everywhere", bundle: .module)
                                .appTextStyle(.caption).fontWeight(.medium)
                                .foregroundStyle(hoveringOff ? theme.colors.ink : theme.colors.inkMuted)
                        }
                        .buttonStyle(.plain)
                        .onHover { hoveringOff = $0 }
                        .accessibilityIdentifier("canvas.browser.adblock.offEverywhere")
                    }
                    Spacer(minLength: 0)
                    Text("Reloads page", bundle: .module)
                        .appTextStyle(.caption)
                        .foregroundStyle(theme.colors.inkFaint)
                }
            }
        }
        .padding(14)
        .frame(width: 264)
        .fixedSize(horizontal: false, vertical: true)
    }
}

struct SharedBrowserKey: View {
    @Environment(\.theme) private var theme
    let height: CGFloat

    static var explanation: String {
        String(localized: "This session is shared, so its browser has its own sign-ins, apart from yours. Everyone in the session uses them.",
               bundle: .module)
    }

    var body: some View {
        ExplainedKey(words: Self.explanation) {
            HStack(spacing: 4) {
                Image(icon: .shared.fill).font(scaled: 9, weight: .semibold)
                Text("Shared", bundle: .module)
            }
            .appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.inkMuted)
            .padding(.horizontal, 9).frame(height: height)
            .background(Capsule().fill(theme.colors.ink.opacity(0.06)))
            .contentShape(Capsule())
        }
        .accessibilityLabel(Text("Shared", bundle: .module))
        .accessibilityHint(Text(Self.explanation))
        .accessibilityIdentifier("canvas.browser.shared")
    }
}

struct ExplainedKey<Face: View>: View {
    @Environment(\.theme) private var theme
    let words: String
    @ContentBuilder let face: Face
    @State private var explaining = false

    var body: some View {
        Button { explaining.toggle() } label: { face }
            .buttonStyle(PressScaleStyle())
            .help(words)
            .popover(isPresented: $explaining) {
                Text(words).appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                    .fixedSize(horizontal: false, vertical: true).frame(width: 260).padding(14)
                    .presentationCompactAdaptation(.popover)
            }
    }
}
