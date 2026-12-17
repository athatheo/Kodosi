import Foundation
@testable import KodosiBridge
import KodosiKit
import Synchronization
import Testing

@MainActor
@Suite(.serialized)
struct SpeechStreamTests {
    private func open(_ stream: SpeechStream, _ commands: CommandSink, _ log: ProjectCommandLog) async throws -> String {
        let opening = Task { try await stream.open() }
        let command = try await log.next("speech.open")
        let id = try #require(command["stream"] as? String)
        try commands.receive(documentEvent("speech.result", [
            "requestId": #require(command["requestId"]), "operation": "speech.open",
        ]))
        try await opening.value
        return id
    }

    @Test func `a busy speech feed preserves audio order and control frames at capacity`() async throws {
        let log = ProjectCommandLog()
        let busy = Mutex(true)
        let commands = CommandSink { data in
            RuntimeContract.verify(data)
            if let command = try? JSONDecoder().decode([String: JSONValue].self, from: data),
               command["type"] == .string("speech.feed"), busy.withLock({ wasBusy in
                   defer { wasBusy = false }
                   return wasBusy
               })
            {
                return Int32(KODOSI_FFI_BUSY)
            }
            log.append(data)
            return 0
        }
        let speech = SpeechAccount.shared
        speech.reset(commands)
        defer { speech.reset(commands) }
        try speech.receive(documentEvent("speech.state", ["enabled": true, "revision": 7]))
        let stream = try SpeechStream(revision: 7, source: ["kind": .string("dictation"), "languages": .array([])])
        for i in 0 ..< 64 {
            try stream.audio(Data([UInt8(i), 0]))
        }
        stream.flush()
        let id = try await open(stream, commands, log)
        let finishing = Task { try await stream.finish() }
        defer { finishing.cancel() }
        for i in 0 ..< 66 {
            let command = try await log.next("speech.feed")
            #expect(command["stream"] as? String == id)
            let frame = try #require(command["feed"] as? [String: String])
            if i < 64 {
                #expect(frame["data"] == Data([UInt8(i), 0]).base64EncodedString())
            } else {
                #expect(frame["kind"] == (i == 64 ? "flush" : "finish"))
            }
        }
        try speech.receive(documentEvent("speech.frame", ["stream": id, "frame": ["kind": "closed"]]))
        try await finishing.value
    }

    @Test func `cancelling a final receipt retires just that speech stream`() async throws {
        let log = ProjectCommandLog()
        let commands = CommandSink { data in
            log.append(data)
            return 0
        }
        let speech = SpeechAccount.shared
        speech.reset(commands)
        defer { speech.reset(commands) }
        try speech.receive(documentEvent("speech.state", ["enabled": true, "revision": 2]))
        #expect(throws: RuntimeError.accountChanged) {
            try SpeechStream(revision: 1, source: ["kind": .string("dictation")])
        }
        let stream = try SpeechStream(revision: 2, source: ["kind": .string("dictation"), "languages": .array([])])
        let id = try await open(stream, commands, log)
        let finishing = Task { try await stream.finish() }
        let finish = try await log.next("speech.feed")
        #expect((finish["feed"] as? [String: String])?["kind"] == "finish")
        finishing.cancel()
        let cancel = try await log.next("speech.feed")
        #expect(cancel["stream"] as? String == id)
        #expect((cancel["feed"] as? [String: String])?["kind"] == "cancel")
        await #expect(throws: CancellationError.self) { try await finishing.value }
    }
}
