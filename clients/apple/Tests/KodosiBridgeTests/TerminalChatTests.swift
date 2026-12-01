import Foundation
import ImageIO
@testable import KodosiBridge
import KodosiKit
import Testing
import UniformTypeIdentifiers

@MainActor
@Test func `a change that went missing makes the chat ask its computer for the chat again`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }

    try await runtime.open()
    try runtime.send(#"{"snapshot":{"revision":2,"state":"idle","facts":{},"items":[]}}"#)
    try runtime.send(#"{"update":{"revision":4,"changes":[{"change":"item","item":{"id":"i5","at":5,"body":{"kind":"text","text":"Late"}}}]}}"#)

    #expect(runtime.chat.items.isEmpty)
    #expect(runtime.chat.linked == false)
    let closed = try await runtime.closed()
    #expect(closed == runtime.pipe)
    try await runtime.open()
    try runtime.send(#"{"snapshot":{"revision":4,"state":"idle","facts":{},"items":[{"id":"i5","at":5,"body":{"kind":"text","text":"Late"}}]}}"#)
    #expect(runtime.chat.items.map(\.id) == ["i5"])
}

@MainActor
@Test func `a question that the host still asks after a break of the pipe takes an answer again`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }
    let asking = #"""
    {"snapshot":{"revision":1,"state":"asking","facts":{},"items":[],"asks":[{"id":"a1","item":"i2","body":{"kind":"permission",
      "tool":{"name":"Bash","kind":"command","state":"asking","target":"make test"}}}]}}
    """#

    try await runtime.open()
    try runtime.send(asking)
    try runtime.chat.answer(#require(runtime.chat.question), .allow)
    #expect(runtime.chat.question == nil)
    try runtime.lose()
    try runtime.reopen()
    try runtime.send(asking)

    #expect(runtime.chat.question?.id == "a1")
}

@MainActor
@Test func `a message keeps the agents that it names apart from its words, and a hand-off says whose work it hands over`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }

    try await runtime.open()
    try runtime.send(#"""
    {"snapshot":{"revision":1,"state":"idle","facts":{},"items":[
      {"id":"i1","at":1,"body":{"kind":"person","text":"Ask @Timber Elk for the schema.","mentions":[{"name":"Timber Elk","agent":"copilot"}]}},
      {"id":"i2","at":2,"body":{"kind":"person","text":"","handoff":{"name":"Timber Elk"}}}],
     "queued":[{"id":"q1","text":"","handoff":{"name":"Timber Elk","agent":"copilot"}}],
     "peers":[{"terminal":"t2","name":"Timber Elk","agent":"copilot","place":"site"}]}}
    """#)

    let said = runtime.chat.items.compactMap { item -> ChatSaid? in
        if case let .person(said, _) = item.body {
            return said
        }
        return nil
    }
    #expect(said.map(\.text) == ["Ask @Timber Elk for the schema.", ""])
    #expect(said.map { $0.mentions.map(\.agent) } == [["copilot"], []])
    #expect(said.map { $0.handoff?.name } == [nil, "Timber Elk"])
    #expect(runtime.chat.queued.first?.said.handoff?.agent == "copilot")
    #expect(runtime.chat.peers.map(\.place) == ["site"])
    try runtime.send(#"{"update":{"revision":2,"changes":[{"change":"peers","peers":[]}]}}"#)
    #expect(runtime.chat.peers.isEmpty)
}

@MainActor
@Test func `a message keeps its words until the runtime has it, and says why when it did not go`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }
    try await runtime.open()
    try runtime.send(#"{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}"#)
    runtime.chat.draft = "Fix the login test"

    #expect(runtime.chat.submit())
    let refused = try await runtime.next("chat.send")
    #expect(refused["text"] as? String == "Fix the login test")
    #expect(runtime.chat.draft == "Fix the login test")
    try await runtime.answer(refused, failure: "The message did not go out. Send it again.")
    #expect(runtime.chat.draft == "Fix the login test")
    #expect(runtime.chat.refusal == .unsent("The message did not go out. Send it again."))

    #expect(runtime.chat.submit())
    try await runtime.answer(runtime.next("chat.send"))
    #expect(runtime.chat.draft.isEmpty)
    #expect(runtime.chat.refusal == nil)
}

@Test func `a photo goes to an agent upright, as a JPEG of the size that the runtime says, without where it was taken`() throws {
    let photo = try heic(width: 2560, height: 1920, turned: 6)
    let source = try #require(CGImageSourceCreateWithData(photo as CFData, nil))

    let ready = try #require(ChatDraftPicture.encoded(source, side: 2048, opaque: true))

    let sent = try #require(CGImageSourceCreateWithData(ready as CFData, nil))
    #expect(CGImageSourceGetType(sent) as String? == UTType.jpeg.identifier)
    let properties = try #require(CGImageSourceCopyPropertiesAtIndex(sent, 0, nil) as? [CFString: Any])
    #expect(properties[kCGImagePropertyPixelWidth] as? Int == 1536)
    #expect(properties[kCGImagePropertyPixelHeight] as? Int == 2048)
    #expect((properties[kCGImagePropertyOrientation] as? Int ?? 1) == 1)
    #expect(properties[kCGImagePropertyGPSDictionary] == nil)
}

/// A HEIC photo as a phone takes it: on its side with an orientation to turn it upright, and with
/// where it was taken.
private func heic(width: Int, height: Int, turned orientation: Int) throws -> Data {
    let space = try #require(CGColorSpace(name: CGColorSpace.sRGB))
    let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                         space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
    context.setFillColor(red: 0.2, green: 0.5, blue: 0.8, alpha: 1)
    context.fill(CGRect(x: 0, y: 0, width: width, height: height / 2))
    let image = try #require(context.makeImage())
    let data = NSMutableData()
    let destination = try #require(CGImageDestinationCreateWithData(data, UTType.heic.identifier as CFString, 1, nil))
    CGImageDestinationAddImage(destination, image, [
        kCGImagePropertyOrientation: orientation,
        kCGImagePropertyGPSDictionary: [kCGImagePropertyGPSLatitude: 37.33, kCGImagePropertyGPSLatitudeRef: "N"],
    ] as CFDictionary)
    try #require(CGImageDestinationFinalize(destination))
    return data as Data
}

@MainActor
private final class ChatRuntime {
    let chat: SessionChat
    private(set) var pipe: String?
    private let commands = CommandSink()
    private let store: CanvasStore
    private let log = ProjectCommandLog()
    private var sequence: UInt64 = 0

    init() {
        let log = log
        commands.transport = { data in
            RuntimeContract.verify(data)
            log.append(data)
            return Int32(KODOSI_FFI_OK)
        }
        commands.setAccount(userId: "user-1", epoch: 1)
        store = CanvasStore(commands: commands)
        chat = store.chat("terminal")
    }

    func open() async throws {
        let opening = try await log.next("document.open")
        #expect(opening["key"] as? String == "chat")
        try deliver("document.result", ["requestId": opening["requestId"] ?? "", "operation": "document.open"])
        pipe = try #require(opening["pipe"] as? String)
        try reopen()
    }

    func reopen() throws {
        sequence = 0
        try deliver("document.opened", ["pipe": pipe ?? ""])
    }

    func lose() throws {
        try deliver("document.lost", ["pipe": pipe ?? ""])
    }

    func closed() async throws -> String? {
        try await log.next("document.close")["pipe"] as? String
    }

    func next(_ type: String) async throws -> [String: Any] {
        try await log.next(type)
    }

    /// Answers `command` as the runtime does, and waits until the chat has heard the answer.
    func answer(_ command: [String: Any], failure: String? = nil) async throws {
        var fields: [String: Any] = ["requestId": command["requestId"] ?? "", "operation": command["type"] ?? ""]
        fields["message"] = failure
        try deliver(failure == nil ? "chat.result" : "chat.error", fields)
        for _ in 0 ..< 500 where chat.sending {
            try await Task.sleep(for: .milliseconds(2))
        }
    }

    func send(_ frame: String) throws {
        let data = try JSONSerialization.data(withJSONObject: JSONSerialization.jsonObject(with: Data(frame.utf8)))
        try deliver("document.frame", ["pipe": pipe ?? "", "sequence": sequence, "more": false, "data": data.base64EncodedString()])
        sequence += 1
    }

    private func deliver(_ type: String, _ fields: [String: Any]) throws {
        var payload = fields
        payload["type"] = type
        payload["accountUserId"] = "user-1"
        payload["accountEpoch"] = 1
        let event = try JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: payload))
        commands.receive(event)
        store.receive(event)
    }
}
