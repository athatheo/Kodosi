import CoreGraphics
import Foundation
import ImageIO
@testable import KodosiBridge
@testable import KodosiDesign
import KodosiKit
import Testing
import UniformTypeIdentifiers

@Test(arguments: [UTType.heic, .jpeg])
func `photo encoding strips location and preserves orientation`(_ type: UTType) throws {
    let photo = try rotatedPhoto(type)
    let source = try #require(CGImageSourceCreateWithData(photo as CFData, nil))
    let data = try #require(AgentPicture.encoded(source, side: 64, alpha: false))
    let sent = try Sent(data)
    #expect(sent.upright && !sent.located)
    #expect(sent.height > sent.width && sent.redOnTop)
}

@Test(arguments: [false, true])
func `oversized pictures keep transparency within the attachment limit`(transparent: Bool) throws {
    let noise = try picture(.png, width: 1200, height: 1200, noise: transparent ? 0x7F : 0xFF)
    try #require(noise.count > Int(KODOSI_PICTURE_MAX_BYTES))
    let source = try #require(CGImageSourceCreateWithData(noise as CFData, nil))
    let data = try #require(AgentPicture.encoded(source, side: 1200, alpha: true))
    #expect(data.count <= Int(KODOSI_PICTURE_MAX_BYTES))
    let sent = try Sent(data)
    #expect(!transparent || sent.hasAlpha)
}

@MainActor
@Test func `Notes ink requires an explicit draft and cannot displace another attachment`() throws {
    let png = try picture(.png, width: 128, height: 64, noise: 0xFF)
    let ink = png.base64EncodedString()
    for immediate in [true, nil] {
        #expect(NotesSharePayload(text: "Sketch", immediate: immediate, ink: ink).draftInk == nil)
    }
    let data = try #require(NotesSharePayload(text: "Sketch", immediate: false, ink: ink).draftInk)
    #expect(data == png)
    let draft = DraftAttachments()
    for _ in 0 ..< draft.room {
        try #require(draft.add(ChatDraftPicture(data: data, thumbnail: nil)))
    }
    let kept = draft.pictures
    #expect(!draft.add(ChatDraftPicture(data: data, thumbnail: nil)))
    #expect(draft.pictures == kept)
}

private struct Sent {
    let hasAlpha: Bool
    let width: Int
    let height: Int
    let upright: Bool
    let located: Bool
    let redOnTop: Bool

    init(_ data: Data) throws {
        let source = try #require(CGImageSourceCreateWithData(data as CFData, nil))
        let properties = try #require(CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any])
        hasAlpha = properties[kCGImagePropertyHasAlpha] as? Bool == true
        width = try #require(properties[kCGImagePropertyPixelWidth] as? Int)
        height = try #require(properties[kCGImagePropertyPixelHeight] as? Int)
        upright = (properties[kCGImagePropertyOrientation] as? Int ?? 1) == 1
        located = properties[kCGImagePropertyGPSDictionary] != nil
        let image = try #require(CGImageSourceCreateImageAtIndex(source, 0, nil))
        let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                             space: CGColorSpaceCreateDeviceRGB(),
                                             bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        let pixels = try #require(context.data?.bindMemory(to: UInt8.self, capacity: width * height * 4))
        let top = (pixels[width * 2], pixels[width * 2 + 2])
        let bottom = (pixels[(height - 1) * width * 4 + width * 2], pixels[(height - 1) * width * 4 + width * 2 + 2])
        redOnTop = top.0 > top.1 && bottom.1 > bottom.0
    }
}

private func rotatedPhoto(_ type: UTType) throws -> Data {
    let width = 128
    let height = 64
    let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                         space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
    context.setFillColor(red: 0.9, green: 0.1, blue: 0.1, alpha: 1)
    context.fill(CGRect(x: 0, y: 0, width: width / 2, height: height))
    context.setFillColor(red: 0.1, green: 0.1, blue: 0.9, alpha: 1)
    context.fill(CGRect(x: width / 2, y: 0, width: width - width / 2, height: height))
    return try encoded(type, context.makeImage(), [
        kCGImagePropertyOrientation: 6,
        kCGImagePropertyGPSDictionary: [kCGImagePropertyGPSLatitude: 37.33, kCGImagePropertyGPSLatitudeRef: "N"],
    ])
}

private func picture(_ type: UTType, width: Int, height: Int, noise cover: UInt8) throws -> Data {
    let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                         space: CGColorSpaceCreateDeviceRGB(),
                                         bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    let count = width * height * 4
    let pixels = try #require(context.data?.bindMemory(to: UInt8.self, capacity: count))
    arc4random_buf(pixels, count)
    for alpha in stride(from: 3, to: count, by: 4) {
        pixels[alpha] = cover
        for color in alpha - 3 ..< alpha {
            pixels[color] &= cover
        }
    }
    return try encoded(type, context.makeImage(), nil)
}

private func encoded(_ type: UTType, _ image: CGImage?, _ properties: [CFString: Any]?) throws -> Data {
    let image = try #require(image)
    let data = NSMutableData()
    let destination = try #require(CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil))
    CGImageDestinationAddImage(destination, image, properties as CFDictionary?)
    try #require(CGImageDestinationFinalize(destination))
    return data as Data
}
