import CoreGraphics
import Foundation
@testable import KodosiBridge
@testable import KodosiDesign
import KodosiKit
import Observation
import Testing

func documentEvent(_ type: String, _ fields: [String: Any]) throws -> RuntimeEvent {
    var payload = fields
    payload["type"] = type
    payload["accountEpoch"] = 0
    payload["accountUserId"] = NSNull()
    return try JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: payload))
}

@MainActor
func waitForUpdate(_ ready: @escaping @MainActor () -> Bool) async throws {
    let changes = Observations { ready() }
    for await updated in changes where updated { return }
    throw CancellationError()
}

@MainActor
@Observable
private final class Copies {
    var values: [String] = []
}

@MainActor
func opened(_ command: [String: Any], on commands: CommandSink, in store: CanvasStore) throws -> String {
    let pipe = try #require(command["pipe"] as? String)
    let reply = try documentEvent("document.result", ["operation": "document.open", "requestId": #require(command["requestId"])])
    #expect(commands.receive(reply) == .caller)
    try store.receive(documentEvent("document.opened", ["pipe": pipe]))
    return pipe
}

@MainActor
@Test func `a busy pointer move leaves the same pipe ready for button release`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let link = store.document(CanvasItem(key: "draft", name: "draft", kind: .document, view: .text, revision: 1, bytes: 4, changed: 1), in: "session")
    defer { link.close() }
    let opening = Task { try await link.open() }
    let pipe = try await opened(log.next("document.open"), on: commands, in: store)
    try await opening.value
    commands.transport = { _ in Int32(KODOSI_FFI_BUSY) }
    #expect(!link.send(Data([1]), motion: true))
    commands.transport = { data in
        log.append(data)
        return 0
    }
    #expect(link.send(Data([2])))
    #expect(log.take("document.send")?["pipe"] as? String == pipe)
    #expect(log.take("document.close") == nil)
}

@MainActor
@Test(arguments: [1, 2, 3])
func `a rejected part retires the whole pipe before another edit can complete the broken frame`(part: Int) async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        RuntimeContract.verify(data)
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let link = store.document(CanvasItem(key: "draft", name: "draft", kind: .document, view: .text, revision: 1, bytes: 4, changed: 1), in: "session")
    defer { link.close() }
    nonisolated(unsafe) var news: [DocumentLink.News] = []
    link.onNews = { news.append($0) }
    let opening = Task { try await link.open() }
    let old = try await opened(log.next("document.open"), on: commands, in: store)
    try await opening.value

    var attempt = 0
    commands.transport = { data in
        log.append(data)
        return MainActor.assumeIsolated {
            attempt += 1
            return attempt == part || attempt == part + 1 ? Int32(KODOSI_FFI_BUSY) : 0
        }
    }
    #expect(!link.send(Data(repeating: 1, count: 2 * 256 * 1024 + 1)))
    #expect(!link.send(Data([2])))
    for index in 1 ... part {
        #expect(log.take("document.send")?["more"] as? Bool == (index < 3))
    }
    #expect(log.take("document.send") == nil)
    let reopening = try await log.next("document.open")
    #expect(log.take("document.close")?["pipe"] as? String == old)
    #expect(log.take("document.close")?["pipe"] as? String == old)
    try store.receive(documentEvent("document.opened", ["pipe": old]))
    #expect(!link.send(Data([3])))
    let fresh = try opened(reopening, on: commands, in: store)
    #expect(fresh != old)
    #expect(news == [.open, .lost(nil), .open])
    #expect(link.send(Data([4])))
    #expect(log.take("document.send")?["pipe"] as? String == fresh)
    #expect(log.take("document.send") == nil)
}

