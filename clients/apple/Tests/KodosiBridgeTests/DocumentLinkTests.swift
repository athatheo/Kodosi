import CoreGraphics
import Foundation
@testable import KodosiBridge
@testable import KodosiDesign
import KodosiKit
import Observation
import Testing

private func documentEvent(_ type: String, _ fields: [String: Any]) throws -> RuntimeEvent {
    var payload = fields
    payload["type"] = type
    payload["accountEpoch"] = 0
    payload["accountUserId"] = NSNull()
    return try JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: payload))
}

@MainActor
private func waitForUpdate(_ ready: @escaping @MainActor () -> Bool) async throws {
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

@MainActor
@Test(.timeLimit(.minutes(1))) func `a chat reset after submit cannot redirect a message and a refusal keeps the draft`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        RuntimeContract.verify(data)
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    let first = "01927cb7-97ae-727d-a720-751ee686bbc3"
    let second = "01927cb7-97ae-727d-a720-751ee686bbc4"
    chat.receive(Data("""
    {"snapshot":{"destination":"\(first)","revision":1,"state":"idle","facts":{},"items":[]}}
    """.utf8))
    chat.draft = "Read the first file"
    try #require(chat.submit())
    chat.receive(Data("""
    {"update":{"revision":2,"changes":[{"change":"reset","destination":"\(second)"}]}}
    """.utf8))
    let sent = try await log.next("chat.send")
    #expect(sent["destination"] as? String == first)
    let refusal = try documentEvent("chat.error", [
        "requestId": #require(sent["requestId"]), "operation": "chat.send", "message": "Conversation changed",
    ])
    #expect(commands.receive(refusal) == .caller)
    try await waitForUpdate { !chat.sending }
    #expect(chat.draft == "Read the first file")
    try #require(chat.submit())
    let retry = try await log.next("chat.send")
    #expect(retry["destination"] as? String == second)
    chat.draft += "  indented"
    watching.cancel()
    await watching.value
    #expect(log.take("document.close") == nil)
    let accepted = try documentEvent("chat.result", ["requestId": #require(retry["requestId"]), "operation": "chat.send"])
    #expect(commands.receive(accepted) == .caller)
    _ = try await log.next("document.close")
    #expect(!chat.sending && chat.draft == "  indented")
}

@MainActor
private final class PendingSpeech: TalkInput {
    static let ready = AsyncStream<PendingSpeech>.makeStream()
    static let knownAvailable: Bool? = true
    let heard: @MainActor (TalkResult) -> Void

    private init(heard: @escaping @MainActor (TalkResult) -> Void) {
        self.heard = heard
    }

    static func available() async -> Bool {
        true
    }

    static func open(
        names _: [String], heard: @escaping @MainActor (TalkResult) -> Void, loudness _: @escaping @MainActor (Double) -> Void,
        ended _: @escaping @MainActor (any Error?) -> Void,
    ) async throws -> Self {
        let input = Self(heard: heard)
        ready.continuation.yield(input)
        return input
    }

    func settle() async {}
    func stop() async {}
}

@MainActor
@Test func `chat dictation cannot answer a new question while the last words settle`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    func show(_ id: String) {
        chat.receive(Data("""
        {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],"asks":[
            {"id":"\(id)","body":{"kind":"plan","text":"\(id)","choices":["go"]}}
        ]}}
        """.utf8))
    }
    show("first")
    let talk = ChatTalk(input: PendingSpeech.self)
    defer { talk.end() }
    talk.begin(in: chat, names: [])
    var voices = PendingSpeech.ready.stream.makeAsyncIterator()
    let voice = try #require(await voices.next())
    voice.heard(TalkResult(words: "Keep original", final: false, start: 0, end: 1))
    talk.send()
    #expect(talk.sendAsked != nil)
    show("second")
    voice.heard(TalkResult(words: "Keep original", final: true, start: 0, end: 1))
    #expect(chat.question?.id == "second")
    #expect(chat.draft == "Keep original")
    #expect(log.take("document.send") == nil)
    #expect(talk.phase == .off)
}

@MainActor
@Test func `chat answers follow the visible question while confirmation is pending`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    chat.receive(Data("""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],"asks":[
        {"id":"first","body":{"kind":"plan","text":"Read","choices":["go"]}},
        {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
    ]}}
    """.utf8))
    let first = try #require(chat.displayedQuestion)
    #expect(!chat.answer(chat.asks[1], .plan(.go)))
    #expect(chat.answer(first, .deny(nil)))
    #expect(chat.displayedQuestion?.id == "second" && chat.displayedQuestion == chat.question)
    #expect(!chat.answer(first, .plan(.go)))
    chat.draft = "Only read"
    #expect(chat.submit())
    #expect(chat.answers["second"] == .deny("Only read"))
    #expect(chat.displayedQuestion?.id == "second" && chat.question == nil)
    chat.receive(Data("""
    {"update":{"revision":2,"changes":[{"change":"asks","asks":[{"id":"native","body":{"kind":"terminal"}}]}]}}
    """.utf8))
    #expect(chat.displayedQuestion?.body == .terminal)
    chat.draft = "Private"
    #expect(!chat.canCompose && !chat.submit())
    chat.receive(Data(#"{"update":{"revision":3,"changes":[{"change":"asks","asks":[]}]}}"#.utf8))
    #expect(chat.canCompose && chat.draft == "Private")
}

@MainActor
@Test func `chat keeps fields with the exact question across updates and idle history release`() throws {
    let store = CanvasStore(commands: CommandSink())
    let chat = store.chat("session")
    func show(_ destination: String = "one", title: String = "Where?") {
        chat.receive(Data("""
        {"snapshot":{"destination":"\(destination)","revision":1,"state":"asking","facts":{},"items":[],"asks":[
            {"id":"form","body":{"kind":"question","questions":[
                {"question":"\(title)","options":[]},{"question":"Route","options":[{"label":"Rail"}]}
            ]}}
        ]}}
        """.utf8))
    }
    show()
    let first = try #require(chat.question)
    chat.pick(["Zürich 🚃"], at: 0, for: first)
    chat.pick(["Rail"], at: 1, for: first)
    chat.releaseIdleHistory()
    show()
    #expect(chat.picks(for: first) == [0: ["Zürich 🚃"], 1: ["Rail"]])
    show(title: "When?")
    let next = try #require(chat.question)
    chat.pick(["stale"], at: 0, for: first)
    #expect(chat.picks(for: next).isEmpty)
    chat.pick(["Tomorrow"], at: 0, for: next)
    show("two", title: "When?")
    #expect(chat.picks(for: next).isEmpty)
}

@MainActor
@Test func `chat recovers unanswered replies in order without carrying them to another conversation`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    func show(_ destination: String = "one", first: String = "Read") {
        chat.receive(Data("""
        {"snapshot":{"destination":"\(destination)","revision":1,"state":"asking","facts":{},"items":[],"asks":[
            {"id":"first","body":{"kind":"plan","text":"\(first)","choices":["go"]}},
            {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
        ]}}
        """.utf8))
    }
    func reply(_ text: String) {
        chat.draft = text
        #expect(chat.submit())
        #expect(log.take("document.send") != nil)
    }
    show()
    reply("Wait")
    reply("Do not write")
    show()
    #expect(chat.draft == "Wait" && chat.unconfirmedAnswer?.id == "first")
    #expect(log.take("document.send") == nil)
    reply("Wait")
    #expect(chat.draft == "Do not write" && chat.unconfirmedAnswer?.id == "second")
    reply("Do not write")
    chat.draft = "My newer draft"
    show()
    #expect(chat.draft == "My newer draft")
    reply("For the old plan")
    show(first: "Publish")
    #expect(chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
    reply("For this conversation")
    show("two", first: "Publish")
    #expect(chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
    let closed = Data(#"{"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}}"#.utf8)
    for edited in [false, true] {
        show()
        reply("For review")
        show()
        #expect(chat.draft == "For review")
        if edited {
            chat.draft = "My changes"
        }
        chat.receive(closed)
        #expect(chat.unconfirmedAnswer == nil)
        #expect(chat.draft == (edited ? "My changes" : ""))
    }
    show()
    reply("Check")
    reply("Keep")
    chat.receive(Data(#"{"answerRejected":"first"}"#.utf8))
    #expect(chat.draft == "Check" && chat.unconfirmedAnswer?.id == "first")
    #expect(chat.answers["second"] == .deny("Keep"))
    chat.draft = "Edit"
    chat.receive(Data(#"{"answerRejected":"first"}"#.utf8))
    #expect(chat.draft == "Edit")
    #expect(log.take("document.send") == nil)
}

@MainActor
@Test func `chat text actions stay with the original conversation and cannot answer a new question`() throws {
    let store = CanvasStore(commands: CommandSink())
    let chat = store.chat("session")
    func show(_ destination: String, asks: String = "[]") {
        chat.receive(Data("""
        {"snapshot":{"destination":"\(destination)","revision":1,"state":"idle","facts":{},"items":[],"asks":\(asks)}}
        """.utf8))
    }
    show("one")
    let menu = try #require(chat.messageDraft)
    menu.write("First")
    #expect(chat.draft == "First")
    chat.draft = ""
    show("one", asks: #"[{"id":"question","body":{"kind":"plan","text":"Read","choices":["go"]}}]"#)
    #expect(chat.messageDraft == nil)
    menu.write("Late")
    menu.quote("Later")
    #expect(chat.draft.isEmpty && chat.quote == nil)
    show("two")
    menu.write("First")
    menu.quote("First")
    #expect(chat.draft.isEmpty && chat.quote == nil)
    chat.messageDraft?.quote("Second")
    #expect(chat.quote == "Second")
}

@MainActor
@Test func `a stale approval cannot answer a changed plan after reconnecting`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    func show(_ plan: String) {
        chat.receive(Data(#"""
        {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],"asks":[
            {"id":"plan","body":{"kind":"plan","text":"\#(plan)","choices":["go"]}}
        ]}}
        """#.utf8))
    }
    show("Read the report")
    let earlier = try #require(chat.question)
    show("Publish the report")
    #expect(!chat.answer(earlier, .plan(.go)))
    #expect(log.take("document.send") == nil)
    let current = try #require(chat.question)
    #expect(chat.answer(current, .plan(.go)))
    #expect(log.take("document.send") != nil)
}

@MainActor
@Test func `a refused answer keeps the question and draft until the person chooses to send it again`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        RuntimeContract.verify(data)
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    let snapshot = Data("""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],
    "asks":[{"id":"question","body":{"kind":"question","questions":[]}}]}}
    """.utf8)
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    chat.receive(snapshot)
    chat.draft = "Wait for me"
    commands.transport = { data in
        log.append(data)
        return Int32(KODOSI_FFI_BUSY)
    }
    #expect(!chat.submit())
    #expect(chat.draft == "Wait for me" && chat.question?.id == "question")
    #expect(chat.unconfirmedAnswer == chat.question)
    #expect(chat.answers.isEmpty && !chat.canWrite)
    #expect(log.take("document.send") != nil)
    commands.transport = { data in
        log.append(data)
        return 0
    }
    let pipe = try await opened(log.next("document.open"), on: commands, in: store)
    #expect(!chat.submit())
    chat.receive(snapshot)
    #expect(log.take("document.send") == nil)
    #expect(chat.submit())
    #expect(chat.question == nil && chat.draft.isEmpty && chat.unconfirmedAnswer == nil)
    #expect(log.take("document.send") != nil)
    #expect(log.take("document.send") == nil)

    // Acceptance by the bridge leaves the outcome at the host unknown until the next snapshot.
    try store.receive(documentEvent("document.lost", ["pipe": pipe]))
    try store.receive(documentEvent("document.opened", ["pipe": pipe]))
    chat.receive(snapshot)
    #expect(chat.unconfirmedAnswer == chat.question)
    #expect(chat.draft == "Wait for me" && chat.question?.id == "question")
    #expect(log.take("document.send") == nil)
    #expect(chat.submit())
    #expect(log.take("document.send") != nil)
    chat.draft = "A newer thought"
    chat.receive(snapshot)
    #expect(chat.draft == "A newer thought")
    #expect(log.take("document.send") == nil)
    #expect(chat.submit())
    #expect(log.take("document.send") != nil)
    chat.receive(Data(#"{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":2,"state":"working","facts":{},"items":[]}}"#.utf8))
    #expect(chat.unconfirmedAnswer == nil && chat.question == nil && chat.draft.isEmpty)
    #expect(log.take("document.send") == nil)
}

@MainActor
@Test func `chat controls carry the visible conversation and most recent revision`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    let destination = "01927cb7-97ae-727d-a720-751ee686bbc3"
    chat.receive(Data("""
    {"snapshot":{"destination":"\(destination)","revision":7,"state":"working","facts":{},
        "items":[{"id":"a","at":1,"body":{"kind":"text","text":"Hi","live":true}}],
        "peers":[{"terminal":"other","name":"Review","agent":"codex"}],
        "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}}
    """.utf8))
    chat.receive(Data(#"{"update":{"revision":8,"changes":[{"change":"text","id":"a","text":"!"}]}}"#.utf8))
    func check(_ name: String) throws {
        let message = try #require(log.take("document.send")?["data"] as? String)
        let data = try #require(Data(base64Encoded: message))
        let fields = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
        #expect(fields["do"] as? String == name)
        #expect(fields["destination"] as? String == destination)
        if name == "stop" {
            #expect(fields["revision"] as? Int == 8)
        }
    }
    chat.stop()
    try check("stop")
    let peer = try #require(chat.peers.first)
    #expect(chat.handOff(peer))
    try check("handOff")
    chat.askSettings()
    try check("settings")
    let setting = try #require(chat.settings.first)
    chat.set(setting, to: "auto")
    try check("set")
    chat.set(setting, to: "ask")
    #expect(log.take("document.send") == nil)
    #expect(chat.settings.first?.value == "auto")
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `losing the transport while changing a setting never reopens the old chat on another account`() async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    _ = try await opened(log.next("document.open"), on: commands, in: store)
    chat.receive(Data("""
    {"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],
    "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}}
    """.utf8))
    let setting = try #require(chat.settings.first)
    commands.transport = nil
    chat.set(setting, to: "auto")
    #expect(chat.settings.first?.value == "ask")
    commands.setAccount(userId: "another", epoch: 1)
    commands.transport = { data in
        log.append(data)
        return 0
    }
    try await waitForUpdate { chat.failure != nil }
    #expect(chat.canReopen && !chat.linked)
    #expect(log.take("document.open") == nil)
    #expect(log.take("document.send") == nil)
}

@MainActor
@Test(arguments: [false, true])
func `a close during registration leaves a watched chat able to reopen`(acknowledged: Bool) async throws {
    let log = ProjectCommandLog()
    let commands = CommandSink { data in
        log.append(data)
        return 0
    }
    let store = CanvasStore(commands: commands)
    let chat = store.chat("session")
    let watching = Task { await chat.watch() }
    defer { watching.cancel() }
    let opening = try await log.next("document.open")
    let pipe = try #require(opening["pipe"] as? String)
    let reply = try documentEvent("document.result", ["operation": "document.open", "requestId": #require(opening["requestId"])])
    if acknowledged {
        _ = commands.receive(reply)
    }
    try store.receive(documentEvent("document.closed", ["pipe": pipe]))
    try #require(chat.canReopen && !chat.linked)
    chat.reopenIfNeeded()
    if !acknowledged {
        _ = commands.receive(reply)
    }
    let fresh = try await opened(log.next("document.open"), on: commands, in: store)
    #expect(fresh != pipe)
    try store.receive(documentEvent("document.closed", ["pipe": pipe]))
    chat.receive(Data(#"{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"idle","facts":{},"items":[]}}"#.utf8))
    #expect(chat.linked && !chat.canReopen)
    #expect(log.take("document.open") == nil)
}
