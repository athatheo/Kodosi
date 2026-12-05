import Foundation
import KodosiBridge
@testable import KodosiDesktopCore

extension CommandSink {
    func transport(_ answer: @escaping @MainActor (Data) -> Int32?) {
        transport = { data in MainActor.assumeIsolated { answer(data) } }
    }
}

func runtimeEvent(_ type: String, epoch: UInt64 = 1, userId: String? = "owner", fields: [String: JSONValue] = [:]) throws -> RuntimeEvent {
    var value = fields
    value["type"] = .string(type)
    value["accountEpoch"] = .uint(epoch)
    value["accountUserId"] = userId.map(JSONValue.string) ?? .null
    return try JSONDecoder().decode(RuntimeEvent.self, from: JSONEncoder().encode(value))
}

func runtimeReady(epoch: UInt64 = 1, userId: String? = "owner") throws -> RuntimeEvent {
    try runtimeEvent("system.ready", epoch: epoch, userId: userId, fields: [
        "protocolVersion": .int(Int64(RuntimeHandle.expectedProtocolVersion)), "awaySeconds": .uint(180),
    ])
}

func runtimeSession(_ id: String = "01992e43-53db-7040-8e02-f6ebf4149b28", kind: String = "remote",
                    connection: String = "offline", ownerUserId: String? = nil,
                    hostDeviceId: String? = nil) throws -> RuntimeSession
{
    var fields: [String: JSONValue] = [
        "id": .string(id), "incarnationId": .string("01992e43-53db-7040-8e02-f6ebf4149b29"),
        "kind": .string(kind), "name": .string("Terminal"), "workingDir": .string("/remote/project"),
        "isOwner": .bool(true), "status": .string("running"), "attention": .bool(false), "hidden": .bool(false), "working": .bool(false),
        "connectionState": .string(connection),
        "sharedWith": .array([]), "shownFace": .string("terminal"),
    ]
    fields["ownerUserId"] = ownerUserId.map(JSONValue.string)
    fields["hostDeviceId"] = hostDeviceId.map(JSONValue.string)
    return try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode(fields))
}
