import SwiftUI

public struct WellTextFieldStyle: @preconcurrency TextFieldStyle {
    #if os(iOS)
        private static let height = KodosiButtonStyle.Size.regular.height
        public static let radius = KodosiButtonStyle.Size.regular.radius
    #else
        private static let height: CGFloat = 34
        public static let radius = Radius.md
    #endif

    @Environment(\.theme) private var theme
    @FocusState private var focused: Bool
    public var radius: CGFloat
    public var compact = false

    public init(radius: CGFloat = Self.radius, compact: Bool = false) {
        self.radius = radius
        self.compact = compact
    }

    @MainActor
    public func _body(configuration: TextField<Self._Label>) -> some View {
        configuration
            .textFieldStyle(.plain)
            .appTextStyle(compact ? .footnote : .body)
        #if os(iOS)
            .foregroundStyle(theme.colors.ink)
            .tint(theme.colors.accent)
            .padding(.vertical, compact ? 6 : 8)
        #endif
            .focused($focused)
            .padding(.horizontal, compact ? 10 : 12)
            .frame(minHeight: compact ? KodosiButtonStyle.Size.small.height : Self.height)
            .well(radius)
            .overlay {
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    .strokeBorder(theme.colors.accent.opacity(focused ? 0.55 : 0), lineWidth: 1.5)
            }
            .animation(theme.motion.hover, value: focused)
    }
}

public struct KodosiSwitchStyle: ToggleStyle {
    #if os(iOS)
        private static let track = CGSize(width: 46, height: 28)
    #else
        private static let track = CGSize(width: 36, height: 21)
    #endif

    @Environment(\.theme) private var theme

    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        let track = Self.track
        Button { configuration.isOn.toggle() } label: {
            HStack(spacing: 12) {
                configuration.label.appTextStyle(.body).foregroundStyle(theme.colors.ink)
                Spacer(minLength: 12)
                Capsule()
                    .fill((configuration.isOn ? theme.colors.accent : theme.colors.well).shadow(.inner(
                        color: theme.colors.shadow.opacity(theme.isDark ? 0.45 : 0.12), radius: 2, y: 1,
                    )))
                    .frame(width: track.width, height: track.height)
                    .overlay(alignment: configuration.isOn ? .trailing : .leading) {
                        Circle().fill(.white)
                            .shadow(color: .black.opacity(0.25), radius: 1.5, y: 1)
                            .frame(width: track.height - 4, height: track.height - 4).padding(2)
                    }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .animation(theme.motion.snappy, value: configuration.isOn)
        }
        .buttonStyle(.plain)
        .frame(maxWidth: .infinity)
        .accessibilityValue(Text(configuration.isOn ? "On" : "Off", bundle: .module))
        .accessibilityAddTraits(configuration.isOn ? [.isSelected] : [])
    }
}

/// A box that a person ticks, with its words beside it.
public struct TickStyle: ToggleStyle {
    @Environment(\.theme) private var theme

    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            HStack(spacing: 9) {
                TickBox(ticked: configuration.isOn)
                configuration.label.appTextStyle(.body).foregroundStyle(theme.colors.ink)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityValue(Text(configuration.isOn ? "On" : "Off", bundle: .module))
        .accessibilityAddTraits(configuration.isOn ? [.isToggle, .isSelected] : .isToggle)
    }
}

struct TickBox: View {
    @Environment(\.theme) private var theme
    let ticked: Bool

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5, style: .continuous)
        ZStack {
            if ticked {
                BezelBackground(shape: shape, fill: theme.colors.accent)
            } else {
                shape.fill(theme.colors.well.mix(with: .black, by: theme.isDark ? 0.3 : 0.06))
                    .overlay { shape.strokeBorder(theme.colors.inkFaint, lineWidth: 1.5) }
            }
            CheckStroke().trim(from: 0, to: ticked ? 1 : 0)
                .stroke(theme.colors.onAccent, style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                .padding(1)
        }
        .frame(width: 20, height: 20)
        .animation(theme.motion.fade, value: ticked)
    }
}

public struct KodosiStepper: View {
    @Environment(\.theme) private var theme
    public let title: LocalizedStringKey
    @Binding public var value: Int
    public let range: ClosedRange<Int>
    public var step = 1

    public init(title: LocalizedStringKey, value: Binding<Int>, range: ClosedRange<Int>, step: Int = 1) {
        self.title = title
        _value = value
        self.range = range
        self.step = step
    }

