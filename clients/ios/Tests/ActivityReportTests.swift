import Foundation
import KodosiBridge
import KodosiKit
@testable import KodosiMobileCore
import Testing

@MainActor
@Test func `a busy resume supersedes an unanswered pause and ignores its late acknowledgement`() async throws {
    let lifecycle = ActivityReport("app.lifecycle")
    defer { lifecycle.reset() }
    let (requests, sent) = AsyncStream.makeStream(of: [String: JSONValue].self)
    var count = 0
    let commands = CommandSink { data in
        MainActor.assumeIsolated {
            count += 1
            if let request = try? JSONDecoder().decode([String: JSONValue].self, from: data) {
                sent.yield(request)
            }
            return count == 2 ? Int32(KODOSI_FFI_BUSY) : 0
        }
    }
    func acknowledge(_ request: [String: JSONValue], expired: Bool = false) throws {
        var reply: [String: JSONValue] = try [
            "type": .string(expired ? "app.error" : "app.result"), "operation": .string("app.lifecycle"),
            "requestId": #require(request["requestId"]),
            "accountEpoch": .uint(0), "accountUserId": .null,
        ]
        if expired {
            reply["timedOut"] = .bool(true)
            reply["message"] = .string("No answer")
        }
        let event = try JSONDecoder().decode(RuntimeEvent.self, from: JSONEncoder().encode(reply))
        #expect(commands.receive(event) == .caller)
    }
    var next = requests.makeAsyncIterator()
    var paused = false
    var resumed = false
    lifecycle.report("background", via: commands, finished: { paused = true })
    let pause = try #require(await next.next())
    #expect(pause["state"] == .string("background"))
    lifecycle.report("foreground", via: commands, finished: { resumed = true })
    let busy = try #require(await next.next())
    #expect(busy["state"] == .string("foreground"))
    lifecycle.report("foreground", via: commands)
    try acknowledge(pause)
    let resume = try #require(await next.next())
    #expect(resume["state"] == .string("foreground"))
    #expect(!resumed && !paused)
    try acknowledge(resume, expired: true)
    let retry = try #require(await next.next())
    #expect(retry["state"] == .string("foreground") && retry["requestId"] != resume["requestId"])
    #expect(!resumed && !paused)
    try acknowledge(retry)
    for _ in 0 ..< 100 where !resumed {
        await Task.yield()
    }
    lifecycle.report("foreground", via: commands)
    #expect(resumed && !paused && count == 4)
}
