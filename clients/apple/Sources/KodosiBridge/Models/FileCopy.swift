import Foundation
import KodosiKit
import UniformTypeIdentifiers

/// Copies of files that another app gives this device, kept where the runtime reads them until it
/// has. A copy keeps the file's name, which a session's computer keeps the file by, so each copy has
/// a folder of its own.
public enum FileCopy {
    /// Copies the file at `file`, which may belong to another app, if a session takes a file that large.
    @concurrent
    public static func make(of file: URL) async throws -> URL {
        let granted = file.startAccessingSecurityScopedResource()
        defer {
            if granted {
                file.stopAccessingSecurityScopedResource()
            }
        }
        return try copy(file)
    }

    /// Copies the file that another app gives as `provider`.
    public static func make(of provider: NSItemProvider) async throws -> URL {
        guard let type = provider.fileType else { throw unreadable }
        return try await withCheckedThrowingContinuation { answer in
            // The provider's own file goes once this returns.
            _ = provider.loadFileRepresentation(for: type) { file, _, _ in
                answer.resume(with: Result {
                    guard let file else { throw unreadable }
                    return try copy(file)
                })
            }
        }
    }

    /// The picture that another app gives as `provider`, which goes as a pasted picture does.
    public static func picture(of provider: NSItemProvider) async throws -> Data {
        guard let type = provider.pictureType else { throw unreadable }
        return try await withCheckedThrowingContinuation { answer in
            _ = provider.loadDataRepresentation(for: type) { data, _ in
                answer.resume(with: Result {
                    guard let data else { throw unreadable }
                    return data
                })
            }
        }
    }

    /// The words that another app gives as `provider`, or the address of the link that it gives.
    public static func words(of provider: NSItemProvider) async -> String? {
        if provider.hasItemConformingToTypeIdentifier(UTType.url.identifier), provider.canLoadObject(ofClass: URL.self) {
            return await withCheckedContinuation { answer in
                _ = provider.loadObject(ofClass: URL.self) { url, _ in answer.resume(returning: url?.absoluteString) }
            }
        }
        guard provider.canLoadObject(ofClass: String.self) else { return nil }
        return await withCheckedContinuation { answer in
            _ = provider.loadObject(ofClass: String.self) { words, _ in answer.resume(returning: words) }
        }
    }

    /// Removes the copies that an earlier run of the app left, such as those of a draft whose session
    /// closed. Runs before the app makes a copy of its own.
    public static func removeLeft() {
        let temporary = FileManager.default.temporaryDirectory
        let folders = (try? FileManager.default.contentsOfDirectory(at: temporary, includingPropertiesForKeys: nil)) ?? []
        for folder in folders where folder.lastPathComponent.hasPrefix(folderName) {
            try? FileManager.default.removeItem(at: folder)
        }
    }

    /// Removes copies with their folders. Anything that is no copy stays, as it may be a person's file.
    public static func remove(_ copies: [URL]) {
        let temporary = FileManager.default.temporaryDirectory.standardizedFileURL.path
        for copy in copies {
            let folder = copy.deletingLastPathComponent().standardizedFileURL
            guard folder.lastPathComponent.hasPrefix(folderName), folder.deletingLastPathComponent().path == temporary else { continue }
            try? FileManager.default.removeItem(at: folder)
        }
    }

    /// Copies the file at `file`, or the file that it links to, under the name of `file`.
    private static func copy(_ file: URL) throws -> URL {
        let source = file.resolvingSymlinksInPath()
        let values = try? source.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
        guard values?.isRegularFile == true, let bytes = values?.fileSize else { throw unreadable }
        guard bytes <= Int(KODOSI_FILE_MAX_BYTES) else {
            throw RuntimeError.operation(String(localized: "Kodosi sends files up to \(Int(KODOSI_FILE_MAX_BYTES) >> 20) MB.", bundle: .module))
        }
        let folder = FileManager.default.temporaryDirectory.appending(path: folderName + UUID().uuidString, directoryHint: .isDirectory)
        let copy = folder.appending(path: file.lastPathComponent)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try FileManager.default.copyItem(at: source, to: copy)
            return copy
        } catch {
            try? FileManager.default.removeItem(at: folder)
            throw unreadable
        }
    }

    private static let folderName = "kodosi-file-"

    private static var unreadable: RuntimeError {
        .operation(String(localized: "Kodosi cannot read this file.", bundle: .module))
    }
}

public extension NSItemProvider {
    /// The type of the picture that the item holds, which goes the way of a pasted picture.
    var pictureType: UTType? {
        registeredContentTypes.first { $0.conforms(to: .image) }
    }

    /// The type of the file that the item holds. Words or a link that a person drags are no file, a
    /// file of words that another app names is.
    var fileType: UTType? {
        let types = registeredContentTypes.filter { $0.conforms(to: .data) && !$0.conforms(to: .url) }
        guard suggestedName != nil || !registeredContentTypesForOpenInPlace.isEmpty
            || !types.contains(where: { $0.conforms(to: .text) })
        else { return nil }
        return types.first
    }
}
