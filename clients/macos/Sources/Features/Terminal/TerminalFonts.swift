import CoreText
import Foundation

/// Kodosi NF Mono comes with the app, so that the terminal can use it and Settings lists it.
enum TerminalFonts {
    static func load() {
        for font in Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: nil) ?? []
            where font.lastPathComponent.hasPrefix("KodosiNFMono-")
        {
            CTFontManagerRegisterFontsForURL(font as CFURL, .process, nil)
        }
    }
}
