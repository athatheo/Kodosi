#if os(macOS)
    import CoreGraphics
    import Foundation
    import ImageIO
    @testable import KodosiDesign
    import Testing
    import UniformTypeIdentifiers

    private func makePNG(width: Int, height: Int, alpha: UInt8 = 255) throws -> Data {
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.premultipliedLast.rawValue
        let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                             bytesPerRow: width * 4, space: colorSpace, bitmapInfo: bitmapInfo))
        context.setFillColor(red: 0.16, green: 0.7, blue: 0.86, alpha: CGFloat(alpha) / 255)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let image = try #require(context.makeImage())
        let out = NSMutableData()
        let dest = try #require(CGImageDestinationCreateWithData(out, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(dest, image, nil)
        #expect(CGImageDestinationFinalize(dest))
        return out as Data
    }

    private func makeAnimatedGIF() throws -> Data {
        let frameA = try #require(CGImageSourceCreateWithData(makePNG(width: 8, height: 8) as CFData, nil).flatMap {
            CGImageSourceCreateImageAtIndex($0, 0, nil)
        })
        let frameB = try #require(CGImageSourceCreateWithData(makePNG(width: 8, height: 8) as CFData, nil).flatMap {
            CGImageSourceCreateImageAtIndex($0, 0, nil)
        })
        let out = NSMutableData()
        let dest = try #require(CGImageDestinationCreateWithData(out, UTType.gif.identifier as CFString, 2, nil))
        let props: CFDictionary = [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFDelayTime: 0.1]] as CFDictionary
        CGImageDestinationAddImage(dest, frameA, props)
        CGImageDestinationAddImage(dest, frameB, props)
        #expect(CGImageDestinationFinalize(dest))
        return out as Data
    }

    @Test func `a transparent raster keeps its alpha while animated vector and unsupported pictures stay in Quick Look`() async throws {
        let png = try makePNG(width: 64, height: 48, alpha: 128)
        let decoded = try #require(await CanvasPicture.decoder.decode(png))
        #expect(decoded.width == 64 && decoded.height == 48)
        #expect(decoded.alphaInfo != .none && decoded.alphaInfo != .noneSkipFirst && decoded.alphaInfo != .noneSkipLast)

        let gif = try makeAnimatedGIF()
        #expect(await CanvasPicture.decoder.decode(gif) == nil)

        let svg = Data("<svg xmlns='http://www.w3.org/2000/svg' width='32' height='32'><rect width='32' height='32'/></svg>".utf8)
        #expect(await CanvasPicture.decoder.decode(svg) == nil)

        #expect(await CanvasPicture.decoder.decode(Data()) == nil)
        #expect(await CanvasPicture.decoder.decode(Data("not an image".utf8)) == nil)
    }

    @Test func `a bounded canvas picture still copies the original full resolution PNG`() async throws {
        let png = try makePNG(width: 5000, height: 100)
        let decoded = try #require(await CanvasPicture.decoder.decode(png))
        #expect(decoded.width == CanvasPicture.maxPixelSide && decoded.height < 100)
        let copied = await CanvasPicture.pasteboardItems(data: png, image: decoded)
        #expect(copied.contains { $0.type == UTType.png.identifier && $0.data == png })
    }
#endif
