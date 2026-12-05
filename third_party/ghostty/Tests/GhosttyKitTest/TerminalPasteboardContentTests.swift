import AppKit
import Foundation
@testable import GhosttyTerminal
import Testing

@Suite(.serialized)
struct TerminalPasteboardContentTests {
    @Test
    func `files copied in Finder paste as files, not as their names`() {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let file = URL(fileURLWithPath: "/Users/me/Desktop/Screenshot 2026.png")
        pasteboard.clearContents()
        pasteboard.writeObjects([file as NSURL, "Screenshot 2026.png" as NSString])

        #expect(TerminalPasteboardContent.paste(from: pasteboard) == .files)
        #expect(TerminalPasteboardContent.files(from: pasteboard) == [file])
    }

    @Test
    func `program clipboard writes keep every representation`() {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        let image = Data([0x89, 0x50, 0x4E, 0x47])

        TerminalPasteboardContent.write(
            [
                .init(mime: "text/plain", data: Data("copied by a program".utf8)),
                .init(mime: "text/html", data: Data("<b>copied</b>".utf8)),
                .init(mime: "image/png", data: image),
            ],
            to: pasteboard
        )

        #expect(pasteboard.string(forType: .string) == "copied by a program")
        #expect(pasteboard.string(forType: .html) == "<b>copied</b>")
        #expect(pasteboard.data(forType: .png) == image)
    }

}
