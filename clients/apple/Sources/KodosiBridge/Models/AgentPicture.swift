import CoreGraphics
import Foundation
import ImageIO
import KodosiKit
import Synchronization
import UniformTypeIdentifiers

public enum AgentPicture {
    private static let decideSide = Mutex<@Sendable ([UInt8], UInt32, UInt32, UInt64) -> UInt32> { head, width, height, length in
        kodosi_picture_side(head, UInt(head.count), width, height, length)
    }

    static func setPictureSide(_ decide: @escaping @Sendable ([UInt8], UInt32, UInt32, UInt64) -> UInt32) {
        decideSide.withLock { $0 = decide }
    }

    @concurrent
    public static func ready(_ data: Data) async -> Data? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int,
              let height = properties[kCGImagePropertyPixelHeight] as? Int
        else { return nil }
        let head = [UInt8](data.prefix(Int(KODOSI_PICTURE_HEAD_BYTES)))
        let decide = decideSide.withLock { $0 }
        let side = decide(head, UInt32(clamping: width), UInt32(clamping: height), UInt64(data.count))
        let alpha = properties[kCGImagePropertyHasAlpha] as? Bool == true
        return side == 0 ? data : encoded(source, side: Int(side), alpha: alpha)
    }

    @concurrent
    public static func write(_ pictures: [Data]) async throws -> [URL] {
        var files: [URL] = []
        do {
            for picture in pictures {
                let file = FileManager.default.temporaryDirectory.appending(path: "kodosi-picture-\(UUID().uuidString)")
                try picture.write(to: file, options: [.atomic, .completeFileProtection])
                files.append(file)
            }
            return files
        } catch {
            remove(files)
            throw error
        }
    }

    public static func remove(_ files: [URL]) {
        for file in files {
            try? FileManager.default.removeItem(at: file)
        }
    }

    private static func encoded(_ source: CGImageSource, side: Int, alpha: Bool) -> Data? {
        var side = side
        var png = alpha
        while side > 0, let image = upright(source, side: side) {
            guard let data = encoded(image, png: png) else { return nil }
            if data.count <= Int(KODOSI_PICTURE_MAX_BYTES) {
                return data
            }
            if png, opaque(image) {
                png = false
            } else {
                side = side * 3 / 4
            }
        }
        return nil
    }

    private static func encoded(_ image: CGImage, png: Bool) -> Data? {
        let data = NSMutableData()
        let type = png ? UTType.png : UTType.jpeg
        guard let destination = CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil) else { return nil }
        let quality = [kCGImageDestinationLossyCompressionQuality: Double(KODOSI_PICTURE_QUALITY) / 100] as CFDictionary
        CGImageDestinationAddImage(destination, image, png ? nil : quality)
        return CGImageDestinationFinalize(destination) ? data as Data : nil
    }

    private static func opaque(_ image: CGImage) -> Bool {
        let (width, height) = (image.width, image.height)
        guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return false }
        let all = CGRect(x: 0, y: 0, width: width, height: height)
        context.clear(all)
        context.draw(image, in: all)
        guard let pixels = context.data?.bindMemory(to: UInt8.self, capacity: width * height * 4) else { return false }
        return stride(from: 3, to: width * height * 4, by: 4).allSatisfy { pixels[$0] == .max }
    }

    static func upright(_ source: CGImageSource, side: Int) -> CGImage? {
        CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: side,
            kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceShouldCacheImmediately: true,
        ] as CFDictionary)
    }
}
