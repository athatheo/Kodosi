import SwiftUI

public struct ComposerStack<Content: View>: View {
    @Environment(\.verticalSizeClass) private var height
    private let spacing: CGFloat
    private let content: Content

    public init(spacing: CGFloat = 8, @ContentBuilder content: () -> Content) {
        self.spacing = spacing
        self.content = content()
    }

    public var body: some View {
        let layout = height == .compact
            ? AnyLayout(HStackLayout(spacing: spacing))
            : AnyLayout(VStackLayout(alignment: .leading, spacing: spacing))
        layout { content }
    }
}

struct ComposerChoices<Content: View>: View {
    @Environment(\.verticalSizeClass) private var height
    @ContentBuilder let content: Content

    var body: some View {
        SteadyScrollView { content }
            .scrollBounceBehavior(.basedOnSize)
            .frame(maxWidth: height == .compact ? 228 : nil, maxHeight: height == .compact ? 64 : 195)
            .fixedSize(horizontal: false, vertical: true)
    }
}

public extension View {
    func composerField(focused: Bool) -> some View {
        modifier(ComposerField(focused: focused))
    }
}

private struct ComposerField: ViewModifier {
    @Environment(\.theme) private var theme
    let focused: Bool

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: 20, style: .continuous)
        content
            .padding(5)
            .background { RaisedBackground(shape: shape, fill: theme.colors.lifted, elevation: focused ? .lifted : .resting) }
    }
}

public struct SendKey: View {
    @Environment(\.theme) private var theme
    let enabled: Bool
    let working: Bool
    let size: CGFloat
    let action: () -> Void

    public init(enabled: Bool, working: Bool = false, size: CGFloat = 30, action: @escaping () -> Void) {
        self.enabled = enabled
        self.working = working
        self.size = size
        self.action = action
    }

    public var body: some View {
        let shape = Circle()
        Button(action: action) {
            Image(icon: .send).font(.system(size: (size * 0.43).rounded(), weight: .bold))
                .foregroundStyle(enabled ? theme.colors.onAccent : theme.colors.inkFaint)
                .frame(width: size, height: size)
                .background {
                    if enabled {
                        BezelBackground(shape: shape, fill: theme.colors.accent)
                    } else {
                        shape.fill(theme.colors.ink.opacity(0.06))
                    }
                }
                .overlay {
                    if working {
                        LightRim(.working, cornerRadius: size / 2 + 4, lineWidth: 2).padding(-4)
                    }
                }
                .touchTarget()
        }
        .buttonStyle(PressScaleStyle()).disabled(!enabled)
    }
}

public struct StopKey: View {
    @Environment(\.theme) private var theme
    let size: CGFloat
    let tint: Color?
    let label: Text?
    let action: () -> Void

    public init(size: CGFloat = 30, tint: Color? = nil, label: Text? = nil, action: @escaping () -> Void) {
        self.size = size
        self.tint = tint
        self.label = label
        self.action = action
    }

    public var body: some View {
        let shape = Circle()
        Button(action: action) {
            Image(icon: .stop.fill).font(.system(size: size * 0.37)).foregroundStyle(tint ?? theme.colors.ink)
                .frame(width: size, height: size)
                .background { BezelBackground(shape: shape, fill: theme.buttonFace(), bezel: .quiet) }
                .touchTarget()
        }
        .buttonStyle(PressScaleStyle())
        .accessibilityLabel(label ?? Text("Stop", bundle: .module))
    }
}

public struct CautionNote<Actions: View>: View {
    @Environment(\.theme) private var theme
    let message: String
    let lines: Int
    let identifier: String
    let dismiss: () -> Void
    let actions: Actions

    public init(
        message: String, lines: Int = 2, identifier: String, dismiss: @escaping () -> Void, @ContentBuilder actions: () -> Actions,
    ) {
        self.message = message
        self.lines = lines
        self.identifier = identifier
        self.dismiss = dismiss
        self.actions = actions()
    }

    public var body: some View {
        HStack(spacing: 8) {
            Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
            Text(message).appTextStyle(.footnote).foregroundStyle(theme.colors.ink).lineLimit(lines)
            Spacer(minLength: 4)
            actions
            IconButton(title: "Dismiss", bundle: .module, symbol: .close, identifier: "\(identifier).dismiss", size: 22, action: dismiss)
        }
        .padding(.leading, 12).padding(.trailing, 4).padding(.vertical, 6)
        .raised(Radius.md, fill: theme.colors.raised)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(identifier)
    }
}

public extension CautionNote where Actions == EmptyView {
    init(message: String, lines: Int = 2, identifier: String, dismiss: @escaping () -> Void) {
        self.init(message: message, lines: lines, identifier: identifier, dismiss: dismiss) { EmptyView() }
    }
}
