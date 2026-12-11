import Foundation
import KodosiKit

public struct RuntimeEvent: Decodable, Sendable {
    public let type: String
    public let accountUserId: String?
    public let accountEpoch: UInt64
    public let payload: [String: JSONValue]
    private let sessions: [RuntimeSession]?

    public init(from decoder: any Decoder) throws {
        let envelope = try decoder.container(keyedBy: CodingKeys.self)
        type = try envelope.decode(String.self, forKey: .type)
        guard !type.isEmpty else {
            throw DecodingError.dataCorruptedError(forKey: .type, in: envelope, debugDescription: "Invalid runtime event envelope")
        }
        accountEpoch = try envelope.decode(UInt64.self, forKey: .accountEpoch)
        accountUserId = try envelope.decode(String?.self, forKey: .accountUserId)
        if type == "sessions.snapshot" {
            sessions = try envelope.decode([RuntimeSession].self, forKey: .sessions)
            payload = [:]
        } else {
            sessions = nil
            payload = try decoder.singleValueContainer().decode([String: JSONValue].self)
        }
    }

    private enum CodingKeys: String, CodingKey { case type, accountUserId, accountEpoch, sessions }

    public func string(_ key: String) -> String? {
        payload[key]?.stringValue
    }

    public func bool(_ key: String) -> Bool? {
        payload[key]?.boolValue
    }

    public func uint(_ key: String) -> UInt64? {
        payload[key]?.uint64Value
    }

    public func value<T: Decodable>(_ key: String, as type: T.Type = T.self) throws -> T {
        if key == "sessions", let sessions, let value = sessions as? T {
            return value
        }
        guard let value = payload[key] else {
            throw RuntimeError.invalidResponse(String(localized: "Kodosi got an incomplete answer.", bundle: .module))
        }
        return try value.decode(as: type)
    }

    public static let refreshes: Set<String> = ["session.list", "auth.refresh", "friends.refresh", "devices.refresh", "project.list"]

    public var failedRefresh: Bool {
        type.hasSuffix(".error") && Self.refreshes.contains(string("operation") ?? "")
    }

    public var refused: Bool {
        payload["refused"] == .bool(true)
    }
}

public enum RuntimeError: LocalizedError, Equatable {
    case unavailable
    case rejected(Int32)
    case invalidResponse(String)
    case operation(String)
    case timedOut
    case accountChanged
    case refused(String)

    public var errorDescription: String? {
        switch self {
        case .unavailable: String(localized: "Kodosi is not ready.", bundle: .module)
        case let .rejected(code): Self.words(for: code) ?? String(localized: "That did not work.", bundle: .module)
        case let .invalidResponse(message), let .operation(message), let .refused(message): message
        case .timedOut: String(localized: "Kodosi cannot tell if that worked. Check before you try again.", bundle: .module)
        case .accountChanged: String(localized: "Your account changed before that finished.", bundle: .module)
        }
    }

    public static func words(for code: Int32) -> String? {
        var words = [CChar](repeating: 0, count: Int(KODOSI_FAILURE_WORDS_BYTES))
        guard kodosi_failure_words(code, &words, UInt(words.count)) == 1 else { return nil }
        return String(decoding: words.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
    }
}

public struct RuntimeCommand: Encodable, Sendable {
    public let type: String
    public var fields: [String: JSONValue] = [:]

    public init(type: String, fields: [String: JSONValue] = [:]) {
        self.type = type
        self.fields = fields
    }

    public func encode(to encoder: any Encoder) throws {
        var value = fields
        value["type"] = .string(type)
        try value.encode(to: encoder)
    }
}

public struct RuntimeCommandEnvelope<Command: Encodable>: Encodable {
    public let accountUserId: String?
    public let accountEpoch: UInt64
    public let command: Command

    public init(accountUserId: String?, accountEpoch: UInt64, command: Command) {
        self.accountUserId = accountUserId
        self.accountEpoch = accountEpoch
        self.command = command
    }

    private enum CodingKeys: String, CodingKey { case accountUserId, accountEpoch }

    public func encode(to encoder: any Encoder) throws {
        try command.encode(to: encoder)
        var envelope = encoder.container(keyedBy: CodingKeys.self)
        try envelope.encode(accountUserId, forKey: .accountUserId)
        try envelope.encode(accountEpoch, forKey: .accountEpoch)
    }
}
