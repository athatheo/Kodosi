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

@Test(arguments: 1 ... 5, 1 ... 5)
func `overflow reports every unread byte before the next event`(_ capacity: Int, _ eventSize: Int) async {
    let inbox = RuntimeEventInbox(maximumBytes: 8, maximumCount: capacity)
    let payload = Data(repeating: 1, count: eventSize)
    let fits = min(capacity, 8 / eventSize)
    for _ in 0 ..< fits {
        #expect(inbox.push(payload))
    }
    #expect(await inbox.next() == .data(payload))
    #expect(inbox.push(payload))
    #expect(!inbox.push(payload))
    #expect(inbox.push(Data([10])))
    guard case let .behind(first)? = await inbox.next() else { Issue.record("no drop"); return }
    #expect(first.events == fits + 1 && first.bytes == eventSize * (fits + 1))
    #expect(await inbox.next() == .data(Data([10])))
    #expect(!inbox.push(Data(repeating: 0, count: 9)))
    guard case let .behind(second)? = await inbox.next() else { Issue.record("no drop"); return }
    #expect(second.events == 1 && second.bytes == 9)
    inbox.close()
}
