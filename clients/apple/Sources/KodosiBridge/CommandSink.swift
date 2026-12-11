import Foundation
import KodosiKit
import Synchronization

@MainActor
public final class CommandSink {
    public typealias DispatchCompletion = @MainActor (Int32?) -> Void
    public typealias Transport = @Sendable (Data) -> Int32?

    public enum Delivery: Equatable, Sendable {
        case caller
        case app
    }

    private struct Pending {
        let operation: String
        let complete: (Result<RuntimeEvent, any Error>) -> Void
    }

    private struct Abandoned: Equatable {
        let requestId: String
        let operation: String
    }

    typealias Account = (userId: String?, epoch: UInt64)

    private struct Line {
        var transport: Transport?
        var account: Account = (nil, 0)
    }

    private static let mostAbandoned = 64

    private nonisolated let line = Mutex(Line())
    private var pending: [String: Pending] = [:]
    private var abandoned: [Abandoned] = []
    public var onFailure: ((String) -> Void)?

    public init(transport: Transport? = nil) {
        line.withLock { $0.transport = transport }
    }

    public var transport: Transport? {
        get { line.withLock { $0.transport } }
        set { line.withLock { $0.transport = newValue } }
    }

    nonisolated var account: Account {
        line.withLock { $0.account }
    }

    public func setAccount(userId: String?, epoch: UInt64) {
        let changed = line.withLock {
            guard $0.account != (userId, epoch) else { return false }
            $0.account = (userId, epoch)
            return true
        }
        if changed {
            cancelPending(RuntimeError.accountChanged)
        }
    }

    @discardableResult
    public func send(_ type: String, _ fields: [String: JSONValue] = [:]) -> Int32? {
        send(Self.command(type, fields))
    }

    @discardableResult
    public func send(_ command: some Encodable) -> Int32? {
        do {
            return try post(command)
        } catch {
            onFailure?(error.localizedDescription)
            return Int32(KODOSI_FFI_DESER_FAILED)
        }
    }

    nonisolated func post(_ type: String, _ fields: [String: JSONValue], for account: Account) -> Int32? {
        do {
            return try post(Self.command(type, fields), for: account)
        } catch {
            return Int32(KODOSI_FFI_DESER_FAILED)
        }
    }

    private nonisolated func post(_ command: some Encodable, for account: Account? = nil) throws -> Int32? {
        let line = line.withLock { $0 }
        if let account, account != line.account {
            return nil
        }
        guard let transport = line.transport else { return nil }
        return try transport(JSONEncoder().encode(RuntimeCommandEnvelope(
            accountUserId: line.account.userId,
            accountEpoch: line.account.epoch,
            command: command,
        )))
    }

    private nonisolated static func command(_ type: String, _ fields: [String: JSONValue]) -> RuntimeCommand {
        var fields = fields
        if fields["requestId"] == nil {
            fields["requestId"] = .string(UUIDv7.generate())
        }
        return RuntimeCommand(type: type, fields: fields)
    }

    public func perform(_ type: String, _ fields: [String: JSONValue] = [:]) {
        let result = send(type, fields)
        if !Self.didAcceptSynchronously(result) {
            onFailure?(result.map { RuntimeError.rejected($0).localizedDescription }
                ?? RuntimeError.unavailable.localizedDescription)
        }
    }

    private func requestId(for fields: [String: JSONValue]) throws -> String {
        guard pending.count < 64 else { throw RuntimeError.rejected(Int32(KODOSI_FFI_BUSY)) }
        let requestId = fields["requestId"]?.stringValue ?? UUIDv7.generate()
        guard pending[requestId] == nil, !abandoned.contains(where: { $0.requestId == requestId }) else {
            throw RuntimeError.invalidResponse(String(localized: "That is already in progress.", bundle: .module))
        }
        return requestId
    }

    public func request(_ type: String, _ fields: [String: JSONValue] = [:], completion: @escaping (Result<RuntimeEvent, any Error>) -> Void) {
        do {
            try submit(type, fields, id: requestId(for: fields), completion: completion)
        } catch {
            completion(.failure(error))
        }
    }

    private func submit(_ type: String, _ fields: [String: JSONValue], id requestId: String,
                        completion: @escaping (Result<RuntimeEvent, any Error>) -> Void)
    {
        var fields = fields
        fields["requestId"] = .string(requestId)
        pending[requestId] = Pending(operation: type, complete: completion)
        let result = send(type, fields)
        if !Self.didAcceptSynchronously(result) {
            finish(requestId, result: .failure(result.map(RuntimeError.rejected) ?? RuntimeError.unavailable))
        }
    }

