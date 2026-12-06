#if os(macOS)
    import AppKit
    import CoreGraphics
    import Foundation
    import ImageIO
    @testable import KodosiDesign
    import Testing
    import UniformTypeIdentifiers

    private func makePNG(width: Int, height: Int, alpha: UInt8 = 255) throws -> Data {
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.premultipliedLast.rawValue
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        for i in stride(from: 0, to: pixels.count, by: 4) {
            pixels[i] = 40
            pixels[i + 1] = 180
            pixels[i + 2] = 220
            pixels[i + 3] = alpha
        }
        let image = try pixels.withUnsafeMutableBytes { bytes -> CGImage in
            let context = try #require(CGContext(
                data: bytes.baseAddress,
                width: width,
                height: height,
                bitsPerComponent: 8,
                bytesPerRow: width * 4,
                space: colorSpace,
                bitmapInfo: bitmapInfo,
            ))
            return try #require(context.makeImage())
        }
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

    @Test func `static raster PNG decodes bounded in memory and falls back for animated GIF, SVG, and invalid bytes`() async throws {
        let png = try makePNG(width: 64, height: 48, alpha: 128)
        let decoded = try #require(await CanvasPicture.decoder.decode(png))
        #expect(decoded.width == 64 && decoded.height == 48)
        #expect(decoded.alphaInfo != .none && decoded.alphaInfo != .noneSkipFirst && decoded.alphaInfo != .noneSkipLast)

        let huge = try makePNG(width: 5000, height: 100)
        let bounded = try #require(await CanvasPicture.decoder.decode(huge))
        #expect(bounded.width <= CanvasPicture.maxPixelSide && bounded.height <= CanvasPicture.maxPixelSide)
        #expect(bounded.width == CanvasPicture.maxPixelSide)

        let gif = try makeAnimatedGIF()
        #expect(await CanvasPicture.decoder.decode(gif) == nil)

        let svg = Data("<svg xmlns='http://www.w3.org/2000/svg' width='32' height='32'><rect width='32' height='32'/></svg>".utf8)
        #expect(await CanvasPicture.decoder.decode(svg) == nil)

        #expect(await CanvasPicture.decoder.decode(Data()) == nil)
        #expect(await CanvasPicture.decoder.decode(Data("not an image".utf8)) == nil)
    }

    @Test func `canvas picture copy preserves PNG representation and scroll view bounds zoom and accessibility`() async throws {
        let png = try makePNG(width: 32, height: 24)
        let decoded = try #require(await CanvasPicture.decoder.decode(png))
        let copied = await CanvasPicture.pasteboardItems(data: png, image: decoded)
        #expect(copied.contains { $0.type == UTType.png.identifier && $0.data == png })

        await MainActor.run {
            let view = CanvasPictureScrollView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
            view.update(image: decoded, data: png, name: "chart.png")
            view.layoutSubtreeIfNeeded()
            #expect(view.documentView?.accessibilityRole() == .image)
            #expect(view.documentView?.accessibilityLabel() == "chart.png")
            view.setZoom(20)
            #expect(view.magnification == 8)
            view.setZoom(0.2)
            #expect(view.magnification == 1)
            view.releaseContent()
        }
    }
#endif
