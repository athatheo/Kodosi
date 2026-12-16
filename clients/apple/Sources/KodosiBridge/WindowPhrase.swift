import Foundation
import Synchronization

/// Only the audio tap updates the detector. The action path can see an onset
/// even before the next UI meter update or transcript has reached the main actor.
package final class WindowMeter: @unchecked Sendable {
    private var detector = TalkVoice()
    private let latest = Atomic<TimeInterval>(-.infinity)

    var position: TimeInterval { latest.load(ordering: .acquiring) }

    package func take(_ level: Double, at position: TimeInterval) {
        if detector.hears(level, at: Date(timeIntervalSinceReferenceDate: position)) {
            latest.store(position, ordering: .releasing)
        }
    }
}

/// Window commands have a short endpoint and no tentative-text fallback.
struct WindowPhrase {
    enum Step: Equatable { case wait, settle, discard, commit(String) }

    private static let pause: TimeInterval = 0.35
    private var words = TalkWords()
    private var quiet: Date?
    private var settling: Date?
    private var latest = -Double.infinity
    private var through = -Double.infinity
    private var sealed = -Double.infinity
    private(set) var voiced = -Double.infinity

    var text: String { words.text }

    mutating func sound(through position: TimeInterval, at now: Date) -> Bool {
        guard position > voiced else { return false }
        if let quiet, now.timeIntervalSince(quiet) >= Self.pause { discard() }
        voiced = position
        let onset = quiet == nil
        quiet = now
        return onset
    }

    mutating func hear(_ result: TalkResult, at now: Date) -> Bool {
        guard result.start.isFinite, result.end.isFinite, result.end > result.start,
              result.start >= max(through, sealed) - 0.001, result.end > max(through, sealed) else { return false }
        let onset = quiet == nil
        if onset || !result.final && settling == nil && voiced <= through { quiet = now }
        latest = max(latest, result.end)
        if result.final { sealed = result.end }
        words.hear(result)
        return onset
    }

    mutating func tick(at now: Date) -> Step {
        guard let quiet, now.timeIntervalSince(quiet) >= Self.pause else { return .wait }
        // A partial often includes trailing silence that the final trims.
        // Require coverage of the speech, not the padding.
        let covered = voiced > through ? sealed + 0.12 >= voiced : sealed >= latest
        if words.confirmed, covered {
            let text = words.text.trimmingCharacters(in: .whitespacesAndNewlines)
            discard()
            return .commit(text)
        }
        guard let settling else {
            settling = now
            return .settle
        }
        guard now.timeIntervalSince(settling) >= 1.5 else { return .wait }
        discard()
        return .discard
    }

    private mutating func discard() {
        through = max(latest, voiced)
        words = TalkWords()
        quiet = nil
        settling = nil
    }

    static func normalized(_ text: String) -> String {
        text.lowercased().trimmingCharacters(in: .whitespacesAndNewlines.union(.init(charactersIn: ".!。！")))
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }
}
