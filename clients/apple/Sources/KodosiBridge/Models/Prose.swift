import Foundation
import KodosiKit

/// A block of an agent's words. The runtime reads the agent's Markdown into the same blocks for
/// every app, in the order that the app draws them.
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
    /// The lists that the block is in, from the outer one: the length of the longest number of
    /// each, and 0 for a list of bullets.
    public let lists: [Int]
    public let quote: Int
    /// The sign of an item of a list, on the first block of the item.
    public let mark: Mark?

    /// `folder` is the folder of the agent's terminal, from which a path in the words names a file.
    /// `shown` are the paths of the files that the terminal's canvas shows: the name of one of them
    /// in the words leads to it.
    public static func blocks(of text: String, folder: String? = nil, shown: [String] = []) -> [ProseBlock] {
        let text = Array(text.utf8)
        let folder = Array((folder ?? "").utf8)
        let shown = Array(shown.joined(separator: "\n").utf8)
        var blocks = [UInt8](repeating: 0, count: max(4096, text.count * 4))
        func read() -> Int {
            Int(kodosi_prose(
                text, UInt(text.count), folder, UInt(folder.count), shown, UInt(shown.count), &blocks, UInt(blocks.count),
            ))
        }
        var length = read()
        if length > blocks.count {
            blocks = [UInt8](repeating: 0, count: length)
            length = read()
        }
        guard (0 ... blocks.count).contains(length) else { return [] }
        return (try? JSONDecoder().decode([ProseBlock].self, from: Data(blocks.prefix(length)))) ?? []
    }
}

public struct ProseRun: Equatable, Sendable {
    public let text: String
    public let strong: Bool
    public let emphasis: Bool
    public let code: Bool
    public let struck: Bool
    /// The web or mail address that the words lead to.
    public let link: String?
    /// The file that the words name, from the root or from the person's home (`~/`).
    public let file: String?
    /// The place of the name that the words mention with `@` in the names that the person can
    /// mention.
    public let mention: Int?

    /// The runs of a person's words, as people write to each other: Markdown within lines only,
    /// with each space and line as written. `names` are the names that the person can mention with
    /// `@`.
    public static func runs(of text: String, names: [String] = []) -> [ProseRun] {
        let words = Array(text.utf8)
        let names = (try? JSONEncoder().encode(names)).map(Array.init) ?? []
        var runs = [UInt8](repeating: 0, count: max(4096, words.count * 4))
        func read() -> Int {
            Int(kodosi_prose_inline(words, UInt(words.count), names, UInt(names.count), &runs, UInt(runs.count)))
        }
        var length = read()
        if length > runs.count {
            runs = [UInt8](repeating: 0, count: length)
            length = read()
        }
        let decoded = (0 ... runs.count).contains(length)
            ? try? JSONDecoder().decode([ProseRun].self, from: Data(runs.prefix(length))) : nil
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
