#if os(macOS)
    import CoreGraphics
    import Foundation
    import ImageIO
    @testable import KodosiDesign
    import Testing
    import UniformTypeIdentifiers

    private func makePNG(width: Int, height: Int) throws -> Data {
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.premultipliedLast.rawValue
        let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                             bytesPerRow: width * 4, space: colorSpace, bitmapInfo: bitmapInfo))
        context.setFillColor(red: 0.16, green: 0.7, blue: 0.86, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let image = try #require(context.makeImage())
        let out = NSMutableData()
        let dest = try #require(CGImageDestinationCreateWithData(out, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(dest, image, nil)
        #expect(CGImageDestinationFinalize(dest))
        return out as Data
    }

    @Test func `a bounded canvas picture still copies the original full resolution PNG`() async throws {
        let png = try makePNG(width: 5000, height: 100)
        let decoded = try #require(await CanvasPicture.decoder.decode(png))
        #expect(decoded.width == CanvasPicture.maxPixelSide && decoded.height < 100)
        let copied = await CanvasPicture.pasteboardItems(data: png, image: decoded)
        #expect(copied.contains { $0.type == UTType.png.identifier && $0.data == png })
    }
#endif
