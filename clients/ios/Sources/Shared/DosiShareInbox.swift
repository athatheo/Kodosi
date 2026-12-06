import Darwin
import Foundation
import KodosiKit

nonisolated struct DosiShareInbox: Sendable {
    struct Owner: Codable, Equatable, Sendable {
        let account: String
        let generation: UUID
    }

    struct Draft: Codable, Equatable, Identifiable, Sendable {
        let id: UUID
        let generation: UUID
        let created: Int
        var text = ""
        var names: [String] = []

        fileprivate var directory: String {
            "\(created)-\(id.uuidString)"
        }
    }

    enum Failure: LocalizedError {
        case signedOut, full, tooLarge, longText, unreadable

        var errorDescription: String? {
            switch self {
            case .signedOut: String(localized: "Open Kodosi and sign in before sharing to Dosi.", table: "Share")
            case .full: String(localized: "Send or discard a shared draft in Kodosi first.", table: "Share")
            case .tooLarge: String(localized: "Share fewer items or smaller files.", table: "Share")
            case .longText: String(localized: "Shorten the shared text or your message.", table: "Share")
            case .unreadable: String(localized: "Kodosi could not read this share.", table: "Share")
            }
        }
    }

    static let maxText = 24 * 1024
    static let maxFiles = Int(KODOSI_MESSAGE_MAX_FILES)
    static let maxBytes = Int(KODOSI_MESSAGE_MAX_BYTES)
    private static let maxDrafts = 4
    private static let lifetime = 7 * 24 * 3600
    private static var permissions: [FileAttributeKey: Any] {
        [.posixPermissions: 0o700, .protectionKey: FileProtectionType.complete]
    }

    static var shared: Self? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: "group.com.kodosi.mobile")
            .map { Self(root: $0.appending(path: "DosiShares", directoryHint: .isDirectory)) }
    }

    let root: URL
    private var ownerFile: URL {
        root.appending(path: "owner")
    }

    private var manager: FileManager {
        .default
    }

    func owner() throws -> Owner? {
        try locked { try readOwner() }
    }

    /// Revoking the generation invalidates even a share sheet that is still open during sign-out.
    func bind(to account: String?) throws -> Owner? {
        try locked {
            let old = try readOwner()
            if old != nil, old?.account != account {
                try manager.removeItem(at: ownerFile)
            }
            let kept = old?.account == account ? old : nil
            for entry in try manager.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)
                where UUID(uuidString: entry.lastPathComponent).map({ $0 != kept?.generation }) == true
            {
                try manager.removeItem(at: entry)
            }
            if let kept {
                return kept
            }
            guard let account else { return nil }
            let owner = Owner(account: account, generation: UUID())
            try manager.createDirectory(at: directory(owner.generation), withIntermediateDirectories: false, attributes: Self.permissions)
            try write(owner, to: ownerFile)
            return owner
        }
    }

    func begin(for owner: Owner, now: Date = .now) throws -> Draft {
        try locked {
            try verify(owner)
            guard try directories(for: owner, now: now).count < Self.maxDrafts else { throw Failure.full }
            let draft = Draft(id: UUID(), generation: owner.generation, created: Int(now.timeIntervalSince1970))
            try manager.createDirectory(at: folder(draft), withIntermediateDirectories: false, attributes: Self.permissions)
            return draft
        }
    }

    func publish(_ draft: Draft, for owner: Owner) throws {
        try locked {
            try verify(owner)
            guard draft.generation == owner.generation, Self.valid(draft) else { throw Failure.unreadable }
            try write(draft, to: folder(draft).appending(path: "draft"))
        }
    }

    func drafts(for owner: Owner, now: Date = .now) throws -> [Draft] {
        try locked {
            try verify(owner)
            return try directories(for: owner, now: now).compactMap { folder -> Draft? in
                let file = folder.appending(path: "draft")
                guard manager.fileExists(atPath: file.path) else { return nil }
                let draft = try JSONDecoder().decode(Draft.self, from: Data(contentsOf: file))
                guard draft.directory == folder.lastPathComponent, draft.generation == owner.generation, Self.valid(draft) else {
                    throw Failure.unreadable
                }
                return draft
            }.sorted { ($0.created, $0.id.uuidString) < ($1.created, $1.id.uuidString) }
        }
    }

    func remove(_ draft: Draft) throws {
        try locked {
            let folder = folder(draft)
            if manager.fileExists(atPath: folder.path) {
                try manager.removeItem(at: folder)
            }
        }
    }

    func files(of draft: Draft) -> [URL] {
        draft.names.enumerated().map { index, name in folder(draft).appending(path: "\(index)", directoryHint: .isDirectory).appending(path: name) }
    }

    private func destination(_ name: String, index: Int, into draft: Draft) throws -> URL {
        guard Self.validName(name), (0 ..< Self.maxFiles).contains(index) else { throw Failure.unreadable }
        let directory = folder(draft).appending(path: "\(index)", directoryHint: .isDirectory)
        try manager.createDirectory(at: directory, withIntermediateDirectories: false, attributes: Self.permissions)
        return directory.appending(path: name)
    }

    func store(_ data: Data, name: String, index: Int, into draft: Draft, remaining: Int) throws -> Int {
        guard (0 ... Self.maxBytes).contains(remaining), data.count <= remaining else { throw Failure.tooLarge }
        let file = try destination(name, index: index, into: draft)
        try data.write(to: file, options: [.withoutOverwriting, .completeFileProtection])
        try manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
        return data.count
    }

    func copy(_ source: URL, name: String, index: Int, into draft: Draft, remaining: Int, external: Bool = false) throws -> Int {
        guard source.isFileURL, (0 ... Self.maxBytes).contains(remaining) else { throw Failure.unreadable }
        let path = try physicalPath(source)
        if external {
            // A URL supplied by a share host must not grant access to either of our private containers.
            let home = try physicalPath(.homeDirectory) + "/"
            let temporary = try physicalPath(manager.temporaryDirectory) + "/"
            let group = try physicalPath(root.deletingLastPathComponent()) + "/"
            guard !path.hasPrefix(group), !path.hasPrefix(home) || path.hasPrefix(temporary) else { throw Failure.unreadable }
        }
        let descriptor = open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW_ANY | O_NONBLOCK)
        guard descriptor >= 0 else { throw Failure.unreadable }
        let input = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        defer { try? input.close() }
        var attributes = stat()
        guard fstat(descriptor, &attributes) == 0, attributes.st_mode & S_IFMT == S_IFREG else { throw Failure.unreadable }
        guard attributes.st_size <= remaining else { throw Failure.tooLarge }
        let destination = try destination(name, index: index, into: draft)
        try Data().write(to: destination, options: [.withoutOverwriting, .completeFileProtection])
        try manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: destination.path)
        let output = try FileHandle(forWritingTo: destination)
        defer { try? output.close() }
        var bytes = 0
        while let chunk = try input.read(upToCount: min(256 * 1024, remaining - bytes + 1)), !chunk.isEmpty {
            try Task.checkCancellation()
            guard chunk.count <= remaining - bytes else { throw Failure.tooLarge }
            try output.write(contentsOf: chunk)
            bytes += chunk.count
        }
        return bytes
    }

    static func validName(_ name: String) -> Bool {
        !name.isEmpty && name != "." && name != ".." && name.utf8.count <= 255 &&
            name.rangeOfCharacter(from: .controlCharacters.union(CharacterSet(charactersIn: "/\\"))) == nil
    }

    private func physicalPath(_ url: URL) throws -> String {
        guard let path = realpath(url.path, nil) else { throw Failure.unreadable }
        defer { free(path) }
        return String(cString: path)
    }

    private static func valid(_ draft: Draft) -> Bool {
        (!draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !draft.names.isEmpty) && draft.text.utf8.count <= maxText &&
            draft.names.count <= maxFiles && draft.names.allSatisfy(validName)
    }

    private func directories(for owner: Owner, now: Date) throws -> [URL] {
        let entries = try manager.contentsOfDirectory(at: directory(owner.generation), includingPropertiesForKeys: nil)
        return try entries.filter { url in
            let lifetime = manager.fileExists(atPath: url.appending(path: "draft").path) ? Self.lifetime : 3600
            guard let created = Int(url.lastPathComponent.prefix(while: \.isNumber)),
                  created > Int(now.timeIntervalSince1970) - lifetime
            else {
                try manager.removeItem(at: url)
                return false
            }
            return true
        }
    }

    private func directory(_ generation: UUID) -> URL {
        root.appending(path: generation.uuidString, directoryHint: .isDirectory)
    }

    private func folder(_ draft: Draft) -> URL {
        directory(draft.generation).appending(path: draft.directory, directoryHint: .isDirectory)
    }

    private func readOwner() throws -> Owner? {
        do {
            return try JSONDecoder().decode(Owner.self, from: Data(contentsOf: ownerFile))
        } catch CocoaError.fileReadNoSuchFile { return nil }
    }

    private func verify(_ owner: Owner) throws {
        guard try readOwner() == owner else { throw Failure.signedOut }
    }

    private func write(_ value: some Encodable, to file: URL) throws {
        try JSONEncoder().encode(value).write(to: file, options: [.atomic, .completeFileProtection])
    }

    private func locked<T>(_ work: () throws -> T) throws -> T {
        try manager.createDirectory(at: root, withIntermediateDirectories: true, attributes: Self.permissions)
        var root = root
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try root.setResourceValues(values)
        let descriptor = open(root.appending(path: ".lock").path, O_RDWR | O_CREAT | O_CLOEXEC, 0o600)
        guard descriptor >= 0 else { throw CocoaError(.fileWriteNoPermission) }
        defer { close(descriptor) }
        guard flock(descriptor, LOCK_EX) == 0 else { throw CocoaError(.fileLocking) }
        defer { flock(descriptor, LOCK_UN) }
        return try work()
    }
}
