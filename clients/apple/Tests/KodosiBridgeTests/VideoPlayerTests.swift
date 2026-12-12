import CoreVideo
import KodosiBridge
@testable import KodosiDesign
import QuartzCore
import Testing

@MainActor
@Test func `leaving a resting canvas keeps its frame and crop without a pixel copy`() throws {
    let attributes = CVPixelBufferCreationAttributes(
        pixelFormatType: .init(rawValue: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
        size: .init(width: 32, height: 16), compatibility: [.metalTexture],
    )
    let frame = try CVReadOnlyPixelBuffer(CVMutablePixelBuffer(attributes))
    let region = CGRect(x: 8, y: 4, width: 32, height: 16)
    let player = VideoPlayer(layer: CAMetalLayer())
    #expect(player.still() == nil)
    player.seed(VideoStill(buffer: frame, region: region))
    player.stop()
    let kept = try #require(player.still())
    #expect(kept.buffer === frame)
    #expect(kept.region == region)
}
