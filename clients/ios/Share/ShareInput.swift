import Foundation
import ImageIO
import UIKit
import UniformTypeIdentifiers

enum ShareInput {
    private typealias Failure = ShareInbox.Failure

    static func summary(of inputs: [Any]) -> String? {
        var images = 0
        var videos = 0
        var files = 0
        var names: [String] = []
        var preview: String?
        for case let item as NSExtensionItem in inputs {
            if preview == nil {
                let candidate = [item.attributedTitle?.string, item.attributedContentText?.string]
                    .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
                    .first { !$0.isEmpty }
                preview = candidate
            }
            for provider in item.attachments ?? [] {
                if let name = provider.suggestedName, ShareInbox.validName(name) {
                    names.append(name)
                }
                if provider.pictureType != nil {
                    images += 1
                } else if provider.registeredContentTypes.contains(where: { $0.conforms(to: .movie) }) {
                    videos += 1
                } else if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) || provider.fileType != nil {
                    files += 1
                }
            }
        }
        let mediaCount = images + videos + files
        if mediaCount == 1, let first = names.first {
            return first
        }
        if mediaCount > 0 {
            var parts: [String] = []
            if images > 0 {
                parts.append(String(localized: "\(images) photo(s)", table: "Share"))
            }
            if videos > 0 {
                parts.append(String(localized: "\(videos) video(s)", table: "Share"))
            }
            if files > 0 {
                parts.append(String(localized: "\(files) file(s)", table: "Share"))
            }
            return parts.joined(separator: ", ")
        }
        return preview
    }

    static func read(_ inputs: [Any], caption: String, into item: inout ShareInbox.Item, inbox: ShareInbox) async throws {
        guard !inputs.isEmpty, inputs.count <= 32 else { throw Failure.tooLarge }
        var words: [String] = []
        var bytes = 0
        var providers = 0
        func append(_ text: String?) throws {
            guard let text else { return }
            guard text.utf8.count <= ShareInbox.maxText else { throw Failure.longText }
            guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, !words.contains(text) else { return }
            guard text.utf8.count + words.reduce(0, { $0 + $1.utf8.count + 1 }) <= ShareInbox.maxText else { throw Failure.longText }
            words.append(text)
        }
        for case let extItem as NSExtensionItem in inputs {
            try append(extItem.attributedTitle?.string)
            try append(extItem.attributedContentText?.string)
            for provider in extItem.attachments ?? [] {
                try Task.checkCancellation()
                providers += 1
                guard providers <= 32 else { throw Failure.tooLarge }
                let fileURL = provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
                let webURL = !fileURL && provider.hasItemConformingToTypeIdentifier(UTType.url.identifier)
                let file = provider.pictureType ?? provider.fileType
                var handled = false
                if webURL {
                    let url = try await url(from: provider)
                    guard !url.isFileURL else { throw Failure.unreadable }
                    try append(url.absoluteString)
                    handled = true
                }
                if fileURL {
                    guard item.names.count < ShareInbox.maxFiles else { throw Failure.tooLarge }
                    let url = try await url(from: provider)
                    bytes += try await copyScoped(url, into: item, inbox: inbox, remaining: ShareInbox.maxBytes - bytes)
                    item.names.append(url.lastPathComponent)
                    handled = true
                } else if let file, !webURL || !file.conforms(to: .text) {
                    guard item.names.count < ShareInbox.maxFiles else { throw Failure.tooLarge }
                    let (name, count) = try await copy(provider, type: file, into: item, inbox: inbox, remaining: ShareInbox.maxBytes - bytes)
                    item.names.append(name)
                    bytes += count
                    handled = true
                }
                if !fileURL, file?.conforms(to: .text) != true || webURL,
                   let type = provider.registeredContentTypes.first(where: { $0.conforms(to: .plainText) })
                {
                    switch try await suppliedText(from: provider, as: type) {
                    case let .words(text):
                        try append(text)
                        handled = true
                    case let .url(url):
                        if url.isFileURL {
                            guard item.names.count < ShareInbox.maxFiles else { throw Failure.tooLarge }
                            bytes += try await copyScoped(url, into: item, inbox: inbox, remaining: ShareInbox.maxBytes - bytes)
                            item.names.append(url.lastPathComponent)
                        } else {
                            try append(url.absoluteString)
                        }
                        handled = true
                    case nil: break
                    }
                }
                guard handled else { throw Failure.unreadable }
            }
        }
        guard !words.isEmpty || !item.names.isEmpty else { throw Failure.unreadable }
        try append(caption.trimmingCharacters(in: .whitespacesAndNewlines))
        item.text = words.joined(separator: "\n")
    }

    private enum Supplied: Sendable {
        case words(String), url(URL)
    }

    /// Share hosts can vend an NSURL under the file's content type, including public.plain-text.
    /// Ask for their object, not an NSString coercion or the bytes of its keyed archive.
    private static func suppliedText(from provider: NSItemProvider, as type: UTType) async throws -> Supplied? {
        try await withCheckedThrowingContinuation { answer in
            provider.loadItem(forTypeIdentifier: type.identifier, options: nil) { item, _ in
                answer.resume(with: Result {
                    if let url = item as? URL {
                        return .url(url)
                    }
                    if let text = item as? String {
                        return .words(text)
                    }
                    if let text = item as? NSAttributedString {
                        return .words(text.string)
                    }
                    guard let data = item as? Data else { return nil }
                    guard data.count <= 2 * ShareInbox.maxText + 2 else { throw Failure.longText }
                    let unicode = type.conforms(to: .utf16PlainText) || type.conforms(to: .utf16ExternalPlainText) ||
                        data.starts(with: [0xFE, 0xFF]) || data.starts(with: [0xFF, 0xFE])
                    return String(data: data, encoding: unicode ? .utf16 : .utf8).map(Supplied.words)
                })
            }
        }
    }

    @concurrent
    private static func copyScoped(_ url: URL, into item: ShareInbox.Item, inbox: ShareInbox, remaining: Int) async throws -> Int {
        let scoped = url.startAccessingSecurityScopedResource()
        defer {
            if scoped {
                url.stopAccessingSecurityScopedResource()
            }
        }
        return try inbox.copy(url, name: url.lastPathComponent, index: item.names.count, into: item, remaining: remaining, external: true)
    }

    private static func url(from provider: NSItemProvider) async throws -> URL {
        try await withCheckedThrowingContinuation { answer in
            _ = provider.loadObject(ofClass: URL.self) { url, error in
                if let url {
                    answer.resume(returning: url)
                } else {
                    answer.resume(throwing: error ?? Failure.unreadable)
                }
            }
        }
    }

    private static func copy(_ provider: NSItemProvider, type: UTType, into item: ShareInbox.Item,
                             inbox: ShareInbox, remaining: Int) async throws -> (String, Int)
    {
        let suggested = provider.suggestedName.flatMap { ShareInbox.validName($0) ? $0 : nil }
        let file: (String, Int)? = try await withCheckedThrowingContinuation { answer in
            _ = provider.loadFileRepresentation(for: type) { url, _, error in
                answer.resume(with: Result {
                    guard let url else {
                        if type.conforms(to: .image) {
                            return nil
                        }
                        throw error ?? Failure.unreadable
                    }
                    var actual = type
                    if type.conforms(to: .image) {
                        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil), let id = CGImageSourceGetType(source),
                              let format = UTType(id as String) else { return nil }
                        actual = format
                    }
                    let name = Self.filename(suggested ?? url.lastPathComponent, type: actual)
                    let bytes = try inbox.copy(url, name: name, index: item.names.count, into: item, remaining: remaining)
                    return (name, bytes)
                })
            }
        }
        if let file {
            return file
        }
        // A share host can supply a UIImage rather than an image file; its file representation can be a keyed archive.
        return try await withCheckedThrowingContinuation { answer in
            provider.loadItem(forTypeIdentifier: type.identifier, options: nil) { loaded, error in
                answer.resume(with: Result {
                    if let url = loaded as? URL, url.isFileURL {
                        let scoped = url.startAccessingSecurityScopedResource()
                        defer {
                            if scoped {
                                url.stopAccessingSecurityScopedResource()
                            }
                        }
                        let name = Self.filename(suggested ?? url.lastPathComponent, type: type)
                        return try (name, inbox.copy(url, name: name, index: item.names.count, into: item, remaining: remaining, external: true))
                    }
                    guard let image = loaded as? UIImage else { throw error ?? Failure.unreadable }
                    let size = CGSize(width: image.size.width * image.scale, height: image.size.height * image.scale)
                    let pixels = size.width * size.height
                    guard pixels.isFinite, pixels > 0 else { throw Failure.unreadable }
                    let scale = min(1, sqrt(CGFloat(ShareInbox.maxBytes / 4) / pixels))
                    let bounded = scale == 1 ? image : image.preparingThumbnail(of: CGSize(width: size.width * scale, height: size.height * scale))
                    guard let data = bounded?.pngData() else { throw Failure.unreadable }
                    let name = Self.filename(suggested ?? "image", type: .png)
                    return try (name, inbox.store(data, name: name, index: item.names.count, into: item, remaining: remaining))
                })
            }
        }
    }

    private nonisolated static func filename(_ name: String, type: UTType) -> String {
        let ext = URL(filePath: name).pathExtension
        if let suffix = type.preferredFilenameExtension, ext.isEmpty || type.conforms(to: .image) && UTType(filenameExtension: ext)?.conforms(to: .image) != true {
            return name + "." + suffix
        }
        return name
    }
}
