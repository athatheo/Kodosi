import Foundation
@testable import GhosttyTerminal
import Testing

@MainActor
struct InMemoryTerminalSessionViewportTests {
    @Test
    func `backend resize callback does not dispatch host resize`() {
        let collector = LockedValues<InMemoryTerminalViewport>()
        let session = InMemoryTerminalSession(
            write: { _ in },
            resize: { collector.append($0) }
        )

        InMemoryTerminalSession.receiveResizeCallback(
            Unmanaged.passUnretained(session).toOpaque(),
            80,
            24,
            800,
            480
        )

        #expect(collector.values.isEmpty)
    }

}
