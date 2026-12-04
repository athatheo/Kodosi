import Foundation
import KodosiBridge
import Testing

@Test func `event inbox keeps its order and closes its waiter`() async {
    let inbox = RuntimeEventInbox()
    for index in 0 ..< 200 {
        #expect(inbox.push(Data("\(index)".utf8)))
    }
    for index in 0 ..< 100 {
        #expect(await inbox.next() == .data(Data("\(index)".utf8)))
    }
    for index in 200 ..< 256 {
        #expect(inbox.push(Data("\(index)".utf8)))
    }
    for index in 100 ..< 256 {
        #expect(await inbox.next() == .data(Data("\(index)".utf8)))
    }
    let pending = Task { await inbox.next() }
    inbox.close()
    #expect(await pending.value == nil)
    #expect(!inbox.push(Data()))
    inbox.reopen()
    #expect(inbox.push(Data("restarted".utf8)))
    #expect(await inbox.next() == .data(Data("restarted".utf8)))
}

@Test func `a full inbox drops all that waits and says so before the newer data`() async {
    let inbox = RuntimeEventInbox(maximumBytes: 8, maximumCount: 2)
    #expect(inbox.push(Data([1, 2, 3, 4])))
    #expect(inbox.push(Data([5, 6, 7, 8])))
    #expect(!inbox.push(Data([9])))
    #expect(inbox.push(Data([10])))
    guard case let .behind(first)? = await inbox.next() else { Issue.record("no drop"); return }
    #expect(first.events == 3 && first.bytes == 9)
    #expect(await inbox.next() == .data(Data([10])))
    #expect(!inbox.push(Data(repeating: 0, count: 9)))
    guard case let .behind(second)? = await inbox.next() else { Issue.record("no drop"); return }
    #expect(second.events == 1 && second.bytes == 9)
    inbox.close()
}
