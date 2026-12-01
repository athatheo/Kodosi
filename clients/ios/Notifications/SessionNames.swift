import Foundation

nonisolated struct SessionNames: Codable, Equatable {
    struct Entry: Codable, Equatable {
        let name: String
        let computer: String?
        let computerId: String?
    }

    var sessions: [String: Entry] = [:]

    /// The saved file keeps its name and its key from when a session was called a terminal.
    private enum CodingKeys: String, CodingKey {
        case sessions = "terminals"
    }

    static let group = "group.com.kodosi.mobile"

    private static var file: URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?
            .appending(path: "terminal-names.json")
    }

    static func read() -> SessionNames? {
        guard let file, let data = try? Data(contentsOf: file) else { return nil }
        return try? JSONDecoder().decode(SessionNames.self, from: data)
    }

    func write() {
        guard let file = Self.file, let data = try? JSONEncoder().encode(self) else { return }
        try? data.write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    static func forget() {
        guard let file else { return }
        try? FileManager.default.removeItem(at: file)
    }
}
