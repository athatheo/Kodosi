import Foundation
import GhosttyKit

// A view and the operations already inside Ghostty own the attachment. Queued
// operations carry only its generation. They hold no native reference.
@MainActor
final class TerminalSurfaceAttachment {
    nonisolated(unsafe) let rawValue: ghostty_surface_t
    let generation: UInt64
    private let release: @MainActor @Sendable (ghostty_surface_t) -> Void

    nonisolated init(
        _ surface: ghostty_surface_t,
        generation: UInt64,
        release: @escaping @MainActor @Sendable (ghostty_surface_t) -> Void
    ) {
        rawValue = surface
        self.generation = generation
        self.release = release
    }

    isolated deinit {
        release(rawValue)
    }
}

final class InMemoryTerminalSurfaceAccess: @unchecked Sendable {
    typealias Write = @Sendable (ghostty_surface_t, Data) -> Void
    typealias HostResize = @Sendable (ghostty_surface_t, TerminalGridMetrics) -> Bool
    typealias Restore = @Sendable (ghostty_surface_t, Span<UInt8>, Bool) -> Bool

    // Bytes may be appended only while this is the queued tail, under lock.
    // Once the output queue takes it, the batch is immutable.
    private final class Batch: @unchecked Sendable {
        var data: Data
        init(_ data: Data) { self.data = data }
    }

    private enum Operation: Sendable {
        case write(Batch)
        case hostResize(TerminalGridMetrics)

        var byteCount: Int {
            guard case let .write(batch) = self else { return 0 }
            return batch.data.count
        }
    }

    static let maximumPendingWriteBytes = 8 * 1024 * 1024
    private static let maximumPendingOperations = 256

    private let lock = NSLock()
    private let outputQueue: DispatchQueue
    private let outputQueueKey = DispatchSpecificKey<UInt8>()
    private let write: Write
    private let hostResize: HostResize
    private let restore: Restore
    private var attachment: TerminalSurfaceAttachment?
    private var lastGeneration: UInt64 = 0
    private var onScreenChange: (@MainActor @Sendable () -> Void)?
    private var changedGeneration: UInt64?
    private var pendingOperations: [Operation] = []
    private var pendingWriteBytes = 0
    private var tail: Batch?
    private var queuedWriteBytes = 0
    private var queuedOperations = 0
    private var needsCheckpoint = false

    init(
        write: @escaping Write,
        hostResize: @escaping HostResize,
        restore: @escaping Restore
    ) {
        outputQueue = DispatchQueue(
            label: "com.lakr233.libghostty-spm.in-memory-output",
            qos: .userInitiated
        )
        outputQueue.setSpecific(key: outputQueueKey, value: 1)
        self.write = write
        self.hostResize = hostResize
        self.restore = restore
    }

    func attach(
        _ surface: ghostty_surface_t,
        onScreenChange: (@MainActor @Sendable () -> Void)?,
        release: @escaping @MainActor @Sendable (ghostty_surface_t) -> Void
    ) -> TerminalSurfaceAttachment {
        lock.lock()
        let previous = attachment
        lastGeneration &+= 1
        let next = TerminalSurfaceAttachment(surface, generation: lastGeneration, release: release)
        attachment = next
        self.onScreenChange = onScreenChange
        for operation in takePendingOperations() {
            enqueue(operation, generation: next.generation)
        }
        tail = nil
        lock.unlock()
        withExtendedLifetime(previous) {}
        return next
    }

    func clearSurface(ifMatches expectedSurface: ghostty_surface_t) {
        lock.lock()
        guard let previous = attachment, previous.rawValue == expectedSurface else {
            lock.unlock()
            return
        }
        attachment = nil
        onScreenChange = nil
        tail = nil
        lock.unlock()
        withExtendedLifetime(previous) {}
    }

    var currentSurface: ghostty_surface_t? {
        lock.withLock { attachment?.rawValue }
    }

    var surfaceGeneration: UInt64 {
        lock.withLock { attachment?.generation ?? 0 }
    }

    func observeScreenChanges(_ handler: (@MainActor @Sendable () -> Void)?) {
        lock.withLock { onScreenChange = handler }
    }

    func restoreCheckpointSynchronously(_ snapshot: Span<UInt8>, console: Bool) -> UInt64? {
        // The writer may be waiting for a main-thread mailbox tick.
        guard !Thread.isMainThread, DispatchQueue.getSpecific(key: outputQueueKey) == nil else { return nil }
        lock.withLock { tail = nil }
        return outputQueue.sync { [self] in
            guard let target = lock.withLock({ attachment }) else { return nil }
            guard restore(target.rawValue, snapshot, console) else { return nil }
            lock.withLock {
                if attachment === target { needsCheckpoint = false }
            }
            screenChanged(target.generation)
            return target.generation
        }
    }

    @discardableResult
    func enqueueWrite(_ data: Data) -> Bool {
        admit(.write(Batch(data)))
    }

    @discardableResult
    func enqueueHostResize(_ viewport: TerminalGridMetrics) -> Bool {
        admit(.hostResize(viewport))
    }

    func withCurrentSurface<Result>(
        _ operation: (ghostty_surface_t) -> Result
    ) -> Result? {
        guard let current = lock.withLock({ attachment }) else { return nil }
        return withExtendedLifetime(current) { operation(current.rawValue) }
    }

    func waitForPendingOutput() {
        lock.withLock { tail = nil }
        outputQueue.sync {}
    }

    private func admit(_ operation: Operation) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard !needsCheckpoint else { return false }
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
            needsCheckpoint = true
            return false
        }
        guard let attachment else {
            pendingOperations.append(operation)
            pendingWriteBytes += bytes
            return true
        }
        enqueue(operation, generation: attachment.generation)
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
            lock.lock()
            if case let .write(batch) = operation, tail === batch { tail = nil }
            let bytes = operation.byteCount
            let target = attachment?.generation == generation && !needsCheckpoint ? attachment : nil
            lock.unlock()
            defer {
                lock.withLock {
                    queuedWriteBytes -= bytes
                    queuedOperations -= 1
                }
            }
            if let target { apply(operation, to: target) }
        }
    }

    private func apply(_ operation: Operation, to target: TerminalSurfaceAttachment) {
        defer { withExtendedLifetime(target) {} }
        switch operation {
        case let .write(batch):
            write(target.rawValue, batch.data)
        case let .hostResize(viewport):
            guard hostResize(target.rawValue, viewport) else {
                lock.withLock {
                    if attachment === target { needsCheckpoint = true }
                }
                return
            }
        }
        screenChanged(target.generation)
    }

    private func takePendingOperations() -> [Operation] {
        defer {
            pendingOperations.removeAll(keepingCapacity: false)
            pendingWriteBytes = 0
        }
        return pendingOperations
    }

    private func screenChanged(_ generation: UInt64) {
        let schedule = lock.withLock {
            guard attachment?.generation == generation, onScreenChange != nil else { return false }
            defer { changedGeneration = generation }
            return changedGeneration == nil
        }
        guard schedule else { return }
        DispatchQueue.main.async { [self] in
            let handler = lock.withLock {
                defer { changedGeneration = nil }
                return attachment?.generation == changedGeneration ? onScreenChange : nil
            }
            handler?()
        }
    }
}
