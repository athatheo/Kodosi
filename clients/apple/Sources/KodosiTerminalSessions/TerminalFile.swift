import Foundation

public struct TerminalFile: Equatable, Sendable {
    public let name: String?
    public let sent: UInt64
    public let total: UInt64
    public let arrived: Bool

    public var fraction: Double {
        total == 0 ? 0 : min(1, Double(sent) / Double(total))
    }
}
