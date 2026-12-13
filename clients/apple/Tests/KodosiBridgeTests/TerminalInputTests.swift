import Foundation
import KodosiKit
import KodosiTerminalSessions
import Synchronization
import Testing

@Suite(.timeLimit(.minutes(1)))
struct TerminalInputTests {
    @Test(arguments: [
        1, 40 * 1024, TerminalInputQueue.chunkBytes / 2, TerminalInputQueue.chunkBytes / 2 + 1,
        TerminalInputQueue.chunkBytes - 1, TerminalInputQueue.chunkBytes, TerminalInputQueue.chunkBytes + 1,
    ])
    func `typing keeps its order across chunk boundaries`(_ pieceSize: Int) async {
        let queue = TerminalInputQueue(
            perSessionBudget: 1 << 20, globalBudget: 1 << 21,
            coalesceLimit: TerminalInputQueue.chunkBytes, busyDelays: [.zero],
        )
        let sent = TerminalChunkRecorder()
        var expected = Data()
        for index in 0 ..< 6 {
            let piece = Data(repeating: UInt8(index), count: pieceSize)
            expected.append(piece)
            queue.enqueue(piece, sessionId: "s1", coalescingToken: 1, send: { data in
                sent.append(data)
                return Int32(KODOSI_FFI_OK)
            }, onFailure: { _ in Issue.record("Typing must not fail") })
        }
        let chunks = await sent.drain(queue)
        #expect(chunks.reduce(into: Data()) { $0.append($1) } == expected)
        let largest = max(pieceSize, TerminalInputQueue.chunkBytes)
        #expect(chunks.allSatisfy { $0.count <= largest })
    }

    @Test func `a busy runtime gets the same chunk again without loss or repeat`() async {
        let queue = TerminalInputQueue(
            perSessionBudget: 1 << 20, globalBudget: 1 << 21,
            coalesceLimit: TerminalInputQueue.chunkBytes, busyDelays: [.zero],
        )
        let sent = TerminalChunkRecorder()
        let attempted = Mutex(false)
        queue.enqueue(Data("1\r".utf8), sessionId: "s1", coalescingToken: 1, send: { data in
            let retry = attempted.withLock { previous in
                defer { previous = true }
                return previous
            }
            guard retry else { return Int32(KODOSI_FFI_BUSY) }
            sent.append(data)
            return Int32(KODOSI_FFI_OK)
        }, onFailure: { _ in Issue.record("A busy runtime must be retried") })
        let delivered = await sent.drain(queue)
        #expect(delivered == [Data("1\r".utf8)])
    }

    @Test func `closing and reopening a terminal during a write retires the old subscription`() async {
        let queue = TerminalInputQueue(
            perSessionBudget: 8, globalBudget: 8, coalesceLimit: 8, busyDelays: [.zero],
        )
        let sent = TerminalChunkRecorder()
        queue.enqueue(Data("previous".utf8), sessionId: "s1", coalescingToken: 1, send: { _ in
            queue.cancel(sessionId: "s1")
            queue.enqueue(Data("new".utf8), sessionId: "s1", coalescingToken: 2, send: { data in
                sent.append(data)
                return Int32(KODOSI_FFI_OK)
            }, onFailure: { _ in Issue.record("The new subscription should have a fresh budget") })
            return Int32(KODOSI_FFI_STALE_SUBSCRIPTION)
        }, onFailure: { _ in Issue.record("A retired subscription cannot fail the new terminal") })
        var received = sent.chunks.makeAsyncIterator()
        let first = await received.next()
        #expect(first == Data("new".utf8))
    }
}

private struct TerminalChunkRecorder: Sendable {
    private let channel = AsyncStream<Data>.makeStream()

    var chunks: AsyncStream<Data> { channel.stream }

    func append(_ data: Data) {
        channel.continuation.yield(data)
    }

    /// A different subscription cannot coalesce with the writes under test.
    /// Its arrival proves the queue has finished delivering them, including retries.
    func drain(_ queue: TerminalInputQueue) async -> [Data] {
        queue.enqueue(Data([0]), sessionId: "s1", coalescingToken: .max, send: { _ in
            channel.continuation.finish()
            return Int32(KODOSI_FFI_OK)
        }, onFailure: { _ in
            Issue.record("The terminal did not finish sending")
            channel.continuation.finish()
        })
        return await chunks.reduce(into: []) { $0.append($1) }
    }
}
