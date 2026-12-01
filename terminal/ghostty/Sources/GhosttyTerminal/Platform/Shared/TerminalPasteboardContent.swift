import Foundation
import UniformTypeIdentifiers
#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#endif

enum TerminalPasteboardContent {
    struct Representation: Equatable {
        let mime: String
        let data: Data
    }

    /// What a paste into a terminal takes from the clipboard.
    enum Paste: Equatable {
        /// Files, as a file manager copies them, which the app sends.
        case files
        case text(String)
        /// A picture without words or files, which the app sends.
        case picture(Data)
    }

    static func typeIdentifier(mime: String) -> String {
        if mime.hasPrefix("text/plain") || ["UTF8_STRING", "TEXT", "STRING"].contains(mime) {
            return UTType.utf8PlainText.identifier
        }
        return UTType(mimeType: mime)?.identifier ?? mime
    }

    /// Image pasteboard types in lookup order: formats agents accept directly come before formats
    /// the app must convert.
    static let pictureTypes: [UTType] = [.png, .jpeg, .gif, .webP, .tiff, .heic]

    /// The words of a paste: the addresses of copied links, else the copied words. Files are no words.
    static func text(string: String?, urls: [URL]) -> String? {
        let links = urls.filter { !$0.isFileURL }
        if !links.isEmpty {
            return links.map(\.absoluteString).joined(separator: " ")
        }
        guard let string, !string.isEmpty else { return nil }
        return string
    }

    #if os(macOS)
    static func plainText(from pasteboard: NSPasteboard = .general) -> String? {
        pasteboard.string(forType: .string)
    }

    /// Files come before words, as a file manager also copies their names as words.
    static func paste(from pasteboard: NSPasteboard = .general) -> Paste? {
        if !files(from: pasteboard).isEmpty {
            return .files
        }
        let urls = (pasteboard.readObjects(forClasses: [NSURL.self]) as? [URL]) ?? []
        if let text = text(string: pasteboard.string(forType: .string), urls: urls) {
            return .text(text)
        }
        return picture(from: pasteboard).map(Paste.picture)
    }

    static func files(from pasteboard: NSPasteboard = .general) -> TerminalFiles {
        (pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]) ?? []
    }

    static func picture(from pasteboard: NSPasteboard = .general) -> Data? {
        pictureTypes.lazy
            .compactMap { pasteboard.data(forType: NSPasteboard.PasteboardType($0.identifier)) }
            .first
    }

    static func write(_ representations: [Representation], to pasteboard: NSPasteboard = .general) {
        let types = representations.map {
            NSPasteboard.PasteboardType(typeIdentifier(mime: $0.mime))
        }
        pasteboard.declareTypes(types, owner: nil)
        for (type, representation) in zip(types, representations) {
            pasteboard.setData(representation.data, forType: type)
        }
    }
    #elseif os(iOS)
    static func plainText(from pasteboard: UIPasteboard = .general) -> String? {
        pasteboard.hasStrings ? pasteboard.string : nil
    }

    /// Words and pictures come first: this device cannot tell a picture from a file of one.
    static func paste(from pasteboard: UIPasteboard = .general) -> Paste? {
        let string = pasteboard.hasStrings ? pasteboard.string : nil
        if let text = text(string: string, urls: pasteboard.hasURLs ? pasteboard.urls ?? [] : []) {
            return .text(text)
        }
        if pasteboard.hasImages, let picture = picture(from: pasteboard) {
            return .picture(picture)
        }
        return pasteboard.numberOfItems > 0 ? .files : nil
    }

    static func files(from pasteboard: UIPasteboard = .general) -> TerminalFiles {
        pasteboard.itemProviders
    }

    static func canPaste(from pasteboard: UIPasteboard = .general) -> Bool {
        pasteboard.numberOfItems > 0
    }

    static func picture(from pasteboard: UIPasteboard = .general) -> Data? {
        pictureTypes.lazy
            .compactMap { pasteboard.data(forPasteboardType: $0.identifier) }
            .first ?? pasteboard.image?.pngData()
    }

    static func write(_ representations: [Representation], to pasteboard: UIPasteboard = .general) {
        pasteboard.setItems([Dictionary(
            representations.map { (typeIdentifier(mime: $0.mime), $0.data as Any) },
            uniquingKeysWith: { _, last in last }
        )])
    }
    #endif
}
