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
            let element = storage[head]
            storage[head] = nil
            head = (head + 1) % storage.count
            count -= 1
            return element
        }

        mutating func mutateLast(_ body: (inout Element) -> Void) -> Bool {
            guard count > 0 else { return false }
            let index = (head + count - 1) % storage.count
            guard var element = storage[index] else { return false }
            body(&element)
            storage[index] = element
            return true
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

    private struct SessionQueue {
        let epoch: UInt64
        var chunks = Ring<Chunk>()
        var byteCount = 0
        var inFlight = false
        var retryBlocked = false
    }

    private struct Candidate {
        let sessionId: String
        let epoch: UInt64
        var chunk: Chunk
    }

    private struct State {
        var sessions: [String: SessionQueue] = [:]
        var ready = Ring<String>()
        var readyIds: Set<String> = []
        var totalBytes = 0
        var draining = false
        var nextEpoch: UInt64 = 0

        mutating func scheduleReady(_ sessionId: String, session: inout SessionQueue) {
            guard !session.inFlight,
                  !session.retryBlocked,
                  !session.chunks.isEmpty,
                  readyIds.insert(sessionId).inserted
            else {
                return
            }
            ready.append(sessionId)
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
            var session: SessionQueue
            if let existing = state.sessions[sessionId] {
                session = existing
            } else {
                state.nextEpoch &+= 1
                session = SessionQueue(epoch: state.nextEpoch)
            }
            if session.byteCount + data.count > perSessionBudget {
                rejection = .budgetExceeded(perSession: true)
                return
            }
            if state.totalBytes + data.count > globalBudget {
                rejection = .budgetExceeded(perSession: false)
                return
            }

            var didCoalesce = false
            _ = session.chunks.mutateLast { tail in
                guard tail.coalescingToken == coalescingToken,
                      tail.data.count + data.count <= coalesceLimit
                else { return }
                tail.data.append(data)
                didCoalesce = true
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
            if !session.inFlight, !session.retryBlocked, state.readyIds.insert(sessionId).inserted {
                state.ready.append(sessionId)
            }
            state.sessions[sessionId] = session
            if !state.draining {
                state.draining = true
                shouldStart = true
            }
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
            state.readyIds.remove(sessionId)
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
            while let sessionId = state.ready.popFirst() {
                state.readyIds.remove(sessionId)
                guard var session = state.sessions[sessionId],
                      !session.inFlight,
                      !session.retryBlocked,
                      let chunk = session.chunks.popFirst()
                else {
                    continue
                }
                session.inFlight = true
                state.sessions[sessionId] = session
                return Candidate(sessionId: sessionId, epoch: session.epoch, chunk: chunk)
            }
            state.draining = false
            return nil
        }
    }

    private func finish(_ candidate: Candidate, failure: TerminalInputFailure?) {
        var shouldStart = false
        state.withLock { state in
            guard var session = state.sessions[candidate.sessionId],
                  session.epoch == candidate.epoch
            else { return }
            session.inFlight = false
            session.byteCount -= candidate.chunk.data.count
            state.totalBytes -= candidate.chunk.data.count
            if session.byteCount == 0, session.chunks.isEmpty {
                state.sessions.removeValue(forKey: candidate.sessionId)
            } else {
                state.scheduleReady(candidate.sessionId, session: &session)
                state.sessions[candidate.sessionId] = session
            }
            if !state.draining, !state.readyIds.isEmpty {
                state.draining = true
                shouldStart = true
            }
        }
        if let failure {
            candidate.chunk.onFailure(failure)
        }
        if shouldStart {
            Task { await drain() }
        }
    }

    private func retry(_ candidate: Candidate) {
        var retried = candidate.chunk
        let delay = busyDelays[min(retried.busyAttempt, busyDelays.count - 1)]
        retried.busyAttempt += 1
        state.withLock { state in
            guard var session = state.sessions[candidate.sessionId],
                  session.epoch == candidate.epoch
            else { return }
            session.inFlight = false
            session.retryBlocked = true
            session.chunks.prepend(retried)
            state.sessions[candidate.sessionId] = session
        }
        Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled else { return }
            self?.unblockRetry(sessionId: candidate.sessionId, epoch: candidate.epoch)
        }
    }

    private func unblockRetry(sessionId: String, epoch: UInt64) {
        var shouldStart = false
        state.withLock { state in
            guard var session = state.sessions[sessionId], session.epoch == epoch else { return }
            session.retryBlocked = false
            state.scheduleReady(sessionId, session: &session)
            state.sessions[sessionId] = session
            if !state.draining, state.readyIds.contains(sessionId) {
                state.draining = true
                shouldStart = true
            }
        }
        if shouldStart {
            Task { await drain() }
        }
    }
}
