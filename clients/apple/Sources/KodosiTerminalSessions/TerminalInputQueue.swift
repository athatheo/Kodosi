import Foundation
import KodosiBridge
import KodosiKit
import Synchronization

public enum TerminalInputFailure: Equatable, Sendable {
    case budgetExceeded(perSession: Bool)
    case runtimeUnavailable
    case rejected(code: Int32)

    public var userMessage: String {
        switch self {
        case let .budgetExceeded(perSession):
            if perSession {
                return String(localized: "This terminal still waits for earlier typing. Kodosi did not send your paste.", bundle: .module)
            }
            return String(localized: "That paste is too large, so Kodosi did not send it.", bundle: .module)
        case .runtimeUnavailable:
            return String(localized: "Kodosi stopped before it sent your typing.", bundle: .module)
        case let .rejected(code):
            return RuntimeError.words(for: code) ?? String(localized: "Kodosi did not send your typing.", bundle: .module)
        }
    }
}

public final class TerminalInputQueue: Sendable {
    public static let chunkBytes = 64 * 1024

    public static let shared = TerminalInputQueue(
        perSessionBudget: defaultPerSessionBudget,
        globalBudget: defaultGlobalBudget,
        coalesceLimit: chunkBytes,
        busyDelays: defaultBusyDelays,
    )

    public typealias Sender = @Sendable (Data) -> Int32?
    public typealias FailureHandler = @Sendable (TerminalInputFailure) -> Void

    private struct Chunk {
        var data: Data
        let send: Sender
        let onFailure: FailureHandler
        let coalescingToken: UInt64
        var busyAttempt = 0
    }

    private struct Ring<Element> {
        private var storage: [Element?] = Array(repeating: nil, count: 8)
        private var head = 0
        private(set) var count = 0

        var isEmpty: Bool {
            count == 0
        }

        mutating func append(_ element: Element) {
            ensureCapacity()
            storage[(head + count) % storage.count] = element
            count += 1
        }

        mutating func prepend(_ element: Element) {
            ensureCapacity()
            head = (head - 1 + storage.count) % storage.count
            storage[head] = element
            count += 1
        }

        mutating func popFirst() -> Element? {
            guard count > 0 else { return nil }
            let element = storage[head].take()
            head = (head + 1) % storage.count
            count -= 1
            return element
        }

        mutating func updateLast(_ body: (inout Element) -> Bool) -> Bool {
            guard count > 0 else { return false }
            let index = (head + count - 1) % storage.count
            // The slot must not retain another copy of a growing Data buffer.
            guard var element = storage[index].take() else { return false }
            let updated = body(&element)
            storage[index] = element
            return updated
        }

        private mutating func ensureCapacity() {
            guard count == storage.count else { return }
            var expanded: [Element?] = Array(repeating: nil, count: storage.count * 2)
            for offset in 0 ..< count {
                expanded[offset] = storage[(head + offset) % storage.count]
            }
            storage = expanded
            head = 0
        }
    }

    private struct Turn: Sendable {
        let sessionId: String
        let epoch: UInt64
    }

    /// Accessed only under the state mutex. A reference keeps the ring unique
    /// when appending to an existing session in the dictionary.
    private final class SessionQueue {
        let epoch: UInt64
        var chunks = Ring<Chunk>()
        var byteCount = 0

        init(epoch: UInt64) {
            self.epoch = epoch
        }
    }

    private struct Candidate {
        let turn: Turn
        let chunk: Chunk
    }

    private struct State {
        var sessions: [String: SessionQueue] = [:]
        // Each live session has one turn, either ready, sending or waiting to retry.
        // An old turn cannot pick up a new session's input after cancellation.
        var ready = Ring<Turn>()
        var totalBytes = 0
        var draining = false
        var nextEpoch: UInt64 = 0

        func session(for turn: Turn) -> SessionQueue? {
            guard let session = sessions[turn.sessionId], session.epoch == turn.epoch else { return nil }
            return session
        }

        mutating func schedule(_ turn: Turn) -> Bool {
            ready.append(turn)
            guard !draining else { return false }
            draining = true
            return true
        }
    }

    private static let defaultPerSessionBudget = 8 * 1024 * 1024
    private static let defaultGlobalBudget = 32 * 1024 * 1024
    private static let defaultBusyDelays: [Duration] = [
        .milliseconds(5),
        .milliseconds(10),
        .milliseconds(20),
        .milliseconds(40),
        .milliseconds(80),
        .milliseconds(160),
        .milliseconds(250),
    ]

