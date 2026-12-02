import Foundation
@testable import KodosiBridge
import Testing

@Test func `dropped words and a dropped link go as their text, not as files`() async throws {
    let words = NSItemProvider(object: "git status" as NSString)
    let link = try NSItemProvider(object: #require(URL(string: "https://kodosi.com/docs")) as NSURL)
    #expect(words.fileType == nil && words.pictureType == nil)
    #expect(link.fileType == nil && link.pictureType == nil)
    #expect(await FileCopy.words(of: words) == "git status")
    #expect(await FileCopy.words(of: link) == "https://kodosi.com/docs")
}
