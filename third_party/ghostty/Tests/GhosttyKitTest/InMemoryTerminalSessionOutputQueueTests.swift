import Foundation
import GhosttyKit
@testable import GhosttyTerminal
import Testing

extension InMemoryTerminalSession {
    @discardableResult
    func restoreCheckpointSynchronously(_ data: Data, console: Bool) -> Bool {
        restoreCheckpointSynchronously(data.span, console: console, maximumBytes: data.count) != nil
    }

    func setSurface(_ surface: ghostty_surface_t, onScreenChange: (@MainActor @Sendable () -> Void)? = nil) {
        _ = attach(surface, onScreenChange: onScreenChange, release: { _ in })
    }

    @concurrent
    func restoreCheckpoint(_ data: Data) async -> Bool {
        restoreCheckpointSynchronously(data, console: false)
    }
}

@Suite(.serialized)
struct InMemoryTerminalSessionOutputQueueTests {
    @Test
    func `receive returns before surface write completes`() {
        let writeStarted = DispatchSemaphore(value: 0)
        let allowWriteToFinish = DispatchSemaphore(value: 0)
        let session = makeSession { _, _ in
            writeStarted.signal()
            allowWriteToFinish.wait()
        }
        session.setSurface(testSurface(1))

        DispatchQueue.global().asyncAfter(deadline: .now() + 1) {
            allowWriteToFinish.signal()
        }

        let start = ProcessInfo.processInfo.systemUptime
        session.receive(Data("hello".utf8))
        let elapsed = ProcessInfo.processInfo.systemUptime - start

        #expect(elapsed < 0.2)
        #expect(writeStarted.wait(timeout: .now() + 1) == .success)
        allowWriteToFinish.signal()
        session.waitForPendingOutput()
    }

    @Test
    func `a burst behind a busy writer gathers bytes without crossing a resize`() {
        let started = DispatchSemaphore(value: 0)
        let resume = DispatchSemaphore(value: 0)
        let events = LockedValues<String>()
        let session = makeSession(surfaceWrite: { _, data in
            if data == Data("first".utf8) {
                started.signal()
                _ = resume.wait(timeout: .now() + 5)
            }
            events.append(String(decoding: data, as: UTF8.self))
        }, surfaceHostResize: { _, _ in
            events.append("resize")
            return true
        })
        session.setSurface(testSurface(8))
        #expect(session.receive("first"))
        #expect(started.wait(timeout: .now() + 1) == .success)
        for _ in 0..<512 {
            #expect(session.receive("a"))
        }
        #expect(session.applyHostResize(TerminalGridMetrics(columns: 80, rows: 24)))
        #expect(session.receive("b"))
        #expect(session.receive("c"))
        resume.signal()
        session.waitForPendingOutput()
        #expect(events.values == ["first", String(repeating: "a", count: 512), "resize", "bc"])
    }

    @Test
    func `attached output remains bounded until a fresh checkpoint`() {
        let started = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        let session = makeSession { _, data in
            if data.count > 1 {
                started.signal()
                release.wait()
            }
        }
        session.setSurface(testSurface(21))
        let limit = InMemoryTerminalSurfaceAccess.maximumPendingWriteBytes
        #expect(session.receive(Data(repeating: 0x41, count: limit)))
        #expect(started.wait(timeout: .now() + 1) == .success)
        #expect(!session.receive(Data([0x42])))
        release.signal()
        session.waitForPendingOutput()
        #expect(!session.receive(Data([0x43])))
        #expect(session.restoreCheckpointSynchronously(Data([0x44]), console: false))
        #expect(session.receive(Data([0x45])))
        session.waitForPendingOutput()
    }

