import Foundation
import KodosiBridge
import Testing

@MainActor
struct DosiCanvasTests {
    private let dosi = DosiStore(commands: CommandSink())
    private let here = UUID().uuidString.lowercased()
    private let there = UUID().uuidString.lowercased()

    @Test func `a step that showed a file opens it on the canvas of the computer that ran the step`() throws {
        try deliver([
            canvas(here, kind: "local", host: nil, files: ["notes.md"]),
            canvas(there, kind: "remote", host: "studio", files: ["old/plan.md", "plan.md"]),
        ])
        let step = try step("show", "file", "plan.md")

        let studio = try #require(dosi.canvas(showing: step, on: "studio"))
        #expect(studio.id == there)
        #expect(studio.canvas?.shown(by: step)?.key == "/home/ana/.kodosi/dosi/plan.md")

        let mine = try #require(dosi.canvas(showing: step, on: nil))
        #expect(mine.id == here)
        #expect(mine.canvas?.shown(by: step) == nil)
        #expect(dosi.canvas(showing: step, on: "laptop") == nil)
    }

    @Test func `a step that read a file or showed a session opens no canvas item`() throws {
        try deliver([canvas(here, kind: "local", host: nil, files: ["plan.md"])])
        let shown = try #require(dosi.canvases.first?.canvas)
        let read = try step("read", "file", "plan.md")
        let session = try step("show", "terminal", "plan.md")
        #expect(shown.shown(by: read) == nil)
        #expect(shown.shown(by: session) == nil)
    }

    private func step(_ action: String, _ kind: String, _ value: String) throws -> DosiTool {
        let step: [String: Any] = ["action": action, "target": ["kind": kind, "value": value], "status": "done"]
        return try JSONDecoder().decode(DosiTool.self, from: JSONSerialization.data(withJSONObject: step))
    }

    private func canvas(_ id: String, kind: String, host: String?, files: [String]) -> [String: Any] {
        var entry: [String: Any] = [
            "id": id, "incarnationId": UUID().uuidString.lowercased(), "name": "Dosi", "kind": kind, "dosi": true,
            "status": "running", "connectionState": kind == "local" ? "local" : "connected", "isOwner": true,
            "attention": false, "unread": false, "hidden": false, "prompt": false, "repository": false, "working": false,
            "direct": false, "connectedUsers": [String](), "sharedWith": [String](), "shownFace": "terminal", "look": "dark",
            "workingDir": "/home/ana/.kodosi/dosi",
            "canvas": [
                "home": "/home/ana", "sequence": 1,
                "items": files.enumerated().map { index, name in
                    [
                        "key": "/home/ana/.kodosi/dosi/\(name)", "name": String(name.split(separator: "/").last ?? ""), "kind": "page",
                        "revision": 1, "changed": index + 1, "bytes": 10,
                    ] as [String: Any]
                },
            ] as [String: Any],
        ]
        entry["hostName"] = host
        return entry
    }

    private func deliver(_ canvases: [[String: Any]]) throws {
        let payload: [String: Any] = ["type": "dosi.canvases", "accountUserId": "user-1", "accountEpoch": 1, "canvases": canvases]
        let data = try JSONSerialization.data(withJSONObject: payload)
        try dosi.receive(JSONDecoder().decode(RuntimeEvent.self, from: data))
    }
}