    public func request(_ type: String, _ fields: [String: JSONValue] = [:]) async throws -> RuntimeEvent {
        let requestId = try requestId(for: fields)
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                guard !Task.isCancelled else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                submit(type, fields, id: requestId) { continuation.resume(with: $0) }
            }
        } onCancel: {
            Task { @MainActor [weak self] in self?.abandon(requestId) }
        }
    }

    public func mutate(
        _ operation: String, session target: RuntimeSession, current: RuntimeSession?, fields: [String: JSONValue] = [:],
    ) async throws {
        guard let current, current.incarnationId == target.incarnationId else {
            throw RuntimeError.operation(String(localized: "This session changed. Try again.", bundle: .module))
        }
        var fields = fields
        fields["sessionId"] = .string(current.id)
        fields["expectedRuntimeIncarnationId"] = .string(current.incarnationId)
        _ = try await request(operation, fields)
    }

    @discardableResult
    public func receive(_ event: RuntimeEvent) -> Delivery {
        guard let requestId = event.string("requestId"), let operation = event.string("operation") else { return .app }
        let area = operation.prefix(while: { $0 != "." })
        let failed = event.type == area + ".error"
        guard failed || event.type == area + ".result" else { return .app }
        if let pending = pending[requestId], pending.operation == operation {
            finish(requestId, result: failed ? .failure(Self.failure(event)) : .success(event))
            return .caller
        }
        if let index = abandoned.firstIndex(of: Abandoned(requestId: requestId, operation: operation)) {
            abandoned.remove(at: index)
            return .caller
        }
        return .app
    }

    private static func failure(_ event: RuntimeEvent) -> RuntimeError {
        let message = event.string("message") ?? String(localized: "That did not work.", bundle: .module)
        return event.refused ? .refused(message) : .operation(message)
    }

    public func cancelPending(_ error: any Error = RuntimeError.unavailable) {
        let waiting = pending
        pending.removeAll()
        for (requestId, request) in waiting {
            remember(Abandoned(requestId: requestId, operation: request.operation))
        }
        for request in waiting.values {
            request.complete(.failure(error))
        }
    }

    public func abandonPending() {
        cancelPending(RuntimeError.timedOut)
    }

    private func finish(_ requestId: String, result: Result<RuntimeEvent, any Error>) {
        pending.removeValue(forKey: requestId)?.complete(result)
    }

    private func abandon(_ requestId: String) {
        guard let pending = pending.removeValue(forKey: requestId) else { return }
        remember(Abandoned(requestId: requestId, operation: pending.operation))
        pending.complete(.failure(CancellationError()))
    }

    private func remember(_ request: Abandoned) {
        abandoned.append(request)
        if abandoned.count > Self.mostAbandoned {
            abandoned.removeFirst()
        }
    }

    public nonisolated static func didAcceptSynchronously(_ result: Int32?) -> Bool {
        result == Int32(KODOSI_FFI_OK)
    }

    public func sendTerminalFocus(sessionId: String, clientId: String, subscriptionGeneration: UInt64, requestId: String,
                                  expectedRuntimeIncarnationId: String, returning: Bool = false) -> Int32?
    {
        send(TerminalCommand.focus(sessionId: sessionId, clientId: clientId, subscriptionGeneration: subscriptionGeneration,
                                   requestId: requestId, expectedRuntimeIncarnationId: expectedRuntimeIncarnationId,
                                   returning: returning))
    }

    public func sendTerminalBlur(sessionId: String, clientId: String, subscriptionGeneration: UInt64,
                                 expectedRuntimeIncarnationId: String) -> Int32?
    {
        send(TerminalCommand.blur(sessionId: sessionId, clientId: clientId, subscriptionGeneration: subscriptionGeneration,
                                  requestId: UUIDv7.generate(), expectedRuntimeIncarnationId: expectedRuntimeIncarnationId))
    }

    @discardableResult
    public func sendTerminalResize(sessionId: String, identity: TerminalResizeIdentity,
                                   completion: DispatchCompletion? = nil) -> Int32?
    {
        let result = send(TerminalCommand.resize(sessionId: sessionId, identity: identity))
        completion?(result)
        return result
    }
}
