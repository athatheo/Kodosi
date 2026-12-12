import Foundation
import GhosttyKit

final class InMemoryTerminalSurfaceAccess: @unchecked Sendable {
    typealias Write = @Sendable (ghostty_surface_t, Data) -> Void
    typealias HostResize = @Sendable (ghostty_surface_t, InMemoryTerminalViewport) -> Bool
    typealias Restore = @Sendable (ghostty_surface_t, Data, Bool) -> Bool

    // Bytes may be appended only while this is the queued tail, under condition.
    // Once the output queue takes it, the batch is immutable.
    private final class Batch: @unchecked Sendable {
        var data: Data
        init(_ data: Data) { self.data = data }
    }

    private enum Operation: Sendable {
        case write(Batch)
        case hostResize(InMemoryTerminalViewport)

        var byteCount: Int {
            guard case let .write(batch) = self else { return 0 }
            return batch.data.count
        }
    }

    static let maximumPendingWriteBytes = 8 * 1024 * 1024
    private static let maximumPendingOperations = 256

    private let condition = NSCondition()
    private let outputQueue: DispatchQueue
    private let outputQueueKey = DispatchSpecificKey<UInt8>()
    private let write: Write
    private let hostResize: HostResize
    private let restore: Restore
    private let screenChanged: @Sendable () -> Void

    private var surface: ghostty_surface_t?
    private var generation: UInt64 = 0
    private var activeOperations = 0
    private var pendingOperations: [Operation] = []
    private var pendingWriteBytes = 0
    private var tail: Batch?
    private var queuedWriteBytes = 0
    private var queuedOperations = 0
    private var discardsWritesUntilReplacement = false

    init(
        write: @escaping Write,
        hostResize: @escaping HostResize,
        restore: @escaping Restore,
        screenChanged: @escaping @Sendable () -> Void
    ) {
        outputQueue = DispatchQueue(
            label: "com.lakr233.libghostty-spm.in-memory-output",
            qos: .userInitiated
        )
        outputQueue.setSpecific(key: outputQueueKey, value: 1)
        self.write = write
        self.hostResize = hostResize
        self.restore = restore
        self.screenChanged = screenChanged
    }

    func setSurface(_ surface: ghostty_surface_t?) {
        condition.lock()
        generation &+= 1
        tail = nil
        self.surface = nil
        waitForActiveOperations()
        self.surface = surface
        let pendingOperations = surface == nil ? [] : takePendingOperations()
        let generation = generation
        for operation in pendingOperations {
            enqueue(operation, generation: generation)
        }
        tail = nil
        condition.unlock()
    }

    @discardableResult
    func clearSurface(ifMatches expectedSurface: ghostty_surface_t?) -> Bool {
        condition.lock()
        guard surface == expectedSurface else {
            condition.unlock()
            return false
        }

        generation &+= 1
        tail = nil
        pendingOperations.removeAll(keepingCapacity: false)
        pendingWriteBytes = 0
        surface = nil
        waitForActiveOperations()
        condition.unlock()
        return true
    }

    var currentSurface: ghostty_surface_t? {
        condition.lock()
        defer { condition.unlock() }
        return surface
    }

    func restoreCheckpointSynchronously(_ data: Data, console: Bool) -> Bool {
        guard data.count <= Self.maximumPendingWriteBytes,
              DispatchQueue.getSpecific(key: outputQueueKey) == nil
        else { return false }

        sealTail()
        return outputQueue.sync { [self] in
            let accepted = withCurrentSurface { surface in restore(surface, data, console) } ?? false
            if accepted {
                condition.lock()
                discardsWritesUntilReplacement = false
                condition.unlock()
                screenChanged()
            }
            return accepted
        }
    }

    @discardableResult
    func enqueueWrite(_ data: Data) -> Bool {
        admit(.write(Batch(data)))
    }

    @discardableResult
    func enqueueHostResize(_ viewport: InMemoryTerminalViewport) -> Bool {
        admit(.hostResize(viewport))
    }

    func withCurrentSurface<Result>(
        _ operation: (ghostty_surface_t) -> Result
    ) -> Result? {
        condition.lock()
        guard let surface else {
            condition.unlock()
            return nil
        }
        activeOperations += 1
        condition.unlock()

        defer { finishOperation() }
        return operation(surface)
    }

    private func sealTail() {
        condition.withLock { tail = nil }
    }

    func waitForPendingOutput() {
        sealTail()
        outputQueue.sync {}
    }

    private func admit(_ operation: Operation) -> Bool {
        condition.lock()
        defer { condition.unlock() }
        guard !discardsWritesUntilReplacement else { return false }
        let bytes = operation.byteCount
        if case .write = operation, bytes == 0 { return true }
        let fits = bytes <= Self.maximumPendingWriteBytes - queuedWriteBytes - pendingWriteBytes
        if fits, case let .write(batch) = operation, let tail,
           tail.data.count + bytes <= 64 * 1024 {
            tail.data.append(batch.data)
            queuedWriteBytes += bytes
            return true
        }
        guard fits, queuedOperations + pendingOperations.count < Self.maximumPendingOperations else {
            pendingOperations.removeAll()
            pendingWriteBytes = 0
            discardsWritesUntilReplacement = true
            return false
        }
        guard surface != nil else {
            pendingOperations.append(operation)
            pendingWriteBytes += bytes
            return true
        }
        enqueue(operation, generation: generation)
        return true
    }

    private func enqueue(_ operation: Operation, generation: UInt64) {
        if queuedOperations > 0, case let .write(batch) = operation {
            tail = batch
        } else {
            tail = nil
        }
        queuedWriteBytes += operation.byteCount
        queuedOperations += 1
        outputQueue.async { [self] in
            condition.lock()
            if case let .write(batch) = operation, tail === batch { tail = nil }
            let bytes = operation.byteCount
            condition.unlock()
            defer {
                condition.lock()
                queuedWriteBytes -= bytes
                queuedOperations -= 1
                condition.unlock()
            }
            withSurface(generation: generation) { surface in
                apply(operation, to: surface)
            }
        }
    }

    private func apply(_ operation: Operation, to surface: ghostty_surface_t) {
        switch operation {
        case let .write(batch):
            write(surface, batch.data)
        case let .hostResize(viewport):
            guard !hostResize(surface, viewport) else { break }
            condition.lock()
            generation &+= 1
            discardsWritesUntilReplacement = true
            condition.unlock()
            return
        }
        screenChanged()
    }

    private func takePendingOperations() -> [Operation] {
        defer {
            pendingOperations.removeAll(keepingCapacity: false)
            pendingWriteBytes = 0
        }
        return pendingOperations
    }

    private func withSurface(
        generation expectedGeneration: UInt64,
        _ operation: (ghostty_surface_t) -> Void
    ) {
        condition.lock()
        guard generation == expectedGeneration, let surface else {
            condition.unlock()
            return
        }
        activeOperations += 1
        condition.unlock()

        defer { finishOperation() }
        operation(surface)
    }

    private func finishOperation() {
        condition.lock()
        activeOperations -= 1
        if activeOperations == 0 {
            condition.broadcast()
        }
        condition.unlock()
    }

    private func waitForActiveOperations() {
        while activeOperations > 0 {
            condition.wait()
        }
    }
}
