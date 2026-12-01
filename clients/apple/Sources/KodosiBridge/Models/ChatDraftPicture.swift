import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// A picture that a person added to the message that they write, ready for an agent.
public struct ChatDraftPicture: Identifiable, Equatable, Sendable {
    public let id = UUID()
    /// The bytes that go to the agent.
    public let data: Data
    /// The picture upright, as small as the draft shows it.
    public let thumbnail: CGImage?

    private static let thumbnailPixels = 144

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

    /// The picture in the file at `file`, or in the file that it links to, or `nil` when the file holds
    /// no picture that this device reads.
    @concurrent
    static func ready(file: URL) async -> ChatDraftPicture? {
        let type = (try? file.resolvingSymlinksInPath().resourceValues(forKeys: [.contentTypeKey]))?.contentType
        guard type?.conforms(to: .image) == true else { return nil }
        return await ready(try? Data(contentsOf: file))
    }
}
