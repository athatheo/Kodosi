#if os(macOS)
    import AppKit
#else
    import UIKit
#endif
@testable import KodosiDesign
import Observation
import Synchronization
import Testing

@Test func `search keeps the selected tool when earlier results arrive`() throws {
    let answer = ChatFindHit(row: "reply", target: "reply")
    let first = ChatFindHit(row: "work", target: "one")
    let second = ChatFindHit(row: "work", target: "two")
    let selected = try #require(ChatFindSelection([first, second], query: "sample", keeping: nil, step: -1))
    let hits = [answer, first, second]
    let kept = try #require(ChatFindSelection(hits, query: "sample", keeping: selected))
    #expect(kept.hit == second && kept.index == 2)
    #expect(ChatFindSelection(hits, query: "sample", keeping: kept, step: 1)?.hit == answer)
    #expect(ChatFindSelection([answer, first], query: "sample", keeping: kept)?.hit == first)
    #expect(ChatFindSelection(hits, query: "new", keeping: kept)?.hit == answer)
    #expect(ChatFindSelection([], query: "sample", keeping: kept) == nil)
}

@MainActor
@Test func `chat selection tracks native offsets without refreshing the view during a drag`() {
    let words = SelectedWords()
    let storage = NSTextStorage(string: "👋🏻 Café · 👩🏽‍💻")
    let source = storage.string as NSString
    words.update(storage, range: source.range(of: "Café"))
    #expect(!words.isEmpty && words.words == "Café")
    let refresh = Mutex(false)
    withObservationTracking {
        _ = words.isEmpty
    } onChange: {
        refresh.withLock { $0 = true }
    }
    for text in ["Café · ", "Café · 👩🏽‍💻", "👩🏽‍💻"] {
        words.update(storage, range: source.range(of: text))
        #expect(words.words == text)
    }
    #expect(!refresh.withLock { $0 })
    words.update(storage, range: NSRange(location: 0, length: 0))
    #expect(refresh.withLock { $0 })
    #expect(words.isEmpty && words.words.isEmpty)
    words.update(storage, range: source.range(of: "👩🏽‍💻"))
    storage.replaceCharacters(in: NSRange(location: 0, length: storage.length), with: "Shorter")
    #expect(words.words.isEmpty)
}
