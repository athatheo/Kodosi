import CoreText
import SwiftUI
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

/// Kodosi NF in its five weights. The fonts come with KodosiDesign, and Core Text knows them once they
/// are registered for this process.
public enum KodosiFont {
    #if os(macOS)
        public typealias Native = NSFont
    #else
        public typealias Native = UIFont
    #endif

    enum Face: String, CaseIterable {
        case regular = "KodosiNF-Regular"
        case medium = "KodosiNF-Medium"
        case semibold = "KodosiNF-SemiBold"
        case bold = "KodosiNF-Bold"
        case heavy = "KodosiNF-Heavy"

        init(_ weight: Font.Weight) {
            switch weight {
            case .medium: self = .medium
            case .semibold: self = .semibold
            case .bold: self = .bold
            case .heavy, .black: self = .heavy
            default: self = .regular
            }
        }
    }

    private static let registered: Void = {
        for face in Face.allCases {
            guard let file = Bundle.module.url(forResource: face.rawValue, withExtension: "otf") else { continue }
            CTFontManagerRegisterFontsForURL(file as CFURL, .process, nil)
        }
    }()

    static func name(_ face: Face) -> String {
        _ = registered
        return face.rawValue
    }

    /// The face of `weight` at `size`, or nil when Core Text does not have it.
    static func ctFont(_ face: Face, size: CGFloat) -> CTFont? {
        let font = CTFontCreateWithName(name(face) as CFString, size, nil)
        // Core Text gives another font for a name that it does not know.
        return CTFontCopyPostScriptName(font) as String == face.rawValue ? font : nil
    }

    /// The app's font for text that AppKit or UIKit measures or draws.
    public static func native(_ font: AppFont, size: CGFloat, weight: Native.Weight) -> Native {
        if font == .kodosi, let kodosi = Native(name: name(Face(Font.Weight(weight))), size: size) {
            return kodosi
        }
        return .systemFont(ofSize: size, weight: weight)
    }
}

private extension Font.Weight {
    init(_ weight: KodosiFont.Native.Weight) {
        switch weight {
        case .medium: self = .medium
        case .semibold: self = .semibold
        case .bold: self = .bold
        case .heavy: self = .heavy
        case .black: self = .black
        default: self = .regular
        }
    }
}

public extension AppTheme {
    /// The app's font at `points`, the same on every text size: Kodosi NF when the person chose it.
    /// Monospaced text keeps the system's monospaced font.
    func font(_ points: CGFloat, weight: Font.Weight = .regular, design: Font.Design = .default) -> Font {
        if appFont == .kodosi, design != .monospaced {
            return .custom(KodosiFont.name(KodosiFont.Face(weight)), fixedSize: points)
        }
        return .system(size: points, weight: weight, design: design)
    }

    #if os(iOS)
        /// The app's font for a text style, which grows with Dynamic Type.
        func font(_ style: Font.TextStyle, weight: Font.Weight = .regular, design: Font.Design = .default) -> Font {
            if appFont == .kodosi, design != .monospaced {
                return .custom(KodosiFont.name(KodosiFont.Face(weight)), size: style.points, relativeTo: style)
            }
            return .system(style, design: design, weight: weight)
        }
    #endif

    /// The font of text that sets none of its own. Nil keeps the system's.
    var defaultFont: Font? {
        guard appFont == .kodosi else { return nil }
        #if os(iOS)
            return font(.body)
        #else
            return font(NSFont.systemFontSize)
        #endif
    }
}

#if os(iOS)
    private extension Font.TextStyle {
        /// The style's size at the standard Dynamic Type size.
        var points: CGFloat {
            switch self {
            case .largeTitle: 34
            case .title: 28
            case .title2: 22
            case .title3: 20
            case .headline, .body: 17
            case .callout: 16
            case .subheadline: 15
            case .footnote: 13
            case .caption: 12
            case .caption2: 11
            @unknown default: 17
            }
        }
    }
#endif
