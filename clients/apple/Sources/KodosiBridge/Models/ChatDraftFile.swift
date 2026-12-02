import Foundation

public struct ChatDraftFile: Identifiable, Equatable, Sendable {
    public let id = UUID()
    public let url: URL
    public let bytes: Int
    let copied: Bool

    public var name: String {
        url.lastPathComponent
    }

    public static func == (left: Self, right: Self) -> Bool {
        left.id == right.id
    }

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
