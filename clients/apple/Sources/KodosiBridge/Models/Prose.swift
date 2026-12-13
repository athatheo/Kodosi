import Foundation
import KodosiKit

public struct ProseBlock: Equatable, Sendable {
    public enum Body: Equatable, Sendable {
        case text([ProseRun])
        case heading(level: Int, [ProseRun])
        case code(language: String, text: String)
        case table(ProseTable)
        case rule
    }

    public enum Mark: Equatable, Sendable {
        case bullet
        case number(UInt64)
        case done
        case todo
    }

    public let body: Body
    public let lists: [Int]
    public let quote: Int
    public let mark: Mark?

    public init(body: Body, lists: [Int], quote: Int, mark: Mark?) {
        self.body = body
        self.lists = lists
        self.quote = quote
        self.mark = mark
    }

    public static func blocks(of text: String, folder: String? = nil, shown: [String] = []) -> [ProseBlock] {
        let folder = Array((folder ?? "").utf8)
        let shown = Array(shown.joined(separator: "\n").utf8)
        return readProse(text) { words, out in
            kodosi_prose(
                words.baseAddress, UInt(words.count), folder, UInt(folder.count), shown, UInt(shown.count),
                out.baseAddress, UInt(out.count),
            )
        } ?? []
    }

    /// Resume at the UTF-8 offset and drawing count supplied by the last reading.
    public static func written(_ text: String, from: Int, folder: String?, shown: [String], drawn: Int) -> ProseWritten {
        let folder = Array((folder ?? "").utf8)
        let shown = Array(shown.joined(separator: "\n").utf8)
        return readProse(text, from: from) { words, out in
            kodosi_prose_written(
                words.baseAddress, UInt(words.count), folder, UInt(folder.count), shown, UInt(shown.count),
                UInt(drawn), out.baseAddress, UInt(out.count),
            )
        } ?? ProseWritten(blocks: [], settled: 0, from: 0, drawn: drawn)
    }
}

/// Borrow the unread bytes for this call and decode directly from the runtime's
/// output buffer. A result larger than the first buffer reports the size needed.
private func readProse<Result: Decodable>(
    _ text: String, from: Int = 0,
    render: (UnsafeBufferPointer<UInt8>, UnsafeMutableBufferPointer<UInt8>) -> Int64,
) -> Result? {
    var text = text
    return text.withUTF8 { bytes in
        guard (0 ... bytes.count).contains(from) else { return nil }
        let words = UnsafeBufferPointer(rebasing: bytes[from...])
        var data = Data(count: max(4096, words.count * 4))
        func read() -> Int {
            data.withUnsafeMutableBytes { buffer in
                Int(render(words, buffer.bindMemory(to: UInt8.self)))
            }
        }
        var length = read()
        if length > data.count {
            data = Data(count: length)
            length = read()
        }
        guard (0 ... data.count).contains(length) else { return nil }
        return try? JSONDecoder().decode(Result.self, from: data.prefix(length))
    }
}

public struct ProseWritten: Sendable, Decodable {
    public let blocks: [ProseBlock]
    public let settled: Int
    public let from: Int
    public let drawn: Int
}

public struct ProseRun: Equatable, Sendable {
    public let text: String
    public let strong: Bool
    public let emphasis: Bool
    public let code: Bool
    public let struck: Bool
    public let link: String?
    public let file: String?
    public let mention: Int?

    public static func runs(of text: String, names: [[String]] = []) -> [ProseRun] {
        let names = names.isEmpty ? [] : (try? JSONEncoder().encode(names)).map(Array.init) ?? []
        let decoded: [ProseRun]? = readProse(text) { words, out in
            kodosi_prose_inline(
                words.baseAddress, UInt(words.count), names, UInt(names.count), out.baseAddress, UInt(out.count),
            )
        }
        return decoded ?? [ProseRun(
            text: text, strong: false, emphasis: false, code: false, struck: false, link: nil, file: nil, mention: nil,
        )]
    }
}

public struct ProseTable: Equatable, Sendable {
    public enum Side: String, Sendable, Decodable {
        case start, center, end
    }

    public let sides: [Side]
    public let header: [[ProseRun]]
    public let rows: [[[ProseRun]]]
}

public extension [ProseRun] {
    var plain: String {
        map(\.text).joined()
    }
}

extension ProseBlock: Decodable {
    private enum Key: String, CodingKey {
        case kind, lists, quote, mark, number, level, runs, language, text, sides, header, rows
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: Key.self)
        lists = try values.decode([Int].self, forKey: .lists)
        quote = try values.decode(Int.self, forKey: .quote)
        mark = switch try values.decodeIfPresent(String.self, forKey: .mark) {
        case "bullet": .bullet
        case "number": try .number(values.decode(UInt64.self, forKey: .number))
        case "done": .done
        case "todo": .todo
        default: nil
        }
        body = switch try values.decode(String.self, forKey: .kind) {
        case "heading":
            try .heading(level: values.decode(Int.self, forKey: .level), values.decode([ProseRun].self, forKey: .runs))
        case "code":
            try .code(language: values.decode(String.self, forKey: .language), text: values.decode(String.self, forKey: .text))
        case "table":
            try .table(ProseTable(
                sides: values.decode([ProseTable.Side].self, forKey: .sides),
                header: values.decode([[ProseRun]].self, forKey: .header),
                rows: values.decode([[[ProseRun]]].self, forKey: .rows),
            ))
        case "rule":
            .rule
        default:
            try .text(values.decode([ProseRun].self, forKey: .runs))
        }
    }
}

extension ProseRun: Decodable {
    private enum Key: String, CodingKey {
        case text, strong, emphasis, code, struck, link, file, mention
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: Key.self)
        text = try values.decode(String.self, forKey: .text)
        strong = try values.decodeIfPresent(Bool.self, forKey: .strong) ?? false
        emphasis = try values.decodeIfPresent(Bool.self, forKey: .emphasis) ?? false
        code = try values.decodeIfPresent(Bool.self, forKey: .code) ?? false
        struck = try values.decodeIfPresent(Bool.self, forKey: .struck) ?? false
        link = try values.decodeIfPresent(String.self, forKey: .link)
        file = try values.decodeIfPresent(String.self, forKey: .file)
        mention = try values.decodeIfPresent(Int.self, forKey: .mention)
    }
}
