import CoreGraphics
import Foundation
import ImageIO
import KodosiKit

/// A picture that a person added to the message that they write, ready for an agent.
public struct ChatDraftPicture: Identifiable, Equatable, Sendable {
    public let id = UUID()
    /// The bytes that go to the agent.
    public let data: Data
    /// The picture upright, as small as the draft shows it.
    public let thumbnail: CGImage?

    /// The pictures that the runtime takes in one message, and their bytes together.
    public static let most = Int(KODOSI_MESSAGE_MAX_PICTURES)
    public static let mostBytes = Int(KODOSI_MESSAGE_MAX_PICTURE_BYTES)
    private static let thumbnailPixels = 144

    public enum Refusal: Equatable, Sendable {
        /// The bytes are no picture that this device reads.
        case unreadable
        /// The message would hold more pictures, or more of their bytes, than it takes.
        case full
        /// The runtime's words for why the message did not go.
        case unsent(String)
    }

    public static func == (left: Self, right: Self) -> Bool {
        left.id == right.id
    }

    /// The picture as the runtime's rule for every app has it go to an agent, with its thumbnail.
    /// `nil` when this device cannot read it.
    @concurrent
    static func ready(_ data: Data?) async -> ChatDraftPicture? {
        guard let data, let ready = await AgentPicture.ready(data),
              let shown = CGImageSourceCreateWithData(ready as CFData, nil)
        else { return nil }
        return ChatDraftPicture(data: ready, thumbnail: AgentPicture.upright(shown, side: thumbnailPixels))
    }
}
