import Foundation
@testable import KodosiBridge
import KodosiKit
import Testing

@MainActor
@Test func `a stream that moves to HEVC at a key frame goes on showing`() async throws {
    let runtime = FeedRuntime()
    let shown = Shown()
    runtime.feed.show(on: NSObject(), shown)
    let watching = Task { await runtime.feed.watch() }
    defer { watching.cancel() }

    let pipe = try await runtime.open()
    let taken = [FeedRuntime.keyFrame, FeedRuntime.hevcKeyFrame, FeedRuntime.hevcFrame].map { runtime.send($0, on: pipe) }
    #expect(taken == [true, true, true])
    #expect(shown.count == 3)
}

@MainActor
@Test func `a watch that ends stops the display, so that it lets go of its decoder`() async throws {
    let runtime = FeedRuntime()
    let shown = Shown()
    runtime.feed.show(on: NSObject(), shown)
    let watching = Task { await runtime.feed.watch() }
    _ = try await runtime.open()
    #expect(shown.stops == 0)

    try await runtime.leave(watching)
    #expect(shown.stops == 1)
}

@MainActor
@Test func `a view that goes away lets go of its player, but not of the player of a view that took its place`() {
    let runtime = FeedRuntime()
    let gone = NSObject()
    let next = NSObject()
    weak var player: Shown?
    runtime.feed.show(on: gone, Shown())
    do {
        let shown = Shown()
        player = shown
        runtime.feed.show(on: next, shown)
    }

    runtime.feed.hide(from: gone)
    #expect(player != nil)
    runtime.feed.hide(from: next)
    #expect(player == nil)
}