    public var body: some View {
        HStack(spacing: 2) {
            IconButton(title: "Decrease", bundle: .module, symbol: .remove, identifier: "stepper.decrease", size: 26) {
                value = max(range.lowerBound, value - step)
            }.disabled(value <= range.lowerBound)
            Text(value.formatted()).appTextStyle(.subhead).monospacedDigit()
                .foregroundStyle(theme.colors.ink)
                .frame(minWidth: 52)
            IconButton(title: "Increase", bundle: .module, symbol: .add, identifier: "stepper.increase", size: 26) {
                value = min(range.upperBound, value + step)
            }.disabled(value >= range.upperBound)
        }
        .padding(3)
        .wellCapsule()
        .animation(theme.motion.snappy, value: value)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(title))
    }
}

public struct MenuRow: View {
    @Environment(\.theme) private var theme
    @State private var hovered = false
    public let title: String
    public var symbol: KodosiIcon?
    public var detail: String?
    public var selected = false
    public var destructive = false
    /// Lights the row that the arrow keys of its list reached, in place of the row under the pointer.
    public var highlighted: Bool?

    public init(
        title: String, symbol: KodosiIcon? = nil, detail: String? = nil, selected: Bool = false, destructive: Bool = false,
        highlighted: Bool? = nil,
    ) {
        self.title = title
        self.symbol = symbol
        self.detail = detail
        self.selected = selected
        self.destructive = destructive
        self.highlighted = highlighted
    }

    public var body: some View {
        HStack(spacing: 10) {
            if let symbol {
                Image(icon: symbol).font(scaled: 12, weight: .semibold)
                    .foregroundStyle(destructive ? theme.colors.danger : theme.colors.inkMuted).frame(width: 18)
            }
            Text(title).appTextStyle(.body).foregroundStyle(destructive ? theme.colors.danger : theme.colors.ink).lineLimit(1)
            Spacer(minLength: 8)
            if let detail {
                Text(detail).appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
            }
            if selected {
                Image(icon: .check).font(scaled: 11, weight: .bold).foregroundStyle(theme.colors.accentStrong)
                    .transition(AnyTransition.pop)
            }
        }
        .padding(.horizontal, 10)
        .frame(minHeight: 32)
        .menuRowFace(lit: highlighted ?? hovered)
        .onHover { hovered = $0 }
    }
}

public struct MenuPicker<Value: Hashable>: View {
    @Environment(\.theme) private var theme
    #if os(macOS)
        @State private var expanded = false
    #endif
    public let title: LocalizedStringKey
    @Binding public var selection: Value
    public let values: [Value]
    public let label: (Value) -> String
    public var identifier = "picker"

    public init(
        title: LocalizedStringKey,
        selection: Binding<Value>,
        values: [Value],
        label: @escaping (Value) -> String, identifier: String = "picker",
    ) {
        self.title = title
        _selection = selection
        self.values = values
        self.label = label
        self.identifier = identifier
    }

    public var body: some View {
        #if os(macOS)
            Button { expanded.toggle() } label: { face }
                .buttonStyle(.kodosi(.secondary))
                .accessibilityLabel(Text(title)).accessibilityValue(label(selection)).accessibilityIdentifier(identifier)
                .kodosiPopover(isPresented: $expanded, arrowEdge: .bottom) {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 1) {
                            ForEach(values.enumerated(), id: \.offset) { _, value in
                                Button { selection = value; expanded = false } label: {
                                    MenuRow(title: label(value), selected: value == selection)
                                }.buttonStyle(.plain)
                            }
                        }.padding(6)
                    }
                    .frame(minWidth: 200, maxHeight: 352)
                    .popoverSheet()
                }
        #else
            Menu {
                Picker(selection: $selection) {
                    ForEach(values.enumerated(), id: \.offset) { _, value in
                        Text(verbatim: label(value)).tag(value)
                    }
                } label: {
                    Text(title)
                }
            } label: {
                face
            }
            .menuStyle(.button)
            .buttonStyle(.kodosi(.secondary, size: .small))
            .accessibilityLabel(Text(title)).accessibilityValue(label(selection)).accessibilityIdentifier(identifier)
        #endif
    }

    private var face: some View {
        HStack(spacing: 8) {
            Text(label(selection)).lineLimit(1)
            Image(icon: .chevrons).font(scaled: 9, weight: .bold).foregroundStyle(theme.colors.inkFaint)
        }
    }
}
