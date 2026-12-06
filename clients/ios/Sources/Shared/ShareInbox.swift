import Darwin
import Foundation
import KodosiKit

nonisolated enum ShareDestination: Codable, Equatable, Hashable, Sendable {
    case dosi(device: String?)
    case session(id: String)
}

nonisolated struct ShareTargets: Codable, Equatable, Sendable {
    struct Computer: Codable, Equatable, Identifiable, Sendable {
        let device: String
        let name: String

        var id: String {
            device
        }
    }

    struct Session: Codable, Equatable, Identifiable, Sendable {
        let id: String
        let name: String
        let subtitle: String
        let agent: String
        let chat: Bool
        let waiting: Bool
        let owner: Bool
    }

    var defaultComputer: String?
    var computers: [Computer] = []
    var sessions: [Session] = []
    var locked = false

    var preferredComputer: Computer? {
        computers.first { $0.device == defaultComputer } ?? computers.first
    }
}

nonisolated struct ShareInbox: Sendable {
    struct Owner: Codable, Equatable, Sendable {
        let account: String
        let generation: UUID
    }

    struct Item: Codable, Equatable, Identifiable, Sendable {
        let id: UUID
        let generation: UUID
        let created: Int
        var destination: ShareDestination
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
            case .signedOut: String(localized: "Open Kodosi and sign in before sharing.", table: "Share")
            case .full: String(localized: "Open Kodosi to finish sending earlier shares first.", table: "Share")
            case .tooLarge: String(localized: "Share fewer items or smaller files.", table: "Share")
            case .longText: String(localized: "Shorten the shared text or your message.", table: "Share")
            case .unreadable: String(localized: "Kodosi could not read this share.", table: "Share")
            }
        }
    }

    static let maxText = 24 * 1024
    static let maxFiles = Int(KODOSI_MESSAGE_MAX_FILES)
    static let maxBytes = Int(KODOSI_MESSAGE_MAX_BYTES)
    private static let maxItems = 4
    private static let lifetime = 7 * 24 * 3600
    private static var permissions: [FileAttributeKey: Any] {
        [.posixPermissions: 0o700, .protectionKey: FileProtectionType.complete]
    }

    static var shared: Self? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: "group.com.kodosi.mobile")
            .map { Self(root: $0.appending(path: "Shares", directoryHint: .isDirectory)) }
    }

    static func url(for id: UUID) -> URL {
        URL(string: "kodosi://share/\(id.uuidString)")!
    }

    static func itemId(from url: URL) -> UUID? {
        guard url.scheme?.lowercased() == "kodosi", url.host()?.lowercased() == "share" else { return nil }
        let parts = url.pathComponents.filter { $0 != "/" }
        guard parts.count == 1 else { return nil }
        return UUID(uuidString: parts[0])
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

    func updateTargets(_ targets: ShareTargets, for owner: Owner) throws {
        try locked {
            try verify(owner)
            try write(targets, to: targetsFile(owner.generation))
        }
    }

    func targets(for owner: Owner) throws -> ShareTargets {
        try locked {
            try verify(owner)
            do {
                return try JSONDecoder().decode(ShareTargets.self, from: Data(contentsOf: targetsFile(owner.generation)))
            } catch CocoaError.fileReadNoSuchFile {
                return ShareTargets()
            }
        }
    }

    func begin(for owner: Owner, destination: ShareDestination, now: Date = .now) throws -> Item {
        try locked {
            try verify(owner)
            guard try directories(for: owner, now: now).count < Self.maxItems else { throw Failure.full }
            let item = Item(id: UUID(), generation: owner.generation, created: Int(now.timeIntervalSince1970), destination: destination)
            try manager.createDirectory(at: folder(item), withIntermediateDirectories: false, attributes: Self.permissions)
            return item
        }
    }

    func publish(_ item: Item, for owner: Owner) throws {
        try locked {
            try verify(owner)
            guard item.generation == owner.generation, Self.valid(item) else { throw Failure.unreadable }
            try write(item, to: folder(item).appending(path: "item"))
        }
    }

    func items(for owner: Owner, now: Date = .now) throws -> [Item] {
        try locked {
            try verify(owner)
            return try directories(for: owner, now: now).compactMap { folder -> Item? in
                let file = folder.appending(path: "item")
                guard manager.fileExists(atPath: file.path) else { return nil }
                let item = try JSONDecoder().decode(Item.self, from: Data(contentsOf: file))
                guard item.directory == folder.lastPathComponent, item.generation == owner.generation, Self.valid(item) else {
                    throw Failure.unreadable
                }
                return item
            }.sorted { ($0.created, $0.id.uuidString) < ($1.created, $1.id.uuidString) }
        }
    }

    func remove(_ item: Item) throws {
        try locked {
            let folder = folder(item)
            if manager.fileExists(atPath: folder.path) {
                try manager.removeItem(at: folder)
            }
        }
    }

    func files(of item: Item) -> [URL] {
        item.names.enumerated().map { index, name in folder(item).appending(path: "\(index)", directoryHint: .isDirectory).appending(path: name) }
    }

    private func destination(_ name: String, index: Int, into item: Item) throws -> URL {
        guard Self.validName(name), (0 ..< Self.maxFiles).contains(index) else { throw Failure.unreadable }
        let directory = folder(item).appending(path: "\(index)", directoryHint: .isDirectory)
        try manager.createDirectory(at: directory, withIntermediateDirectories: false, attributes: Self.permissions)
        return directory.appending(path: name)
    }

    func store(_ data: Data, name: String, index: Int, into item: Item, remaining: Int) throws -> Int {
        guard (0 ... Self.maxBytes).contains(remaining), data.count <= remaining else { throw Failure.tooLarge }
        let file = try destination(name, index: index, into: item)
        try data.write(to: file, options: [.withoutOverwriting, .completeFileProtection])
        try manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
        return data.count
    }

    func copy(_ source: URL, name: String, index: Int, into item: Item, remaining: Int, external: Bool = false) throws -> Int {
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
        let destination = try destination(name, index: index, into: item)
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

    private static func valid(_ item: Item) -> Bool {
        (!item.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !item.names.isEmpty) && item.text.utf8.count <= maxText &&
            item.names.count <= maxFiles && item.names.allSatisfy(validName)
    }

    private func directories(for owner: Owner, now: Date) throws -> [URL] {
        let entries = try manager.contentsOfDirectory(at: directory(owner.generation), includingPropertiesForKeys: nil)
        return try entries.filter { url in
            guard url.lastPathComponent != "targets" else { return false }
            let lifetime = manager.fileExists(atPath: url.appending(path: "item").path) ? Self.lifetime : 3600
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

    private func targetsFile(_ generation: UUID) -> URL {
        directory(generation).appending(path: "targets")
    }

    private func folder(_ item: Item) -> URL {
        directory(item.generation).appending(path: item.directory, directoryHint: .isDirectory)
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
