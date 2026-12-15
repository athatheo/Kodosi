import Foundation
import KodosiKit
import Observation

@MainActor
@Observable
public final class DraftAttachments {
    public static let mostFiles = Int(KODOSI_MESSAGE_MAX_FILES)
    public static let mostBytes = Int(KODOSI_MESSAGE_MAX_BYTES)

    public enum Refusal: Equatable, Sendable {
        case unreadable, full, said(String)
    }

    public private(set) var pictures: [ChatDraftPicture] = []
    public private(set) var files: [ChatDraftFile] = []
    public private(set) var preparing = 0
    public internal(set) var refusal: Refusal?
    @ObservationIgnored private var readying: Task<Void, Never>?
    @ObservationIgnored private var discarded = false

    public init() {}

    public var room: Int {
        Self.mostFiles - pictures.count - files.count - preparing
    }

    public var isEmpty: Bool {
        pictures.isEmpty && files.isEmpty && preparing == 0
    }

    private var remainingBytes: Int {
        Self.mostBytes - pictures.reduce(0) { $0 + $1.data.count } - files.reduce(0) { $0 + $1.bytes }
    }

    public func add(_ picture: ChatDraftPicture) -> Bool {
        guard !discarded, room > 0, picture.data.count <= remainingBytes else { return false }
        pictures.append(picture)
        return true
    }

    public func attach(_ load: @escaping () async throws -> Data?) {
        prepare {
            let data = try? await load()
            return { await ChatDraftPicture.ready(data).map(Attached.picture) ?? .refused(.unreadable) }
        }
    }

    public func attach(file load: @escaping () async throws -> URL, copied: Bool) {
        prepare {
            let file: URL
            do {
                file = try await load()
            } catch {
                let words = error.localizedDescription
                return { .refused(.said(words)) }
            }
            return {
                if let picture = await ChatDraftPicture.ready(file: file) {
                    if copied {
                        FileCopy.remove([file])
                    }
                    return .picture(picture)
                }
                if let ready = await ChatDraftFile.read(file, copied: copied) {
                    return .file(ready)
                }
                if copied {
                    FileCopy.remove([file])
                }
                return .refused(.said(String(localized: "Kodosi cannot read this file.", bundle: .module)))
            }
        }
    }

    public func prepared() async {
        await readying?.value
    }

    private enum Attached {
        case picture(ChatDraftPicture), file(ChatDraftFile), refused(Refusal)
    }

    private func prepare(_ load: @escaping () async -> () async -> Attached) {
        guard !discarded else { return }
        guard room > 0 else {
            refusal = .full
            return
        }
        preparing += 1
        refusal = nil
        let earlier = readying
        readying = Task {
            let ready = await load()
            await earlier?.value
            let attached = await ready()
            guard !discarded else {
                if case let .file(file) = attached {
                    ChatDraftFile.discard([file])
                }
                return
            }
            preparing -= 1
            switch attached {
            case let .picture(picture):
                if !add(picture) { refusal = .full }
            case let .file(file) where file.bytes <= remainingBytes:
                files.append(file)
            case let .file(file):
                ChatDraftFile.discard([file])
                refusal = .full
            case let .refused(why): refusal = why
            }
        }
    }

    public func remove(_ picture: ChatDraftPicture) {
        pictures.removeAll { $0 == picture }
        refusal = nil
    }

    public func remove(_ file: ChatDraftFile) {
        files.removeAll { $0 == file }
        ChatDraftFile.discard([file])
        refusal = nil
    }

    func sent(_ pictures: [ChatDraftPicture], _ files: [ChatDraftFile]) {
        self.pictures.removeAll(where: pictures.contains)
        self.files.removeAll(where: files.contains)
        ChatDraftFile.discard(files)
    }

    func discard() {
        discarded = true
        preparing = 0
        readying = nil
        refusal = nil
        sent(pictures, files)
    }
}
