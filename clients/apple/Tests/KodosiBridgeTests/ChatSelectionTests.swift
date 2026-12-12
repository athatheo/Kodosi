#if os(macOS)
    import AppKit
#else
    import UIKit
#endif
@testable import KodosiDesign
import Observation
import Synchronization
import Testing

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
