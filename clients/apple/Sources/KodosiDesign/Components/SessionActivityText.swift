import KodosiBridge
import SwiftUI

public struct SessionActivityText: View {
    let session: RuntimeSession
    let fallback: String?
    let showsPlace: Bool
    let naming: Bool

    public init(session: RuntimeSession, fallback: String? = nil, showsPlace: Bool = false, naming: Bool = false) {
        self.session = session
        self.fallback = fallback
        self.showsPlace = showsPlace
        self.naming = naming
    }

    private var place: TerminalPlace? {
        showsPlace && session.activity == nil ? session.place : nil
    }

    private var words: String? {
        naming ? session.name : session.activity ?? fallback
    }

    public var body: some View {
        HStack(spacing: 5) {
            if let place {
                SessionPlace(place: place)
            } else if let words {
                Text(words).lineLimit(1)
            }
            if let progress = session.progress {
                Text(Double(progress) / 100, format: .percent).monospacedDigit().lineLimit(1)
                    .layoutPriority(1)
            }
        }
    }
}
