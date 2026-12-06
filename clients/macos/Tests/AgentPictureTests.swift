import CoreGraphics
import Foundation
import ImageIO
@testable import KodosiBridge
@testable import KodosiDesktopCore
import KodosiKit
import KodosiTerminalSessions
import Testing
import UniformTypeIdentifiers

@Suite(.serialized)
struct AgentPictureTests {
    init() {
        AgentPicture.setPictureSide { _, width, height, _ in
            min(max(width, height), 2048)
        }
    }

    @Test func `a large photo on its side goes to an agent upright, as a JPEG that agents read whole, without where it was taken`() async throws {
        let photo = try picture(.heic, width: 2560, height: 1920, turned: true)

        let ready = try #require(await ChatDraftPicture.ready(photo))

        let sent = try Sent(ready.data)
        #expect(sent.type == UTType.jpeg.identifier)
        #expect((sent.width, sent.height) == (1536, 2048))
        #expect(sent.upright && !sent.located)
    }

    @Test func `a small photo with where it was taken goes to an agent upright and without it`() async throws {
        let photo = try picture(.jpeg, width: 64, height: 32, turned: true)

        let ready = try #require(await ChatDraftPicture.ready(photo))

        let sent = try Sent(ready.data)
        #expect((sent.width, sent.height) == (32, 64))
        #expect(sent.upright && !sent.located)
        #expect(sent.redOnTop)
    }

    @Test func `a large picture goes as a JPEG when nothing shows through it, and smaller when something does`() async throws {
        for seeThrough in [false, true] {
            let noise = try picture(.png, width: 1200, height: 1200, noise: seeThrough ? 0x7F : 0xFF)
            #expect(noise.count > Int(KODOSI_PICTURE_MAX_BYTES))

            let ready = try #require(await ChatDraftPicture.ready(noise))

            let sent = try Sent(ready.data)
            #expect(ready.data.count <= Int(KODOSI_PICTURE_MAX_BYTES))
            #expect(sent.type == (seeThrough ? UTType.png : UTType.jpeg).identifier)
            #expect(!seeThrough || sent.width < 1200)
        }
    }

    @Test(.enabled("Requires access to temporary files with complete file protection.", protectedFilesAvailable), arguments: [false, true])
    func `a photo pasted into a terminal goes to the agent as it would in a message`(refused: Bool) async throws {
        let defaults = try #require(EphemeralUserDefaults(prefix: "PastedPicture"))
        let commands = CommandSink()
        defer { commands.transport = nil }
        var pasted: Result<(Data, URL), any Error>?
        commands.transport { data in
            do {
                let command = try JSONDecoder().decode([String: JSONValue].self, from: data)
                guard command["type"]?.stringValue == "session.picture" else { return Int32(KODOSI_FFI_DESER_FAILED) }
                let path = try #require(command["path"]?.stringValue)
                let request = try #require(command["requestId"])
                let file = URL(filePath: path)
                let bytes = try Data(contentsOf: file)
                let reply = try runtimeEvent(refused ? "session.error" : "session.result", fields: [
                    "operation": .string("session.picture"), "requestId": request,
                ])
                guard commands.receive(reply) == .caller else { return Int32(KODOSI_FFI_DESER_FAILED) }
                pasted = .success((bytes, file))
                return Int32(KODOSI_FFI_OK)
            } catch {
                pasted = .failure(error)
                return Int32(KODOSI_FFI_DESER_FAILED)
            }
        }
        let manager = TerminalSessionManager(runtimeHandle: RuntimeHandle(inbox: RuntimeEventInbox()), commandSink: commands,
                                             settings: DesktopSettings(defaults: defaults), disconnectTerminal: { _, _, _ in })
        let id = UUIDv7.generate()
        manager.reconcileSessions(liveSessionIds: [id], runtimeIncarnations: [id: UUIDv7.generate()], resizeAuthority: [id: true])

        let photo = try picture(.heic, width: 2560, height: 1920, turned: true)
        let paste = try #require(manager.pastePicture(photo, sessionId: id))
        await paste.value
        let (bytes, file) = try #require(pasted, "\(manager.inputError(for: id) ?? "No picture was sent.")").get()
        #expect(!FileManager.default.fileExists(atPath: file.path))
        #expect((manager.inputError(for: id) != nil) == refused)
        let sent = try Sent(bytes)
        #expect(sent.type == UTType.jpeg.identifier)
        #expect((sent.width, sent.height) == (1536, 2048))
        #expect(sent.upright && !sent.located)
    }
}

private nonisolated func protectedFilesAvailable() throws -> Bool {
    let file = FileManager.default.temporaryDirectory.appending(path: "kodosi-test-protection-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: file) }
    let byte = Data([1])
    do {
        try byte.write(to: file, options: [.atomic, .completeFileProtection])
        _ = try Data(contentsOf: file)
        return true
    } catch let error as CocoaError where error.code == .fileReadNoPermission || error.code == .fileWriteNoPermission {
        let control = file.appendingPathExtension("control")
        defer { try? FileManager.default.removeItem(at: control) }
        try byte.write(to: control, options: .atomic)
        _ = try Data(contentsOf: control)
        return false
    }
}

private struct Sent {
    let type: String?
    let width: Int
    let height: Int
    let upright: Bool
    let located: Bool
    let redOnTop: Bool

    init(_ data: Data) throws {
        let source = try #require(CGImageSourceCreateWithData(data as CFData, nil))
        let properties = try #require(CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any])
        type = CGImageSourceGetType(source) as String?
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

private func picture(_ type: UTType, width: Int, height: Int, turned: Bool) throws -> Data {
    let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                         space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
    context.setFillColor(red: 0.9, green: 0.1, blue: 0.1, alpha: 1)
    context.fill(CGRect(x: 0, y: 0, width: width / 2, height: height))
    context.setFillColor(red: 0.1, green: 0.1, blue: 0.9, alpha: 1)
    context.fill(CGRect(x: width / 2, y: 0, width: width - width / 2, height: height))
    return try encoded(type, context.makeImage(), [
        kCGImagePropertyOrientation: turned ? 6 : 1,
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
