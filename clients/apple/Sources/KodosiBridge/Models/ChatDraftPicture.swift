import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

public struct ChatDraftPicture: Identifiable, Equatable, Sendable {
    public let id = UUID()
    public let data: Data
    public let thumbnail: CGImage?

    private static let thumbnailPixels = 144

    public static func == (left: Self, right: Self) -> Bool {
        left.id == right.id
    }

    @concurrent
    public static func ready(_ data: Data?) async -> ChatDraftPicture? {
        guard let data, let ready = await AgentPicture.ready(data),
              let shown = CGImageSourceCreateWithData(ready as CFData, nil)
        else { return nil }
        return ChatDraftPicture(data: ready, thumbnail: AgentPicture.upright(shown, side: thumbnailPixels))
    }

    @concurrent
    static func ready(file: URL) async -> ChatDraftPicture? {
        let type = (try? file.resolvingSymlinksInPath().resourceValues(forKeys: [.contentTypeKey]))?.contentType
        guard type?.conforms(to: .image) == true else { return nil }
        return await ready(try? Data(contentsOf: file))
    }
}
