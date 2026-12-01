import CoreGraphics
import Foundation
import ImageIO

/// Fetches the files of a chat's pictures for its views: one request for a file however many views
/// wait for it, a few requests at once, and none for a picture that no view waits for anymore.
/// Decoded pictures stay in memory a while for all chats, since a picture's name never names another
/// one.
@MainActor
final class ChatPictureLoads {
    struct Key: Hashable {
        let name: String
        let small: Bool
    }

    /// A picture decoded from its file, and whether its file holds no more of it for this device.
    final class Decoded: Sendable {
        let image: CGImage
        let full: Bool

        init(image: CGImage, full: Bool) {
            self.image = image
            self.full = full
        }

        /// Whether the picture fills `pixels` without growing, or is all that this device decodes of
        /// it for `nil`.
        func fills(_ pixels: CGSize?) -> Bool {
            if full {
                return true
            }
            guard let pixels else { return false }
            return CGFloat(image.width) + 1 >= pixels.width && CGFloat(image.height) + 1 >= pixels.height
        }
    }

    private final class Request {
        let fetch: @MainActor () async -> URL?
        var waiters: [Int: CheckedContinuation<URL?, Never>] = [:]
        var task: Task<Void, Never>?

        init(fetch: @escaping @MainActor () async -> URL?) {
            self.fetch = fetch
        }
    }

    /// The longest side of a picture as this device decodes it, so that a huge one never takes much
    /// memory.
    private nonisolated static let mostSide = 4096
    /// So that pictures never crowd out the other requests of the app to the runtime.
    private static let mostAtOnce = 4
    private static let smallMemory = memory(megabytes: 48)
    private static let wholeMemory = memory(megabytes: 128, count: 3)

    private var requests: [Key: Request] = [:]
    private var queue: [Key] = []
    private var running = 0
    private var lastWaiter = 0

    /// The picture as this device keeps it decoded, at the largest size that a view wanted.
    static func kept(_ key: Key) -> Decoded? {
        (key.small ? smallMemory : wholeMemory).object(forKey: key.name as NSString)
    }

    static func keep(_ decoded: Decoded, as key: Key) {
        let memory = key.small ? smallMemory : wholeMemory
        if let kept = memory.object(forKey: key.name as NSString), kept.image.width * kept.image.height >= decoded.image.width * decoded.image.height {
            return
        }
        memory.setObject(decoded, forKey: key.name as NSString, cost: decoded.image.bytesPerRow * decoded.image.height)
    }

    /// The file of the picture on this device, which `fetch` asks the runtime for unless another
    /// view waits for it already. `nil` when it does not come, or once the caller stops waiting.
    func file(_ key: Key, fetch: @escaping @MainActor () async -> URL?) async -> URL? {
        lastWaiter += 1
        let waiter = lastWaiter
        return await withTaskCancellationHandler {
            await withCheckedContinuation { continuation in
                wait(waiter, for: key, continuation, fetch: fetch)
            }
        } onCancel: {
            Task { @MainActor in self.leave(waiter, from: key) }
        }
    }

    /// The picture in `file` upright and decoded off the main thread, just large enough to fill
    /// `pixels` without growing, or all of it for `nil`, so that it draws at once.
    @concurrent
    nonisolated static func decode(_ file: URL, filling pixels: CGSize?) async -> Decoded? {
        guard let source = CGImageSourceCreateWithURL(file as CFURL, [kCGImageSourceShouldCache: false] as CFDictionary),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int, let height = properties[kCGImagePropertyPixelHeight] as? Int,
              width > 0, height > 0
        else { return nil }
        let longest = max(width, height)
        let most = min(longest, mostSide)
        var side = most
        if let pixels {
            // Orientations 5 to 8 turn a picture on its side.
            let turned = (properties[kCGImagePropertyOrientation] as? Int ?? 1) > 4
            let upright = turned ? CGSize(width: height, height: width) : CGSize(width: width, height: height)
            let fill = max(pixels.width / upright.width, pixels.height / upright.height)
            side = min(most, max(1, Int((fill * CGFloat(longest)).rounded(.up))))
        }
        guard let image = AgentPicture.upright(source, side: side) else { return nil }
        return Decoded(image: image, full: side == most)
    }

    private func wait(_ waiter: Int, for key: Key, _ continuation: CheckedContinuation<URL?, Never>,
                      fetch: @escaping @MainActor () async -> URL?)
    {
        guard !Task.isCancelled else {
            continuation.resume(returning: nil)
            return
        }
        let request = requests[key] ?? queued(key, fetch: fetch)
        request.waiters[waiter] = continuation
        start()
    }

    /// A whole picture, which a person opened, goes before the small copies that wait.
    private func queued(_ key: Key, fetch: @escaping @MainActor () async -> URL?) -> Request {
        let request = Request(fetch: fetch)
        requests[key] = request
        queue.insert(key, at: key.small ? queue.endIndex : queue.startIndex)
        return request
    }

    private func leave(_ waiter: Int, from key: Key) {
        guard let request = requests[key], let continuation = request.waiters.removeValue(forKey: waiter) else { return }
        continuation.resume(returning: nil)
        guard request.waiters.isEmpty else { return }
        requests[key] = nil
        queue.removeAll { $0 == key }
        request.task?.cancel()
    }

    private func start() {
        while running < Self.mostAtOnce, !queue.isEmpty {
            let key = queue.removeFirst()
            guard let request = requests[key], request.task == nil else { continue }
            running += 1
            request.task = Task {
                let file = await request.fetch()
                running -= 1
                finish(request, of: key, with: file)
                start()
            }
        }
    }

    private func finish(_ request: Request, of key: Key, with file: URL?) {
        guard requests[key] === request else { return }
        requests[key] = nil
        let waiters = request.waiters.values
        request.waiters = [:]
        for continuation in waiters {
            continuation.resume(returning: file)
        }
    }

    private static func memory(megabytes: Int, count: Int = 0) -> NSCache<NSString, Decoded> {
        let memory = NSCache<NSString, Decoded>()
        memory.totalCostLimit = megabytes << 20
        memory.countLimit = count
        return memory
    }
}
