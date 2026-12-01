import CoreText
import SwiftUI
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

/// The letters in the circle of a person: Kodosi NF, or the rounded system font for letters that Kodosi NF does not have.
public struct AvatarLetters: View {
    let setting: Setting

    public init(_ letters: String, size: CGFloat) {
        setting = Setting(letters, in: size)
    }

    public var body: some View {
        Text(verbatim: setting.letters).font(Font(setting.font)).offset(x: setting.shift)
    }
}

extension AvatarLetters {
    @MainActor
    struct Setting {
        private static let capitalShare: CGFloat = 0.31
        private static let widestInk: CGFloat = 0.7
        private static let systemScale: CGFloat = 0.38

        let letters: String
        let font: CTFont
        let inkWidth: CGFloat
        /// A line centers its letters by their advance. This moves their ink to the middle.
        let shift: CGFloat

        init(_ letters: String, in size: CGFloat) {
            let capitals = Self.capitals(letters)
            if let kodosi = Self.kodosi, Self.has(capitals, in: kodosi) {
                let points = size * Self.capitalShare * CTFontGetSize(kodosi) / CTFontGetCapHeight(kodosi)
                let ink = Self.ink(of: capitals, in: CTFontCreateCopyWithAttributes(kodosi, points, nil, nil))
                let fit = min(1, size * Self.widestInk / max(ink.width, 1))
                self.init(capitals, in: CTFontCreateCopyWithAttributes(kodosi, points * fit, nil, nil))
            } else {
                self.init(letters, in: Self.roundedSemibold(size * Self.systemScale))
            }
        }

        private init(_ letters: String, in font: CTFont) {
            let ink = Self.ink(of: letters, in: font)
            self.letters = letters
            self.font = font
            inkWidth = ink.width
            shift = ink.advance / 2 - ink.middle
        }

        /// Kodosi NF has capitals without accents.
        private static func capitals(_ letters: String) -> String {
            let marks: Set<Unicode.GeneralCategory> = [.nonspacingMark, .spacingMark, .enclosingMark]
            let plain = letters.decomposedStringWithCanonicalMapping.unicodeScalars.filter { !marks.contains($0.properties.generalCategory) }
            return String(plain).uppercased()
        }

        private static let kodosi: CTFont? = {
            let name = "KodosiNF-Heavy"
            guard let file = Bundle.module.url(forResource: name, withExtension: "otf") else { return nil }
            CTFontManagerRegisterFontsForURL(file as CFURL, .process, nil)
            let font = CTFontCreateWithName(name as CFString, 100, nil)
            // Core Text gives another font for a name that it does not know.
            return CTFontCopyPostScriptName(font) as String == name ? font : nil
        }()

        private static func has(_ letters: String, in font: CTFont) -> Bool {
            let units = Array(letters.utf16)
            var glyphs = [CGGlyph](repeating: 0, count: units.count)
            return CTFontGetGlyphsForCharacters(font, units, &glyphs, units.count)
        }

        private static func ink(of letters: String, in font: CTFont) -> (width: CGFloat, middle: CGFloat, advance: CGFloat) {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: letters, attributes: [.font: font]))
            let advance = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
            let bounds = CTLineGetImageBounds(line, nil)
            // Letters with no ink, such as a space, have no bounds.
            return bounds.isNull || bounds.isInfinite ? (0, advance / 2, advance) : (bounds.width, bounds.midX, advance)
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
    }
}
