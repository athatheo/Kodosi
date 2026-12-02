import SwiftUI

public enum AppTextStyle: Sendable {
    case large
    case title
    case headline
    case subhead
    case callout
    case body
    case footnote
    case caption
    case caption2
    case mono
    case monoCaption

    fileprivate func font(_ theme: AppTheme) -> Font {
        #if os(iOS)
            theme.font(textStyle, weight: weight, design: design)
        #else
            theme.font(theme.scaled(points), weight: weight, design: design)
        #endif
    }

    #if os(iOS)
        private var textStyle: Font.TextStyle {
            switch self {
            case .large: .largeTitle
            case .title: .title2
            case .headline: .headline
            case .subhead, .mono: .subheadline
            case .callout: .callout
            case .body: .body
            case .footnote: .footnote
            case .caption, .monoCaption: .caption
            case .caption2: .caption2
            }
        }
    #else
        private var points: CGFloat {
            switch self {
            case .large: 28
            case .title: 20
            case .headline: 15
            case .callout: 14
            case .subhead, .body: 13
            case .mono: 12
            case .footnote: 12
            case .caption, .monoCaption: 11
            case .caption2: 10
            }
        }
    #endif

    private var weight: Font.Weight {
        switch self {
        case .large, .title, .headline, .subhead: .semibold
        case .caption, .caption2: .medium
        case .callout, .body, .footnote, .mono, .monoCaption: .regular
        }
    }

    private var design: Font.Design {
        switch self {
        case .mono, .monoCaption: .monospaced
        case .large, .title, .headline, .subhead, .callout, .body, .footnote, .caption, .caption2: .default
        }
    }

    fileprivate var tracking: CGFloat {
        switch self {
        case .large: -0.6
        case .title: -0.4
        case .headline: -0.2
        case .subhead, .callout, .body: -0.08
        case .footnote, .caption, .caption2, .mono, .monoCaption: 0
        }
    }
}

private struct AppTextStyleFont: ViewModifier {
    @Environment(\.theme) private var theme
    let style: AppTextStyle

    func body(content: Content) -> some View {
        // The tracking suits the system font; Kodosi NF is spaced for its sizes.
        content.font(style.font(theme)).tracking(theme.appFont == .kodosi ? 0 : style.tracking * theme.textScale)
    }
}

private struct ScaledFont: ViewModifier {
    @Environment(\.theme) private var theme
    let size: CGFloat
    let style: Font.TextStyle?
    let weight: Font.Weight
    let design: Font.Design

    func body(content: Content) -> some View {
        #if os(iOS)
            if let style {
                content.font(theme.font(style, weight: weight, design: design))
            } else {
                content.font(theme.font(size, weight: weight, design: design))
            }
        #else
            content.font(theme.font(theme.scaled(size), weight: weight, design: design))
        #endif
    }
}

private struct ControlHeight: ViewModifier {
    @Environment(\.theme) private var theme
    let height: CGFloat
    let holdsWords: Bool

    func body(content: Content) -> some View {
        #if os(iOS)
            content.frame(minHeight: height)
        #else
            content.frame(height: holdsWords ? theme.scaled(height) : height)
        #endif
    }
}

public extension View {
    func appTextStyle(_ style: AppTextStyle) -> some View {
        modifier(AppTextStyleFont(style: style))
    }

    /// `size` points at the person's text size on a Mac, and the same points on iPhone and iPad.
    func font(scaled size: CGFloat, weight: Font.Weight = .regular, design: Font.Design = .default) -> some View {
        modifier(ScaledFont(size: size, style: nil, weight: weight, design: design))
    }

    /// `size` points at the person's text size on a Mac, and the text style `style` on iPhone and
    /// iPad, where it grows with Dynamic Type.
    func font(mac size: CGFloat, ios style: Font.TextStyle, weight: Font.Weight = .regular, design: Font.Design = .default) -> some View {
        modifier(ScaledFont(size: size, style: style, weight: weight, design: design))
    }

    /// On macOS the height is exact, and it follows the text size when the control contains text.
    /// On iPhone and iPad it's a minimum, because Dynamic Type can make the text taller.
    func controlHeight(_ height: CGFloat, holdsWords: Bool = true) -> some View {
        modifier(ControlHeight(height: height, holdsWords: holdsWords))
    }
}
