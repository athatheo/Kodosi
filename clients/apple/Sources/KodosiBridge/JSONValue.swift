import Foundation

public enum JSONValue: Codable, Equatable, Sendable {
    case null
    case bool(Bool)
    case int(Int64)
    case uint(UInt64)
    case double(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public init(from decoder: any Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() {
            self = .null
        } else if let b = try? c.decode(Bool.self) {
            self = .bool(b)
        } else if let i = try? c.decode(Int64.self) {
            self = .int(i)
        } else if let u = try? c.decode(UInt64.self) {
            self = .uint(u)
        } else if let d = try? c.decode(Double.self) {
            self = .double(d)
        } else if let s = try? c.decode(String.self) {
            self = .string(s)
        } else if let a = try? c.decode([JSONValue].self) {
            self = .array(a)
        } else if let o = try? c.decode([String: JSONValue].self) {
            self = .object(o)
        } else {
            throw DecodingError.dataCorruptedError(
                in: c,
                debugDescription: "Cannot decode JSONValue",
            )
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case let .bool(b): try c.encode(b)
        case let .int(i): try c.encode(i)
        case let .uint(u): try c.encode(u)
        case let .double(d): try c.encode(d)
        case let .string(s): try c.encode(s)
        case let .array(a): try c.encode(a)
        case let .object(o): try c.encode(o)
        }
    }

    public func decode<T: Decodable>(as _: T.Type) throws -> T {
        if let fast = fastDecode(as: T.self) {
            return fast
        }
        let bytes = try JSONEncoder().encode(self)
        return try JSONDecoder().decode(T.self, from: bytes)
    }

    public var boolValue: Bool? {
        if case let .bool(value) = self {
            return value
        }
        return nil
    }

    public var int64Value: Int64? {
        switch self {
        case let .int(value): value
        case let .uint(value): Int64(exactly: value)
        default: nil
        }
    }

    public var uint64Value: UInt64? {
        switch self {
        case let .uint(value): value
        case let .int(value): UInt64(exactly: value)
        default: nil
        }
    }

    public var intValue: Int? {
        int64Value.flatMap(Int.init(exactly:))
    }

    public var doubleValue: Double? {
        switch self {
        case let .double(value): value
        case let .int(value): Double(value)
        case let .uint(value): Double(value)
        default: nil
        }
    }

    public var stringValue: String? {
        if case let .string(value) = self {
            return value
        }
        return nil
    }

    private func fastDecode<T>(as _: T.Type) -> T? {
        switch T.self {
        case is Bool.Type: return boolValue as? T
        case is String.Type: return stringValue as? T
        case is Int.Type: return intValue as? T
        case is Int64.Type: return int64Value as? T
        case is UInt64.Type: return uint64Value as? T
        case is UInt32.Type: return uint64Value.flatMap(UInt32.init(exactly:)) as? T
        case is Double.Type: return doubleValue as? T
        case is [String].Type:
            guard case let .array(items) = self else { return nil }
            var strings: [String] = []
            strings.reserveCapacity(items.count)
            for item in items {
                guard case let .string(value) = item else { return nil }
                strings.append(value)
            }
            return strings as? T
        default:
            return nil
        }
    }
}
