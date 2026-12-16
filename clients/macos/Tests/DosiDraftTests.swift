import Foundation
import KodosiBridge
@testable import KodosiDesktopCore
import Testing

@Test func `a late Dosi file read and save cannot replace a newer draft`() throws {
    func file(_ text: String) throws -> DosiFile {
        try JSONDecoder().decode(DosiFile.self, from: JSONEncoder().encode(["text": JSONValue.string(text), "edited": .bool(true)]))
    }

    var draft = DosiDraft()
    func begin(writing: Bool) throws -> DosiDraft.Request {
        let request = draft.begin(writing: writing)
        return try #require(request)
    }

    let open = try begin(writing: false)
    let opened = try draft.finish(open, with: file("first"))
    #expect(opened)
    let refresh = try begin(writing: false)
    draft.text = "saved"
    let save = try begin(writing: true)
    draft.text = "keep writing"
    let replaced = try draft.finish(refresh, with: file("old"))
    #expect(!replaced && draft.saving)
    let acknowledged = try draft.finish(save, with: file("saved"))
    #expect(acknowledged && draft.text == "keep writing" && draft.changed)
    let retry = try begin(writing: true)
    let failed = draft.finish(retry, with: nil)
    #expect(failed && draft.text == "keep writing" && draft.changed && !draft.saving)
    draft.text = "saved"
    #expect(!draft.changed)
}
