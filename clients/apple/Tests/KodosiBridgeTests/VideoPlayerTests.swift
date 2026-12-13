import CoreVideo
import KodosiBridge
@testable import KodosiDesign
import QuartzCore
import Testing

private func makeFrame() throws -> CVReadOnlyPixelBuffer {
    let attributes = CVPixelBufferCreationAttributes(
        pixelFormatType: .init(rawValue: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
        size: .init(width: 32, height: 16), compatibility: [.metalTexture],
    )
    return try CVReadOnlyPixelBuffer(CVMutablePixelBuffer(attributes))
}

@MainActor
@Test func `leaving a resting canvas keeps its frame and crop without a pixel copy`() throws {
    let frame = try makeFrame()
    let region = CGRect(x: 8, y: 4, width: 32, height: 16)
    let player = VideoPlayer(layer: CAMetalLayer())
    #expect(player.still() == nil)
    player.seed(VideoStill(buffer: frame, region: region))
    player.stop()
    let kept = try #require(player.still())
    #expect(kept.buffer === frame)
    #expect(kept.region == region)
}

@Test func `only the latest picture is taken when the right drawable arrives`() throws {
    var pictures = VideoPictures()
    let small = CGSize(width: 640, height: 360)
    let large = CGSize(width: 960, height: 540)
    pictures.size = small
    #expect(pictures.request() == false)
    pictures.newest = try VideoStill(buffer: makeFrame(), region: nil)
    #expect(pictures.request() == true)
    let latest = try makeFrame()
    pictures.newest = VideoStill(buffer: latest, region: nil)
    pictures.size = large
    #expect(pictures.request() == false)
    #expect(pictures.take(for: small) == nil)
    #expect(pictures.missed() == true)
    #expect(pictures.take(for: large)?.buffer === latest)
    #expect(pictures.request() == true)
    #expect(pictures.take(for: large)?.buffer === latest)
}

@Test func `a missing drawable gets a bounded retry that a new picture can renew`() throws {
    var pictures = VideoPictures()
    pictures.newest = try VideoStill(buffer: makeFrame(), region: nil)
    #expect(pictures.request() == true)
    #expect(pictures.missed() == true)
    pictures.newest = try VideoStill(buffer: makeFrame(), region: nil)
    #expect(pictures.request() == false)
    #expect(pictures.missed() == true)
    #expect(pictures.missed() == false)
    #expect(pictures.request() == true)
}

@MainActor
@Test func `moving displays can change the scale without changing the pixel dimensions`() {
    let layer = CAMetalLayer()
    let player = VideoPlayer(layer: layer)
    let pixels = CGSize(width: 640, height: 360)
    player.resize(to: pixels, scale: 1)
    player.resize(to: CGSize(width: 320, height: 180), scale: 2)
    #expect(layer.contentsScale == 2)
    #expect(layer.drawableSize == pixels)
}
