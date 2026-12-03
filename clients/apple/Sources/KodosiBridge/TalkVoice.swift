import Foundation

struct TalkVoice: Sendable {
    private var floor: Double?
    private var lastSound: Date?
    private static let rise = 3.0
    private static let margin = 12.0
    private static let quietest = -60.0

    init() {}

    mutating func hears(_ decibels: Double, at time: Date) -> Bool {
        let elapsed = lastSound.map { time.timeIntervalSince($0) } ?? 0
        lastSound = time
        guard let floor else {
            floor = decibels
            return false
        }
        self.floor = min(decibels, floor + Self.rise * elapsed)
        return decibels > max(floor, Self.quietest) + Self.margin
    }
}
