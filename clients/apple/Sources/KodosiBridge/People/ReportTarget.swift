import Foundation

/// A report identifies only a person, a project post or the kind of output.
public enum ReportTarget {
    case person(PersonEntry)
    case projectMessage(project: String, item: String)
    case agentReply, dosiReply, image, sketch

    private var target: JSONValue {
        switch self {
        case let .person(person): ["kind": "person", "username": .string(person.handle)]
        case let .projectMessage(project, item): ["kind": "projectMessage", "projectId": .string(project), "itemId": .string(item)]
        case .agentReply: ["kind": "agentReply"]
        case .dosiReply: ["kind": "dosiReply"]
        case .image: ["kind": "image"]
        case .sketch: ["kind": "sketch"]
        }
    }

    @MainActor
    public func submit(id: String, note: String, via commands: CommandSink) async throws {
        _ = try await commands.request("reports.submit", [
            "reportId": .string(id), "target": target, "note": .string(note.trimmingCharacters(in: .whitespacesAndNewlines)),
        ])
    }
}
