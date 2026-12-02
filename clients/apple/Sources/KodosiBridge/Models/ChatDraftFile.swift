import Foundation

/// A file that a person added to the message that they write, which goes as it is.
public struct ChatDraftFile: Identifiable, Equatable, Sendable {
    public let id = UUID()
    /// The file that the runtime reads when the message goes.
    public let url: URL
    public let bytes: Int
    /// The app copied the file for the message, so the copy goes once the draft no longer holds it.
    let copied: Bool

    public var name: String {
        url.lastPathComponent
    }

    public static func == (left: Self, right: Self) -> Bool {
        left.id == right.id
    }

    /// The file at `url`, or the file that it links to, or `nil` when this device cannot read it.
    @concurrent
    static func read(_ url: URL, copied: Bool) async -> ChatDraftFile? {
        let values = try? url.resolvingSymlinksInPath().resourceValues(forKeys: [.isRegularFileKey, .isReadableKey, .fileSizeKey])
        guard values?.isRegularFile == true, values?.isReadable == true, let bytes = values?.fileSize else { return nil }
        return ChatDraftFile(url: url, bytes: bytes, copied: copied)
    }

    static func discard(_ files: [ChatDraftFile]) {
        FileCopy.remove(files.filter(\.copied).map(\.url))
    }
}