@MainActor
@Test func `a delayed screen opening cannot close a replacement share`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let feed = ScreenFeed(store: store, session: "session")
    func setShared(_ shared: Bool) throws {
        let session = try canvasTerminal(canvas: ["screen": .object(["shared": .bool(shared)])])
        feed.see(CanvasStore.FeedState(session))
    }

    let first = Task { await feed.watch() }
    defer { first.cancel() }
    let delayed = try await log.next("document.open")
    let initial = feed.shareID
    try setShared(false)
    #expect(log.take("document.close")?["pipe"] as? String == delayed["pipe"] as? String)
    try setShared(true)
    #expect(feed.shareID != initial)
    let second = Task { await feed.watch() }
    defer { second.cancel() }
    let live = try await opened(log.next("document.open"), on: commands, in: store)
    let join = try await log.next("document.send")
    #expect(join["pipe"] as? String == live)

    _ = try opened(delayed, on: commands, in: store)
    await first.value
    #expect(log.take("document.close") == nil)
    feed.open()
    #expect(log.take("document.send")?["pipe"] as? String == live)
    second.cancel()
    await second.value
    #expect(log.take("document.close")?["pipe"] as? String == live)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `ending a share discards pending screen messages and presentation state`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let video = VideoPipes()
    let store = CanvasStore(commands: commands, videoPipes: video)
    let session = try canvasTerminal(canvas: ["screen": .object(["shared": .bool(true)])])
    store.observe([session])
    let feed = store.screenFeed(session.id)
    let initial = feed.shareID
    let copies = Copies()
    let watching = Task { await feed.watch { copies.values.append($0) } }
    defer { watching.cancel() }
    let pipe = try await opened(log.next("document.open"), on: commands, in: store)
    _ = try await log.next("document.send")
    let state = Data(#"""
    {"source":{"kind":"display","id":2},"width":640,"height":480,"pointer":{"x":20,"y":10,"shape":1},
     "access":{"screen":true,"input":true},"control":true,"copied":"current"}
    """#.utf8)
    video.message(pipe, state)
    try await waitForUpdate { !copies.values.isEmpty }
    #expect(copies.values == ["current"])
    #expect(feed.source == .display(2))
    #expect(feed.pointer?.x == 20)

    video.message(pipe, state)
    store.observe([])
    await watching.value
    #expect(copies.values == ["current"])
    #expect(feed.shareID == nil)
    #expect(feed.source == nil)
    #expect(feed.pointer == nil)
    #expect(feed.showing == .away(.sharingOff))
    store.observe([session])
    let next = store.screenFeed(session.id)
    #expect(next.shareID != initial)
    #expect(next.showing == .opening)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `screen control follows the newest host state after local input and zoom`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let video = VideoPipes()
    let store = CanvasStore(commands: commands, videoPipes: video)
    let session = try canvasTerminal(canvas: ["screen": .object(["shared": .bool(true)])])
    store.observe([session])
    let feed = store.screenFeed(session.id)
    feed.viewSize = CGSize(width: 640, height: 480)
    let watching = Task { await feed.watch() }
    defer { watching.cancel() }
    let pipe = try await opened(log.next("document.open"), on: commands, in: store)
    _ = try await log.next("document.send")

    func publish(_ control: Bool, x: Int) async throws {
        video.message(pipe, Data(#"""
        {"source":{"kind":"display","id":2},"width":640,"height":480,"pointer":{"x":\#(x),"y":10,"shape":1},
         "access":{"screen":true,"input":true},"control":\#(control)}
        """#.utf8))
        try await waitForUpdate { feed.pointer?.x == Double(x) }
    }

    func nextMessage() throws -> [String: Any] {
        let message = try #require(log.take("document.send")?["data"] as? String)
        let data = try #require(Data(base64Encoded: message))
        return try #require(JSONSerialization.jsonObject(with: data.dropFirst()) as? [String: Any])
    }

    try await publish(true, x: 1)
    let surface = NSObject()
    feed.show(on: surface, ScreenDisplay())
    defer { feed.hide(from: surface) }
    try ScreenDisplay.frame.withUnsafeBytes { buffer in
        let frame = try #require(VideoFrame(codec: 0, region: nil, bytes: buffer))
        #expect(video.frame(pipe, frame))
    }
    try await waitForUpdate { feed.showing == .live }
    feed.send(.mouse(.mousePressed, x: 20, y: 10, button: .left))
    feed.send(.key(.keyDown, key: "a", code: "KeyA"))
    _ = try nextMessage()
    _ = try nextMessage()
    video.stale(pipe, true)
    try await waitForUpdate { feed.showing == .resting }
    feed.send(.text("not visible"))
    feed.send(.key(.keyDown, key: "b", code: "KeyB"))
    feed.send(.mouse(.mousePressed, x: 40, y: 10, button: .right))
    feed.paste("clipboard")
    #expect(log.take("document.send") == nil)
    feed.send(.mouse(.mouseReleased, x: 20, y: 10, button: .left))
    feed.send(.key(.keyUp, key: "a", code: "KeyA"))
    #expect(try (nextMessage()["input"] as? [String: Any])?["action"] as? String == "release")
    #expect(try (nextMessage()["input"] as? [String: Any])?["action"] as? String == "up")
    video.stale(pipe, false)
    try await waitForUpdate { feed.showing == .live }
    feed.send(.text("first"))
    #expect(try nextMessage()["type"] as? String == "input")
    try await publish(false, x: 2)
    #expect(!feed.control)
    feed.zoom(by: 2, at: .zero, in: feed.viewSize)
    let look = try nextMessage()
    #expect(look["type"] as? String == "look")
    #expect(look["claim"] as? Bool == true)
    #expect(feed.control)
    let location = try #require(feed.trackpadPoint(by: CGPoint(x: 800, y: 0), in: feed.viewSize))
    let moved = try #require(feed.placement(in: feed.viewSize))
    #expect(moved.look.minX > 0)
    #expect(moved.sourcePoint(location, in: feed.viewSize) == feed.aiming)
    try await publish(false, x: 3)
    #expect(feed.aiming == nil)
    _ = feed.trackpadPoint(by: CGPoint(x: -1000, y: 0), in: feed.viewSize)
    #expect(!feed.control)
    #expect(feed.placement(in: feed.viewSize)?.look.size == feed.viewSize)
    try await publish(true, x: 4)
    #expect(feed.control)
    #expect(feed.placement(in: feed.viewSize) == moved)
}

@MainActor
@Test func `closing a browser during a drag allows the next view to resize`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let feed = store.feed("session")
    let first = Task { await feed.watch() }
    defer { first.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    _ = try await log.next("document.send")
    let target: any InputTarget = feed
    target.send(.mouse(.mousePressed, x: 10, y: 10, button: .left))
    _ = try #require(log.take("document.send"))
    feed.viewSize = CGSize(width: 640, height: 400)
    feed.sendSize()
    #expect(log.take("document.send") == nil)
    target.cancelButton(.mouse(.mouseReleased, x: 10, y: 10, button: .left))
    let message = try #require(log.take("document.send")?["data"] as? String)
    let bytes = try #require(Data(base64Encoded: message))
    let fields = try #require(JSONSerialization.jsonObject(with: bytes.dropFirst()) as? [String: Any])
    let input = try #require(fields["input"] as? [String: Any])
    #expect(input["kind"] as? String == "cancelInput")
    _ = try #require(log.take("document.send"))

    feed.send(.mouse(.mousePressed, x: 10, y: 10, button: .left))
    _ = try #require(log.take("document.send"))
    first.cancel()
    await first.value

    let next = Task { await feed.watch() }
    defer { next.cancel() }
    let live = try await opened(log.next("document.open"), on: commands, in: store)
    _ = try await log.next("document.send")
    feed.viewSize = CGSize(width: 1200, height: 720)
    feed.sendSize()
    #expect(log.take("document.send")?["pipe"] as? String == live)
    next.cancel()
    await next.value
}

@MainActor
@Test func `cached feeds and chat do not keep a discarded canvas alive`() {
    var store: CanvasStore? = CanvasStore(commands: CommandSink())
    weak let owner = store
    weak let screen = store?.screenFeed("session")
    weak let browser = store?.feed("session")
    weak let chat = store?.chat("session")
    #expect(screen != nil && browser != nil && chat != nil)
    store = nil
    #expect(owner == nil)
    #expect(screen == nil)
    #expect(browser == nil)
    #expect(chat == nil)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `a browser copy belongs to the active watch and does not invalidate tab state`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let video = VideoPipes()
    let store = CanvasStore(commands: commands, videoPipes: video)
    let feed = store.feed("session")
    let copies = Copies()
    let watching = Task { await feed.watch { copies.values.append($0) } }
    defer { watching.cancel() }
    let pipe = try await opened(log.next("document.open"), on: commands, in: store)
    _ = try await log.next("document.send")

    func send(_ text: String, on pipe: String, icons: String = "{}") {
        let message = Data(#"""
        {"width":800,"height":600,"shape":"text","pointers":[],"copied":"\#(text)","icons":\#(icons),
         "tabs":[{"id":"home","address":"about:blank","title":"Test","active":true,"loading":false}]}
        """#.utf8)
        video.message(pipe, message)
    }
    let pixel = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    send("first", on: pipe, icons: #"{"home":"\#(pixel)"}"#)
    try await waitForUpdate { !copies.values.isEmpty }
    let before = feed.window
    let favicon = try #require(feed.icons["home"])
    send("second", on: pipe)
    try await waitForUpdate { copies.values.count >= 2 }
    #expect(feed.window == before)
    #expect(feed.icons["home"] === favicon)
    video.message(pipe, Data(#"{"width":800,"height":600,"shape":"text","pointers":[],"tabs":[]}"#.utf8))
    try await waitForUpdate { feed.icons.isEmpty }

    commands.abandonPending()
    store.renewPipes()
    let fresh = try await opened(log.next("document.open"), on: commands, in: store)
    let join = try await log.next("document.send")
    #expect(join["pipe"] as? String == fresh)
    send("retired", on: pipe)
    send("new", on: fresh)
    try await waitForUpdate { copies.values.last == "new" }
    send("late", on: fresh)
    watching.cancel()
    await watching.value
    #expect(copies.values == ["first", "second", "new"])
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `browser downloads reveal only the file delivered on this computer`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let video = VideoPipes()
    let store = CanvasStore(commands: commands, videoPipes: video)
    let feed = store.feed("session")
    let watching = Task { await feed.watch() }
    defer { watching.cancel() }
    let pipe = try await opened(log.next("document.open"), on: commands, in: store)
    _ = try await log.next("document.send")

    func send(_ downloads: String...) {
        let files = downloads.joined(separator: ",")
        video.message(pipe, Data(#"""
        {"width":800,"height":600,"shape":"text","pointers":[],"downloads":[\#(files)]}
        """#.utf8))
    }
    let local = try canvasTerminal(canvas: nil)
    let remote = try canvasTerminal(canvas: nil, remote: true)
    let original = #"{"id":"old","name":"App.dmg","path":"/work/App.dmg","done":true}"#
    send(original)
    try await waitForUpdate { feed.window.downloads.count == 1 }
    #expect(feed.download == nil)

    let first = #"{"id":"one","name":"App.dmg","path":"","done":false}"#
    let second = #"{"id":"two","name":"App.dmg","path":"","done":false}"#
    send(original, first)
    try await waitForUpdate { feed.window.downloads.count == 2 }
    let pending = try #require(feed.download)
    #expect(pending.fileName == "App.dmg")
    #expect(pending.localFile(in: local) == nil)
    feed.dismissDownload(pending)
    #expect(feed.download == nil)
    send(original, first, second)
    try await waitForUpdate { feed.window.downloads.count == 3 }
    #expect(feed.download?.id == "two")

    let copy = #"{"id":"one","name":"App.dmg","path":"/work/App 2.dmg","done":true}"#
    send(original, copy, second)
    try await waitForUpdate { feed.window.downloads.contains { $0.id == "one" && $0.done } }
    let saved = try #require(feed.download)
    #expect(saved.fileName == "App 2.dmg")
    #expect(saved.localFile(in: local) == URL(filePath: "/work/App 2.dmg"))
    #expect(saved.localFile(in: remote) == nil)
    feed.dismissDownload(saved)
    #expect(feed.download?.id == "two")

    send(original, copy, #"{"id":"two","name":"App.dmg","path":"/work/App.dmg","done":true}"#)
    try await waitForUpdate { feed.window.downloads.last?.done == true }
    let reused = try #require(feed.download)
    #expect(reused.localFile(in: local) == URL(filePath: "/work/App.dmg"))
    feed.dismissDownload(reused)
    #expect(feed.download == nil)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `an upload finishing after the chooser changes cannot answer the new request`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let video = VideoPipes()
    let store = CanvasStore(commands: commands, videoPipes: video)
    let feed = store.feed("session")
    let watching = Task { await feed.watch() }
    defer { watching.cancel() }
    let pipe = try await opened(log.next("document.open"), on: commands, in: store)
    _ = try await log.next("document.send")
    func choose(_ id: String) async throws -> BrowserWindow.Chooser {
        video.message(pipe, Data(#"""
        {"width":800,"height":600,"shape":"text","pointers":[],"chooser":{"id":"\#(id)","several":false}}
        """#.utf8))
        try await waitForUpdate { feed.window.chooser?.id == id }
        let chooser = try #require(feed.window.chooser)
        #expect(chooser.id == id)
        return chooser
    }

    func move(_ viewer: String, to x: Int) {
        video.message(pipe, Data(#"""
        {"motion":[{"viewer":"\#(viewer)","person":"id","name":"A","x":\#(x),"y":9.25}]}
        """#.utf8))
    }

    let first = try await choose("first")
    let beforeMotion = feed.window
    move("left", to: 5)
    move("right", to: 80)
    move("left", to: 12)
    try await waitForUpdate { feed.pointers.first?.x == 12 }
    #expect(feed.pointers.map(\.x) == [12, 80])
    #expect(feed.window == beforeMotion)
    let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".txt")
    try Data("test".utf8).write(to: file)
    defer { try? FileManager.default.removeItem(at: file) }
    let giving = Task { await feed.give([file], to: first) }
    let attach = try await log.next("canvas.attach")
    let second = try await choose("second")
    #expect(feed.pointers.isEmpty)
    let reply = try documentEvent("canvas.result", [
        "operation": "canvas.attach", "requestId": #require(attach["requestId"]), "answer": ["key": "saved"],
    ])
    #expect(commands.receive(reply) == .caller)
    await giving.value
    await feed.give([], to: first)
    #expect(log.take("document.send") == nil)

    await feed.give([], to: second)
    let message = try #require(log.take("document.send")?["data"] as? String)
    let data = try #require(Data(base64Encoded: message))
    let fields = try #require(JSONSerialization.jsonObject(with: data.dropFirst()) as? [String: Any])
    let input = try #require(fields["input"] as? [String: Any])
    #expect(input["chooser"] as? String == "second")
    #expect(input["paths"] as? [String] == [])
}
