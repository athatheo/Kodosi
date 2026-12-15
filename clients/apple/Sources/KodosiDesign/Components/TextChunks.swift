public enum TextChunks {
    static func exceeds(_ text: String, lines maxLines: Int, bytes maxBytes: Int) -> Bool {
        if text.utf8.count > maxBytes { return true }
        var lines = 1
        for byte in text.utf8 where byte == 0x0A {
            lines += 1
            if lines > maxLines { return true }
        }
        return false
    }

    public static func cappedHead(_ text: String, maxBytes: Int) -> (text: String, truncated: Bool) {
        guard text.utf8.count > maxBytes else { return (text, false) }
        var bytes = 0
        let head = text.prefix { character in
            bytes += character.utf8.count
            return bytes <= maxBytes
        }
        return (String(head), true)
    }

    static func cappedTail(_ text: String, maxBytes: Int) -> (text: String, truncated: Bool) {
        guard text.utf8.count > maxBytes else { return (text, false) }
        var index = text.endIndex
        var bytes = 0
        while index > text.startIndex {
            let prev = text.index(before: index)
            bytes += text[prev].utf8.count
            if bytes > maxBytes { break }
            index = prev
        }
        if let newline = text[index...].firstIndex(of: "\n"), text.distance(from: index, to: newline) < 200 {
            let after = text.index(after: newline)
            if after < text.endIndex {
                index = after
            }
        }
        return (String(text[index...]), true)
    }

    public static func split(_ text: String) -> [String] {
        var result: [String] = []
        var start = text.startIndex
        var lines = 0
        var bytes = 0
        for index in text.indices {
            let char = text[index]
            bytes += char.utf8.count
            if char == "\n" { lines += 1 }
            guard lines >= 40 || bytes >= 2400 else { continue }
            let next = text.index(after: index)
            let end = char == "\n" ? index : next
            result.append(String(text[start ..< end]))
            start = next
            lines = 0
            bytes = 0
        }
        if start < text.endIndex {
            result.append(String(text[start...]))
        }
        return result
    }
}
