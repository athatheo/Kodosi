import CoreGraphics
import Foundation
@testable import KodosiBridge
import Testing

private struct ScreenDisplay: VideoDisplay {
    var accepted: @Sendable () -> Bool = { true }

    func enqueue(_: VideoSample) -> Bool {
        accepted()
    }

    func stop() {}
}

@MainActor
struct VideoChannelTests {
    private let channel = VideoChannel<String>()
    private let link = DocumentLink(commands: CommandSink(), session: "desktop", key: "screen")

    /// Parameter sets and a slice header from Kodosi's H.264 encoder.
    /// The display double controls decode success and never reads pixels.
    private func frame(x: CGFloat = 20) throws -> Bool {
        let bytes: [UInt8] = [
            0, 0, 0, 1, 0x27, 0x64, 0x0C, 0x2A, 0xAC, 0x13, 0x14, 0x50,
            0x1E, 0, 0x89, 0xF9, 0x66, 0xA0, 0x20, 0x20, 0x20, 0xF0, 0x80, 0x42, 0x58,
            0, 0, 0, 1, 0x28, 0xEE, 0x3C, 0xB0,
            0, 0, 0, 1, 0x25, 0xB8, 0, 0x40,
        ]
        return try bytes.withUnsafeBytes { buffer in
            let region = CGRect(x: x, y: 30, width: 640, height: 360)
            return try link.frame(#require(VideoFrame(codec: 0, region: region, bytes: buffer)))
        }
    }

    @Test func `callbacks from an earlier connection cannot affect the next canvas`() async throws {
        _ = try #require(await channel.start(link))
        let old = link.video
        let news = link.onNews
        channel.stop()
        let fresh = DocumentLink(commands: CommandSink(), session: "desktop", key: "screen")
        let events = try #require(await channel.start(fresh))
        old.stale(true)
        old.message(Data(#""old""#.utf8))
        news(.closed)
        fresh.message(Data(#""current""#.utf8))
        channel.stop()
        var messages: [String] = []
        for await event in events {
            if case let .message(message) = event {
                messages.append(message)
            } else {
                Issue.record("An old link changed the new canvas")
            }
        }
        #expect(messages == ["current"])
    }

    @Test func `only A decoded frame on the current surface can move the viewport or mark it live`() async throws {
        let events = try #require(await channel.start(link))
        #expect(try frame())
        channel.show(on: 1, ScreenDisplay { false })
        #expect(try !frame())
        channel.show(on: 2, ScreenDisplay { [channel] in
            channel.show(on: 3, ScreenDisplay())
            return true
        })
        #expect(try frame())
        link.message(Data(#""ready""#.utf8))
        #expect(try frame())
        channel.stop()
        var received: [String] = []
        for await event in events {
            switch event {
            case let .shown(number, region):
                #expect(region == CGRect(x: 20, y: 30, width: 640, height: 360))
                received.append("shown \(number)")
            case let .message(value): received.append(value)
            default: Issue.record("Unexpected event")
            }
        }
        #expect(received == ["ready", "shown 3"])
    }

    @Test func `switching back before the old watch exits starts A new watch`() async throws {
        _ = try #require(await channel.start(link))
        let next = DocumentLink(commands: CommandSink(), session: "desktop", key: "screen")
        let watching = Task.immediate { @MainActor in await channel.start(next) }
        channel.stop()
        let replacement = await watching.value
        #expect(replacement != nil)
        channel.stop()
    }

    @Test func `cancelling A queued watch leaves the active and next connections alone`() async throws {
        _ = try #require(await channel.start(link))
        let next = DocumentLink(commands: CommandSink(), session: "desktop", key: "screen")
        let waiting = Task.immediate { @MainActor in await channel.start(next) }
        waiting.cancel()
        let cancelled = await waiting.value
        #expect(cancelled == nil)
        channel.stop()
        _ = try #require(await channel.start(next))
        channel.stop()
    }

    @Test func `failed frames and hidden surfaces cannot publish A new crop`() async throws {
        let events = try #require(await channel.start(link))
        channel.show(on: 1, ScreenDisplay())
        #expect(try frame())
        #expect(try frame())
        channel.show(on: 2, ScreenDisplay { false })
        #expect(try !frame(x: 40))
        channel.hide()
        #expect(try frame(x: 60))
        channel.show(on: 3, ScreenDisplay())
        #expect(try frame(x: 80))
        link.stale(true)
        #expect(try frame(x: 80))
        channel.stop()
        var crops: [CGFloat] = []
        for await event in events {
            if case let .shown(_, region) = event, let region {
                crops.append(region.minX)
            }
        }
        #expect(crops == [20, 80, 80])
    }
}
