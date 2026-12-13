import CoreVideo
import KodosiBridge
@testable import KodosiDesign
import QuartzCore
import Testing

@Test(.enabled(if: VideoGPU.device != nil))
func `the shared video shader and its render pipeline compile on this GPU`() {
    #expect(VideoGPU.shared != nil)
}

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
    let empty = pictures.request()
    #expect(!empty)
    pictures.newest = try VideoStill(buffer: makeFrame(), region: nil)
    let started = pictures.request()
    #expect(started)
    let latest = try makeFrame()
    pictures.newest = VideoStill(buffer: latest, region: nil)
    pictures.size = large
    let rescheduled = pictures.request()
    #expect(!rescheduled)
    let stale = pictures.take(for: small)
    #expect(stale == nil)
    let pendingAttempt = pictures.missed()
    let pending = try #require(pendingAttempt)
    let retried = pictures.retry(pending)
    #expect(retried)
    let received = pictures.take(for: large)?.buffer
    #expect(received === latest)
    let redrawn = pictures.request()
    #expect(redrawn)
    let next = pictures.take(for: large)?.buffer
    #expect(next === latest)
}

@Test func `a missing drawable gets a bounded retry that a new picture can renew`() throws {
    var pictures = VideoPictures()
    pictures.newest = try VideoStill(buffer: makeFrame(), region: nil)
    let unlaid = pictures.request()
    #expect(!unlaid)
    pictures.size = CGSize(width: 32, height: 16)
    let initial = pictures.request()
    #expect(initial)
    let oldAttempt = pictures.missed()
    let old = try #require(oldAttempt)
    pictures.newest = try VideoStill(buffer: makeFrame(), region: nil)
    let renewed = pictures.request()
    #expect(renewed)
    let freshAttempt = pictures.missed()
    let fresh = try #require(freshAttempt)
    let oldRetry = pictures.retry(old)
    #expect(!oldRetry)
    let newRetry = pictures.retry(fresh)
    #expect(newRetry)
    let exhausted = pictures.missed()
    #expect(exhausted == nil)
    let last = pictures.request()
    #expect(last)
    pictures.stop()
    let stopped = pictures.missed()
    #expect(stopped == nil)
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
