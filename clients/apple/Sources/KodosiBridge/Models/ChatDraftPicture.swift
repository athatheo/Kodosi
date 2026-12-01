import CoreGraphics
import Foundation
import ImageIO
import KodosiKit
import UniformTypeIdentifiers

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

    /// The picture as the runtime's rule for every app has it go to an agent: as it is, or encoded
    /// again. `nil` when this device cannot read it.
    @concurrent
    static func ready(_ data: Data?) async -> ChatDraftPicture? {
        guard let data,
              let source = CGImageSourceCreateWithData(data as CFData, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int,
              let height = properties[kCGImagePropertyPixelHeight] as? Int
        else { return nil }
        let head = [UInt8](data.prefix(16))
        let side = kodosi_picture_side(head, UInt(head.count), UInt32(clamping: width), UInt32(clamping: height), UInt64(data.count))
        let opaque = properties[kCGImagePropertyHasAlpha] as? Bool != true
        guard let ready = side == 0 ? data : encoded(source, side: Int(side), opaque: opaque),
              let shown = CGImageSourceCreateWithData(ready as CFData, nil)
        else { return nil }
        return ChatDraftPicture(data: ready, thumbnail: upright(shown, side: thumbnailPixels))
    }

    /// The picture upright with `side` pixels on its longest side, without the metadata of the
    /// original such as where a photo was taken: a JPEG when it is opaque, else a PNG.
    static func encoded(_ source: CGImageSource, side: Int, opaque: Bool) -> Data? {
        guard let image = upright(source, side: side) else { return nil }
        let data = NSMutableData()
        let type = opaque ? UTType.jpeg : UTType.png
        guard let destination = CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil) else { return nil }
        let quality = [kCGImageDestinationLossyCompressionQuality: Double(KODOSI_PICTURE_QUALITY) / 100] as CFDictionary
        CGImageDestinationAddImage(destination, image, opaque ? quality : nil)
        return CGImageDestinationFinalize(destination) ? data as Data : nil
    }

    private static func upright(_ source: CGImageSource, side: Int) -> CGImage? {
        CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: side,
            kCGImageSourceCreateThumbnailWithTransform: true,
        ] as CFDictionary)
    }
}
