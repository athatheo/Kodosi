import Foundation

public struct TerminalPicture: Equatable, Sendable {
    public let sent: UInt64
    public let total: UInt64
    public let arrived: Bool

    public var fraction: Double {
        total == 0 ? 0 : min(1, Double(sent) / Double(total))
    }
}
