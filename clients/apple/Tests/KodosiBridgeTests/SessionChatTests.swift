import CoreGraphics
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

private let picturesSnapshot = #"""
{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[
  {"id":"i1","at":1,"body":{"kind":"person","text":"Look","pictures":[{"name":"picture-0a1b2c3d4e5f6a7b.png","width":1920,"height":1080},{}]}},
  {"id":"i2","at":2,"body":{"kind":"tool","tool":{"name":"Read","kind":"read","state":"done","target":"shot.jpg",
    "pictures":[{"name":"picture-1111111111111111.jpg","width":640,"height":480}]}}},
  {"id":"i3","at":3,"body":{"kind":"pictures","pictures":[{"name":"picture-2222222222222222.png","width":1024,"height":1024}],
    "text":"a red fox in the snow"}}],
 "queued":[{"id":"q1","text":"","pictures":[{"name":"picture-3333333333333333.png","width":640,"height":480}]}]}}
"""#

@MainActor
@Test func `the chat keeps the pictures of a message, of a step and those that the agent shows, with their sizes`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }

    try await runtime.open()
    try runtime.send(picturesSnapshot)

    let bodies = runtime.chat.items.map(\.body)
    guard bodies.count == 3, case let .person(said, _) = bodies[0], case let .tool(tool) = bodies[1],
          case let .pictures(shown, text) = bodies[2]
    else {
        Issue.record("The chat lost an item: \(bodies)")
        return
    }
    #expect(said.pictures.map(\.name) == ["picture-0a1b2c3d4e5f6a7b.png", ""])
    #expect(said.pictures.map(\.width) == [1920, 0])
    #expect(said.pictures.map(\.height) == [1080, 0])
    #expect(tool.pictures.map(\.name) == ["picture-1111111111111111.jpg"])
    #expect(shown.map(\.name) == ["picture-2222222222222222.png"])
    #expect(text == "a red fox in the snow")
    #expect(runtime.chat.queued.first?.said.pictures.map(\.width) == [640])
}

@MainActor
@Test func `views that want the same picture at once get it from one request, each decoded upright for its own room`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }
    try await runtime.open()
    let picture = try ChatPicture.named("picture-\(UUID().uuidString.prefix(8)).jpg")
    let file = try turnedPicture(width: 640, height: 360)
    defer { try? FileManager.default.removeItem(at: file) }

    let tile = Task { await runtime.chat.picture(picture, small: true, filling: CGSize(width: 48, height: 48)) }
    let request = try await runtime.next("chat.picture")
    let bubble = Task { await runtime.chat.picture(picture, small: true, filling: CGSize(width: 270, height: 480)) }
    try await Task.sleep(for: .milliseconds(20))
    #expect(request["pipe"] as? String == runtime.pipe)
    #expect(request["name"] as? String == picture.name)
    #expect(request["small"] as? Bool == true)
    #expect(runtime.waiting("chat.picture") == nil)
    try await runtime.answer(request, file: file)

    let small = try #require(await tile.value)
    #expect(small.width >= 48 && small.height > small.width && small.height < 100)
    let large = try #require(await bubble.value)
    #expect(large.width >= 270 && large.height >= 480 && large.height < 640)
    let again = await runtime.chat.picture(picture, small: true, filling: CGSize(width: 48, height: 48))
    #expect(again?.height == large.height)
    #expect(runtime.waiting("chat.picture") == nil)
}

@MainActor
@Test func `a view gets nothing for a picture that does not come, or once it stops waiting`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }
    try await runtime.open()
    let room = CGSize(width: 176, height: 176)
    let gone = try ChatPicture.named("picture-\(UUID().uuidString.prefix(8)).png")
    let left = try ChatPicture.named("picture-\(UUID().uuidString.prefix(8)).png")

    let missing = Task { await runtime.chat.picture(gone, small: true, filling: room) }
    try await runtime.answer(runtime.next("chat.picture"), failure: "This picture is no longer available.")
    #expect(await missing.value == nil)

    let leaving = Task { await runtime.chat.picture(left, small: true, filling: room) }
    _ = try await runtime.next("chat.picture")
    leaving.cancel()
    #expect(await leaving.value == nil)
}

@MainActor
@Test func `a message keeps its words and its id until the chat takes it, and says why when it did not go`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }
    try await runtime.open()
    try runtime.send(#"{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}"#)
    runtime.chat.draft = "Fix the login test"
    let unknown = "Kodosi does not know whether the message arrived. Look at the chat before you send it again."

    #expect(runtime.chat.submit())
    let lost = try await runtime.next("chat.send")
    #expect(lost["text"] as? String == "Fix the login test")
    #expect(runtime.chat.draft == "Fix the login test")
    try await runtime.answer(lost, failure: unknown)
    #expect(runtime.chat.draft == "Fix the login test")
    #expect(runtime.chat.refusal == .said(unknown))

    #expect(runtime.chat.submit())
    let again = try await runtime.next("chat.send")
    #expect(again["messageId"] as? String == lost["messageId"] as? String)
    try await runtime.answer(again, failure: unknown)

    runtime.chat.draft = "Fix the login test now"
    #expect(runtime.chat.submit())
    let edited = try await runtime.next("chat.send")
    #expect(edited["messageId"] as? String != lost["messageId"] as? String)
    try await runtime.answer(edited)
    #expect(runtime.chat.draft.isEmpty)
    #expect(runtime.chat.refusal == nil)

    runtime.chat.draft = "Fix the login test now"
    #expect(runtime.chat.submit())
    let next = try await runtime.next("chat.send")
    #expect(next["messageId"] as? String != edited["messageId"] as? String)
}

@MainActor
@Test func `words from outside the field join the end of the draft for the person to finish`() {
    let chat = CanvasStore(commands: CommandSink()).chat("terminal")
    chat.write("About plan.md: ")
    chat.draft += "why?"
    chat.write("About notes.md: ")
    #expect(chat.draft == "About plan.md: why? About notes.md: ")
    #expect(chat.drafted == 2)
}

@MainActor
@Test func `a file goes with the message as it is, and a copy of one stays until the chat took the message`() async throws {
    let runtime = ChatRuntime()
    let watching = Task { await runtime.chat.watch() }
    defer { watching.cancel() }
    try await runtime.open()
    try runtime.send(#"{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}"#)
    let notes = FileManager.default.temporaryDirectory.appending(path: "notes-\(UUID().uuidString).txt")
    try Data("Fix the login test".utf8).write(to: notes)
    defer { try? FileManager.default.removeItem(at: notes) }

    runtime.chat.attach(file: { notes }, copied: false)
    runtime.chat.attach(file: { try await FileCopy.make(of: notes) }, copied: true)
    for _ in 0 ..< 500 where runtime.chat.preparing > 0 {
        try await Task.sleep(for: .milliseconds(2))
    }
    let copy = try #require(runtime.chat.files.last?.url)
    #expect(runtime.chat.files.map(\.name) == [notes.lastPathComponent, notes.lastPathComponent])

    #expect(runtime.chat.submit())
    let lost = try await runtime.next("chat.send")
    #expect(lost["files"] as? [String] == [notes.path, copy.path])
    #expect((lost["pictures"] as? [String])?.isEmpty == true)
    try await runtime.answer(lost, failure: "The chat did not take the message.")
    #expect(FileManager.default.fileExists(atPath: copy.path))

    #expect(runtime.chat.submit())
    let again = try await runtime.next("chat.send")
    #expect(again["files"] as? [String] == [notes.path, copy.path])
    try await runtime.answer(again)
    #expect(runtime.chat.files.isEmpty)
    #expect(!FileManager.default.fileExists(atPath: copy.path))
    #expect(FileManager.default.fileExists(atPath: notes.path))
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

    func waiting(_ type: String) -> [String: Any]? {
        log.take(type)
    }

    func answer(_ command: [String: Any], failure: String? = nil, file: URL? = nil) async throws {
        var fields: [String: Any] = ["requestId": command["requestId"] ?? "", "operation": command["type"] ?? ""]
        fields["message"] = failure
        fields["file"] = file?.path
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

private extension ChatPicture {
    static func named(_ name: String) throws -> ChatPicture {
        try JSONDecoder().decode(ChatPicture.self, from: JSONSerialization.data(withJSONObject: ["name": name]))
    }
}

private func turnedPicture(width: Int, height: Int) throws -> URL {
    let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                         space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
    context.setFillColor(red: 0.8, green: 0.4, blue: 0.2, alpha: 1)
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    let file = FileManager.default.temporaryDirectory.appending(path: "kodosi-test-\(UUID().uuidString).jpg")
    let destination = try #require(CGImageDestinationCreateWithURL(file as CFURL, UTType.jpeg.identifier as CFString, 1, nil))
    try CGImageDestinationAddImage(destination, #require(context.makeImage()), [kCGImagePropertyOrientation: 6] as CFDictionary)
    #expect(CGImageDestinationFinalize(destination))
    return file
}
