import Foundation

/// A file on its way to the session's computer: a pasted or dropped one, or one for its canvas.
public struct TerminalFile: Equatable, Sendable {
    /// The file's name, or `nil` for a pasted picture.
    public let name: String?
    public let sent: UInt64
    public let total: UInt64
    public let arrived: Bool

    public var fraction: Double {
        total == 0 ? 0 : min(1, Double(sent) / Double(total))
    }
}
