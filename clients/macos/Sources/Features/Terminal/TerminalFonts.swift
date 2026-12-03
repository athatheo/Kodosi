import CoreText
import Foundation

enum TerminalFonts {
    static func load() {
        for font in Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: nil) ?? []
            where font.lastPathComponent.hasPrefix("KodosiNFMono-")
        {
            CTFontManagerRegisterFontsForURL(font as CFURL, .process, nil)
        }
    }
}