    private let state = Mutex(State())
    private let perSessionBudget: Int
    private let globalBudget: Int
    private let coalesceLimit: Int
    private let busyDelays: [Duration]

    public init(
        perSessionBudget: Int,
        globalBudget: Int,
        coalesceLimit: Int,
        busyDelays: [Duration],
    ) {
        precondition(perSessionBudget > 0)
        precondition(globalBudget >= perSessionBudget)
        precondition(coalesceLimit > 0)
        precondition(!busyDelays.isEmpty)
        self.perSessionBudget = perSessionBudget
        self.globalBudget = globalBudget
        self.coalesceLimit = coalesceLimit
        self.busyDelays = busyDelays
    }

    public func enqueue(
        _ data: Data,
        sessionId: String,
        coalescingToken: UInt64,
        send: @escaping Sender,
        onFailure: @escaping FailureHandler,
    ) {
        guard !data.isEmpty else { return }
        var shouldStart = false
        var rejection: TerminalInputFailure?
        state.withLock { state in
            let existing = state.sessions[sessionId]
            if (existing?.byteCount ?? 0) + data.count > perSessionBudget {
                rejection = .budgetExceeded(perSession: true)
                return
            }
            if state.totalBytes + data.count > globalBudget {
                rejection = .budgetExceeded(perSession: false)
                return
            }

            let session: SessionQueue
            if let existing {
                session = existing
            } else {
                state.nextEpoch &+= 1
                session = SessionQueue(epoch: state.nextEpoch)
                state.sessions[sessionId] = session
                shouldStart = state.schedule(Turn(sessionId: sessionId, epoch: session.epoch))
            }
            let didCoalesce = session.chunks.updateLast { tail in
                guard tail.coalescingToken == coalescingToken,
                      tail.data.count + data.count <= coalesceLimit
                else { return false }
                tail.data.append(data)
                return true
            }
            if !didCoalesce {
                session.chunks.append(Chunk(
                    data: data,
                    send: send,
                    onFailure: onFailure,
                    coalescingToken: coalescingToken,
                ))
            }
            session.byteCount += data.count
            state.totalBytes += data.count
        }

        if let rejection {
            onFailure(rejection)
            return
        }
        if shouldStart {
            Task { await drain() }
        }
    }

    public func cancel(sessionId: String) {
        state.withLock { state in
            guard let session = state.sessions.removeValue(forKey: sessionId) else { return }
            state.totalBytes -= session.byteCount
        }
    }

    private func drain() async {
        while let candidate = takeCandidate() {
            let result = candidate.chunk.send(candidate.chunk.data)
            switch result {
            case Int32(KODOSI_FFI_OK)?:
                finish(candidate, failure: nil)
            case Int32(KODOSI_FFI_BUSY)?:
                retry(candidate)
            case nil:
                finish(candidate, failure: .runtimeUnavailable)
            case let code?:
                finish(candidate, failure: .rejected(code: code))
            }
            await Task.yield()
        }
    }

    private func takeCandidate() -> Candidate? {
        state.withLock { state in
            while let turn = state.ready.popFirst() {
                guard let chunk = state.session(for: turn)?.chunks.popFirst() else { continue }
                return Candidate(turn: turn, chunk: chunk)
            }
            state.draining = false
            return nil
        }
    }

    private func finish(_ candidate: Candidate, failure: TerminalInputFailure?) {
        let accepted = state.withLock { state in
            guard let session = state.session(for: candidate.turn) else { return false }
            session.byteCount -= candidate.chunk.data.count
            state.totalBytes -= candidate.chunk.data.count
            if session.chunks.isEmpty {
                state.sessions.removeValue(forKey: candidate.turn.sessionId)
            } else {
                state.ready.append(candidate.turn)
            }
            return true
        }
        if accepted, let failure {
            candidate.chunk.onFailure(failure)
        }
    }

    private func retry(_ candidate: Candidate) {
        let turn = candidate.turn
        var retried = candidate.chunk
        let delay = busyDelays[min(retried.busyAttempt, busyDelays.count - 1)]
        retried.busyAttempt += 1
        let queued = state.withLock { state in
            guard let session = state.session(for: turn) else { return false }
            session.chunks.prepend(retried)
            return true
        }
        guard queued else { return }
        Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled else { return }
            self?.unblockRetry(turn)
        }
    }

    private func unblockRetry(_ turn: Turn) {
        let shouldStart = state.withLock { state in
            state.session(for: turn) != nil && state.schedule(turn)
        }
        if shouldStart {
            Task { await drain() }
        }
    }
}
