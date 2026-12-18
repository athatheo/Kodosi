import Foundation
import Synchronization

public final class TerminalSubscriptionRegistry: Sendable {
    public typealias ConnectionFailure = @Sendable (String) -> Void
    public typealias CheckpointHandler = @Sendable (_ snapshot: Span<UInt8>, _ console: Bool, _ columns: UInt16, _ rows: UInt16) -> Int32

    public struct Connection: Sendable {
        public let subscriptionId: String
        public let subscriptionGeneration: UInt64
        public let onData: @Sendable (Data) -> Void
        public let onControl: @Sendable (Data) -> Void
        public let onCheckpoint: CheckpointHandler
        fileprivate(set) var pendingFailure: ConnectionFailure?

        public init(
            subscriptionId: String,
            subscriptionGeneration: UInt64,
            onData: @escaping @Sendable (Data) -> Void,
            onControl: @escaping @Sendable (Data) -> Void,
            onCheckpoint: @escaping CheckpointHandler,
            onConnectionFailure: @escaping ConnectionFailure,
        ) {
            self.subscriptionId = subscriptionId
            self.subscriptionGeneration = subscriptionGeneration
            self.onData = onData
            self.onControl = onControl
            self.onCheckpoint = onCheckpoint
            pendingFailure = onConnectionFailure
        }

        fileprivate func matches(_ id: String, _ generation: UInt64) -> Bool {
            subscriptionId == id && subscriptionGeneration == generation
        }
    }

    private let connections = Mutex<[String: Connection]>([:])

    func install(_ connection: Connection, sessionId: String) -> Bool {
        connections.withLock { connections in
            if let current = connections[sessionId],
               current.subscriptionGeneration >= connection.subscriptionGeneration
            {
                return false
            }
            connections[sessionId] = connection
            return true
        }
    }

    func connection(
        sessionId: String,
        subscriptionId: String,
        subscriptionGeneration: UInt64,
    ) -> Connection? {
        connections.withLock { connections in
            guard let connection = connections[sessionId],
                  connection.matches(subscriptionId, subscriptionGeneration) else { return nil }
            return connection
        }
    }

    func contains(
        sessionId: String,
        subscriptionId: String,
        subscriptionGeneration: UInt64,
    ) -> Bool {
        connection(
            sessionId: sessionId,
            subscriptionId: subscriptionId,
            subscriptionGeneration: subscriptionGeneration,
        ) != nil
    }

    func remove(
        sessionId: String,
        subscriptionId: String,
        subscriptionGeneration: UInt64,
    ) -> Connection? {
        connections.withLock { connections in
            guard connections[sessionId]?.matches(subscriptionId, subscriptionGeneration) == true else { return nil }
            return connections.removeValue(forKey: sessionId)
        }
    }

    func complete(
        sessionId: String,
        subscriptionId: String,
        subscriptionGeneration: UInt64,
        failure: String?,
    ) {
        let pending = connections.withLock { connections -> ConnectionFailure? in
            guard let connection = connections[sessionId],
                  connection.matches(subscriptionId, subscriptionGeneration),
                  let notify = connection.pendingFailure else { return nil }
            if failure == nil {
                connections[sessionId]?.pendingFailure = nil
            } else {
                connections.removeValue(forKey: sessionId)
            }
            return notify
        }
        if let failure { pending?(failure) }
    }

    func removeAll() -> [ConnectionFailure] {
        connections.withLock { connections in
            let pending = connections.values.compactMap(\.pendingFailure)
            connections.removeAll()
            return pending
        }
    }
}