    @Test
    func `authoritative checkpoint restore waits for prior output and fences later output`() {
        let writeStarted = DispatchSemaphore(value: 0)
        let allowWriteToFinish = DispatchSemaphore(value: 0)
        let writes = LockedValues<String>()
        let session = makeSession(
            surfaceWrite: { _, data in
                let value = String(decoding: data, as: UTF8.self)
                writes.append(value)
                if value == "blocking" {
                    writeStarted.signal()
                    allowWriteToFinish.wait()
                }
            },
            surfaceRestore: { _, data, _ in
                writes.append("restore:\(data.withUnsafeBufferPointer { String(decoding: $0, as: UTF8.self) })")
                return true
            }
        )
        session.setSurface(testSurface(15))
        session.receive("blocking")
        #expect(writeStarted.wait(timeout: .now() + 1) == .success)
        DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(60)) {
            allowWriteToFinish.signal()
        }

        let start = ProcessInfo.processInfo.systemUptime
        let accepted = session.restoreCheckpointSynchronously(Data("checkpoint".utf8), console: false)
        let elapsed = ProcessInfo.processInfo.systemUptime - start

        #expect(accepted)
        #expect(elapsed >= 0.05)
        allowWriteToFinish.signal()
        session.waitForPendingOutput()
        #expect(writes.values == [
            "blocking",
            "restore:checkpoint",
        ])
    }

    @Test
    func `a host resize applies between the output before it and the output after it`() {
        let writeStarted = DispatchSemaphore(value: 0)
        let allowWriteToFinish = DispatchSemaphore(value: 0)
        let events = LockedValues<String>()
        let session = makeSession(
            surfaceWrite: { _, data in
                let value = String(decoding: data, as: UTF8.self)
                events.append(value)
                if value == "blocking" {
                    writeStarted.signal()
                    allowWriteToFinish.wait()
                }
            },
            surfaceHostResize: { _, viewport in
                events.append(
                    "resize \(viewport.columns)x\(viewport.rows) cell \(viewport.cellWidthPixels)x\(viewport.cellHeightPixels)"
                )
                return true
            }
        )
        session.setSurface(testSurface(22))
        session.receive("blocking")
        #expect(writeStarted.wait(timeout: .now() + 1) == .success)
        #expect(session.applyHostResize(TerminalGridMetrics(
            columns: 20, rows: 5, cellWidthPixels: 7, cellHeightPixels: 15
        )))
        session.receive("after")
        allowWriteToFinish.signal()
        session.waitForPendingOutput()

        #expect(events.values == ["blocking", "resize 20x5 cell 7x15", "after"])
    }

    @Test
    func `a host resize before attachment applies in order with the output`() {
        let events = LockedValues<String>()
        let session = makeSession(
            surfaceWrite: { _, data in events.append(String(decoding: data, as: UTF8.self)) },
            surfaceHostResize: { _, viewport in
                events.append("resize \(viewport.columns)x\(viewport.rows)")
                return true
            }
        )
        session.receive("first")
        session.applyHostResize(TerminalGridMetrics(columns: 30, rows: 8))
        session.receive("second")
        session.setSurface(testSurface(23))
        session.waitForPendingOutput()

        #expect(events.values == ["first", "resize 30x8", "second"])
    }

    @Test
    func `output after a failed host resize waits for a checkpoint`() {
        let resizeStarted = DispatchSemaphore(value: 0)
        let allowResizeToFail = DispatchSemaphore(value: 0)
        let events = LockedValues<String>()
        let session = makeSession(
            surfaceWrite: { _, data in events.append(String(decoding: data, as: UTF8.self)) },
            surfaceHostResize: { _, _ in
                resizeStarted.signal()
                allowResizeToFail.wait()
                return false
            },
            surfaceRestore: { _, data, _ in
                events.append("restore \(data.withUnsafeBufferPointer { String(decoding: $0, as: UTF8.self) })")
                return true
            }
        )
        session.setSurface(testSurface(24))
        #expect(session.applyHostResize(TerminalGridMetrics(columns: 20, rows: 5)))
        #expect(resizeStarted.wait(timeout: .now() + 1) == .success)
        #expect(session.receive("queued"))
        allowResizeToFail.signal()
        session.waitForPendingOutput()

        #expect(!session.receive("later"))
        #expect(session.restoreCheckpointSynchronously(Data("checkpoint".utf8), console: false))
        #expect(session.receive("live"))
        session.waitForPendingOutput()
        #expect(events.values == ["restore checkpoint", "live"])
    }

    @Test
    func `a late failed resize cannot fence a replacement surface`() throws {
        let resizing = DispatchSemaphore(value: 0)
        let replaced = DispatchSemaphore(value: 0)
        let writes = LockedValues<String>()
        let session = makeSession(surfaceWrite: { _, data in
            writes.append(String(decoding: data, as: UTF8.self))
        }, surfaceHostResize: { _, _ in
            resizing.signal()
            #expect(replaced.wait(timeout: .now() + 5) == .success)
            return false
        })
        session.setSurface(testSurface(1))
        #expect(session.applyHostResize(.init(columns: 80, rows: 24)))
        try #require(resizing.wait(timeout: .now() + 5) == .success)
        session.setSurface(testSurface(2))
        #expect(session.receive("replacement"))
        replaced.signal()
        session.waitForPendingOutput()
        #expect(writes.values == ["replacement"])
    }

    @Test
    @MainActor
    func `a retiring checkpoint cannot publish or resume output on a replacement`() async {
        let (started, restoring) = AsyncStream<Void>.makeStream()
        let replaced = DispatchSemaphore(value: 0)
        let changes = LockedValues<Int>()
        let session = makeSession(surfaceWrite: { _, _ in }, surfaceRestore: { _, _, _ in
            restoring.yield()
            return replaced.wait(timeout: .now() + 5) == .success
        })
        session.setSurface(testSurface(1), onScreenChange: { changes.append(1) })
        let original = session.surfaceGeneration
        let result = Task.detached {
            let snapshot = Data([1])
            return session.restoreCheckpointSynchronously(snapshot.span, console: false, maximumBytes: 1)
        }
        for await _ in started { break }
        session.setSurface(testSurface(2), onScreenChange: { changes.append(2) })
        #expect(!session.receive(Data(count: InMemoryTerminalSurfaceAccess.maximumPendingWriteBytes + 1)))
        replaced.signal()
        #expect(await result.value == original)
        #expect(original != session.surfaceGeneration)
        #expect(!session.receive("requires a new checkpoint"))
        await withCheckedContinuation { turn in DispatchQueue.main.async { turn.resume() } }
        #expect(changes.values.isEmpty)
    }

    @Test
    func `synchronous checkpoint restore requires attached surface`() {
        let session = makeSession(
            surfaceWrite: { _, _ in },
            surfaceRestore: { _, _, _ in true }
        )
        #expect(!session.restoreCheckpointSynchronously(Data("checkpoint".utf8), console: false))
    }

    @Test
    func `surface teardown drops queued stale writes without waiting for the active one`() {
        let firstWriteStarted = DispatchSemaphore(value: 0)
        let allowFirstWriteToFinish = DispatchSemaphore(value: 0)
        let writes = LockedValues<String>()
        let surface = testSurface(3)
        let session = makeSession { _, data in
            let value = String(decoding: data, as: UTF8.self)
            writes.append(value)
            if value == "first" {
                firstWriteStarted.signal()
                #expect(allowFirstWriteToFinish.wait(timeout: .now() + 5) == .success)
            }
        }
        session.setSurface(surface)
        session.receive("first")
        session.receive("stale")
        #expect(firstWriteStarted.wait(timeout: .now() + 1) == .success)

        session.clearSurface(ifMatches: surface)
        #expect(session.currentSurface == nil)

        allowFirstWriteToFinish.signal()
        session.waitForPendingOutput()

        #expect(writes.values == ["first"])
    }

    @Test
    func `output arriving during teardown survives for reattachment`() {
        let firstWriteStarted = DispatchSemaphore(value: 0)
        let allowFirstWriteToFinish = DispatchSemaphore(value: 0)
        let writes = LockedValues<String>()
        let firstSurface = testSurface(13)
        let session = makeSession { _, data in
            let value = String(decoding: data, as: UTF8.self)
            writes.append(value)
            if value == "blocking" {
                firstWriteStarted.signal()
                #expect(allowFirstWriteToFinish.wait(timeout: .now() + 5) == .success)
            }
        }
        session.setSurface(firstSurface)
        session.receive("blocking")
        #expect(firstWriteStarted.wait(timeout: .now() + 1) == .success)

        session.clearSurface(ifMatches: firstSurface)
        #expect(session.currentSurface == nil)

        session.receive("during-teardown")
        session.setSurface(testSurface(14))
        allowFirstWriteToFinish.signal()
        session.waitForPendingOutput()

        #expect(writes.values == ["blocking", "during-teardown"])
    }

    @Test
    func `pre attachment overflow fences incomplete output until checkpoint restore`() {
        let writes = LockedValues<String>()
        let session = makeSession { _, data in
            writes.append(String(decoding: data, as: UTF8.self))
        }
        let prefix = Data(
            repeating: 0x41,
            count: InMemoryTerminalSurfaceAccess.maximumPendingWriteBytes
        )

        session.receive(prefix)
        session.receive(Data([0x42]))
        session.receive("later-delta")
        session.setSurface(testSurface(7))
        session.waitForPendingOutput()

        #expect(writes.values.isEmpty)

        session.restoreCheckpointSynchronously(Data("checkpoint".utf8), console: false)
        session.receive("live-delta")
        session.waitForPendingOutput()

        #expect(writes.values == [
            "checkpoint",
            "live-delta",
        ])
    }

    @Test
    func `native checkpoint restore failure is synchronous`() {
        let events = LockedValues<String>()
        let session = makeSession(
            surfaceWrite: { _, data in
                events.append(String(decoding: data, as: UTF8.self))
            },
            surfaceRestore: { _, _, _ in false }
        )
        session.setSurface(testSurface(17))

        #expect(!session.restoreCheckpointSynchronously(Data("checkpoint".utf8), console: false))
        session.receive("delta")
        session.waitForPendingOutput()

        #expect(events.values == ["delta"])
    }

    @Test
    func `checkpoint restore can retry synchronously after native failure`() {
        let events = LockedValues<String>()
        let attempts = LockedValues<Int>()
        let session = makeSession(
            surfaceWrite: { _, data in
                events.append(String(decoding: data, as: UTF8.self))
            },
            surfaceRestore: { _, data, _ in
                attempts.append(1)
                return data.withUnsafeBufferPointer { $0.elementsEqual("recovery".utf8) }
            }
        )
        session.setSurface(testSurface(18))

        #expect(!session.restoreCheckpointSynchronously(Data("failed".utf8), console: false))
        #expect(session.restoreCheckpointSynchronously(Data("recovery".utf8), console: false))
        session.receive("fresh-delta")
        session.waitForPendingOutput()

        #expect(attempts.values.count == 2)
        #expect(events.values == ["fresh-delta"])
    }

    @Test
    func `only a checkpoint within the host budget resumes output after queue overflow`() {
        let events = LockedValues<String>()
        let session = makeSession(
            surfaceWrite: { _, data in events.append(String(decoding: data, as: UTF8.self)) },
            surfaceRestore: { _, bytes, _ in
                events.append("restore \(bytes.count)")
                return true
            }
        )
        session.setSurface(testSurface(19))
        let size = InMemoryTerminalSurfaceAccess.maximumPendingWriteBytes + 1
        let snapshot = Data(repeating: 0x41, count: size)

        #expect(!session.receive(snapshot))
        let overBudget = session.restoreCheckpointSynchronously(snapshot.span, console: false, maximumBytes: size - 1)
        #expect(overBudget == nil)
        #expect(!session.receive("stale"))
        let restored = session.restoreCheckpointSynchronously(snapshot.span, console: false, maximumBytes: size)
        #expect(restored == session.surfaceGeneration)
        #expect(session.receive("live"))
        session.waitForPendingOutput()
        #expect(events.values == ["restore \(size)", "live"])
    }

    @Test
    func `ordinary detach resumes queued output after reattachment`() {
        let writes = LockedValues<String>()
        let session = makeSession { _, data in
            writes.append(String(decoding: data, as: UTF8.self))
        }
        let first = testSurface(11)
        session.setSurface(first)
        session.receive("before-detach")
        session.waitForPendingOutput()

        session.clearSurface(ifMatches: first)
        session.receive("while-detached")
        session.setSurface(testSurface(12))
        session.receive("after-reattach")
        session.waitForPendingOutput()

        #expect(writes.values == [
            "before-detach",
            "while-detached",
            "after-reattach",
        ])
    }

    @Test @MainActor
    func `the view that shows a session hears once per turn of the main thread that its screen changed`() async {
        let session = makeSession { _, _ in }
        let changes = LockedValues<Int>()
        let mainQueueTurn = {
            await withCheckedContinuation { turned in
                DispatchQueue.main.async { turned.resume() }
            }
        }
        session.setSurface(testSurface(6), onScreenChange: { changes.append(1) })

        session.receive("one")
        #expect(session.applyHostResize(TerminalGridMetrics(columns: 80, rows: 24)))
        session.receive("two")
        session.waitForPendingOutput()
        await mainQueueTurn()
        #expect(changes.values.count == 1)

        session.receive("three")
        session.waitForPendingOutput()
        await mainQueueTurn()
        #expect(changes.values.count == 2)

        session.clearSurface(ifMatches: testSurface(6))
        session.setSurface(testSurface(7))
        session.receive("four")
        session.waitForPendingOutput()
        await mainQueueTurn()
        #expect(changes.values.count == 2)
    }

    @Test
    func `blocked session does not block another session`() {
        let firstWriteStarted = DispatchSemaphore(value: 0)
        let allowFirstWriteToFinish = DispatchSemaphore(value: 0)
        let secondWriteFinished = DispatchSemaphore(value: 0)
        let firstSession = makeSession { _, _ in
            firstWriteStarted.signal()
            allowFirstWriteToFinish.wait()
        }
        let secondSession = makeSession { _, _ in
            secondWriteFinished.signal()
        }
        firstSession.setSurface(testSurface(4))
        secondSession.setSurface(testSurface(5))

        firstSession.receive("blocked")
        #expect(firstWriteStarted.wait(timeout: .now() + 1) == .success)
        secondSession.receive("independent")

        #expect(secondWriteFinished.wait(timeout: .now() + 1) == .success)
        allowFirstWriteToFinish.signal()
        firstSession.waitForPendingOutput()
        secondSession.waitForPendingOutput()
    }
}

private func makeSession(
    surfaceWrite: @escaping InMemoryTerminalSurfaceAccess.Write,
    surfaceHostResize: @escaping InMemoryTerminalSurfaceAccess.HostResize = { _, _ in true },
    surfaceRestore: InMemoryTerminalSurfaceAccess.Restore? = nil
) -> InMemoryTerminalSession {
    InMemoryTerminalSession(
        write: { _ in },
        resize: { _, _ in },
        surfaceWrite: surfaceWrite,
        surfaceHostResize: surfaceHostResize,
        surfaceRestore: surfaceRestore ?? { surface, data, _ in
            surfaceWrite(surface, data.withUnsafeBufferPointer { Data(buffer: $0) })
            return true
        }
    )
}

private func testSurface(_ address: Int) -> ghostty_surface_t {
    UnsafeMutableRawPointer(bitPattern: address)!
}
