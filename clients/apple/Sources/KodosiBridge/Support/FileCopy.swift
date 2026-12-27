import CoreTransferable
import Darwin
import Foundation
import KodosiKit
import UniformTypeIdentifiers

public enum FileCopy {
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

    public static func make(of provider: NSItemProvider) async throws -> URL {
        try await load(provider, as: provider.fileType, read: copy)
    }

    public static func picture(of provider: NSItemProvider) async throws -> Data {
        try await load(provider, as: provider.pictureType) { try Source($0).data() }
    }

    public struct Photo: Transferable {
        public let data: Data

        public static var transferRepresentation: some TransferRepresentation {
            FileRepresentation(importedContentType: .image) { try Photo(data: Source($0.file).data()) }
        }
    }

    private static func load<T: Sendable>(_ provider: NSItemProvider, as type: UTType?, read: @escaping @Sendable (URL) throws -> T) async throws -> T {
        guard let type else { throw unreadable }
        return try await withCheckedThrowingContinuation { answer in
            _ = provider.loadFileRepresentation(for: type) { file, _, _ in
                answer.resume(with: Result {
                    guard let file else { throw unreadable }
                    return try read(file)
                })
            }
        }
    }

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

    @concurrent
    package static func data(of url: URL) async throws -> Data {
        try Source(url).data()
    }

    public static func removeLeft() {
        let temporary = FileManager.default.temporaryDirectory
        let folders = (try? FileManager.default.contentsOfDirectory(at: temporary, includingPropertiesForKeys: nil)) ?? []
        for folder in folders where folder.lastPathComponent.hasPrefix(folderName) {
            try? FileManager.default.removeItem(at: folder)
        }
    }

    public static func remove(_ copies: [URL]) {
        let temporary = FileManager.default.temporaryDirectory.standardizedFileURL.path
        for copy in copies {
            let folder = copy.deletingLastPathComponent().standardizedFileURL
            guard folder.lastPathComponent.hasPrefix(folderName), folder.deletingLastPathComponent().path == temporary else { continue }
            try? FileManager.default.removeItem(at: folder)
        }
    }

    /// Inspect the same descriptor that supplies the bytes. A file path can change during staging.
    struct Source {
        private let input: FileHandle
        let bytes: Int

        init(_ file: URL) throws {
            guard file.isFileURL, !file.path.utf8.contains(0) else { throw unreadable }
            let descriptor = open(file.path, O_RDONLY | O_NONBLOCK | O_CLOEXEC)
            guard descriptor >= 0 else { throw unreadable }
            input = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
            var info = stat()
            guard fstat(descriptor, &info) == 0, info.st_mode & S_IFMT == S_IFREG, info.st_size >= 0 else { throw unreadable }
            guard info.st_size <= KODOSI_FILE_MAX_BYTES else {
                throw RuntimeError.operation(String(localized: "Kodosi sends files up to \(Int(KODOSI_FILE_MAX_BYTES) >> 20) MB.", bundle: .module))
            }
            bytes = Int(info.st_size)
        }

        func read(_ consume: (Data) throws -> Void) throws {
            var left = bytes
            while let chunk = try input.read(upToCount: min(256 * 1024, left + 1)), !chunk.isEmpty {
                try Task.checkCancellation()
                left -= chunk.count
                guard left >= 0 else { throw unreadable }
                try consume(chunk)
            }
            guard left == 0 else { throw unreadable }
        }

        func data() throws -> Data {
            var data = Data(capacity: bytes)
            try read { data.append($0) }
            return data
        }
    }

    private static func copy(_ file: URL) throws -> URL {
        let source = try Source(file)
        return try stage(named: file.lastPathComponent) { output in
            try source.read { try output.write(contentsOf: $0) }
        }
    }

    package static func stage(named name: String, write: (FileHandle) throws -> Void) throws -> URL {
        guard !["", ".", ".."].contains(name), !name.contains("/"), !name.utf8.contains(0) else { throw unreadable }
        let manager = FileManager.default
        let folder = manager.temporaryDirectory.appending(path: folderName + UUID().uuidString, directoryHint: .isDirectory)
        let copy = folder.appending(path: name)
        try manager.createDirectory(at: folder, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        do {
            #if os(macOS)
                let descriptor = open(copy.path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0o600)
                guard descriptor >= 0 else { throw unreadable }
                let output = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
            #else
                try Data().write(to: copy, options: [.withoutOverwriting, .completeFileProtection])
                try manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: copy.path)
                let output = try FileHandle(forWritingTo: copy)
            #endif
            try write(output)
            try output.close()
            return copy
        } catch {
            try? manager.removeItem(at: folder)
            throw unreadable
        }
    }

    private static let folderName = "kodosi-file-"

    private static var unreadable: RuntimeError {
        .operation(String(localized: "Kodosi cannot read this file.", bundle: .module))
    }
}
