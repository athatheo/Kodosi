import CoreGraphics
import Foundation
import ImageIO

/// Fetches the pictures of a chat for its views: one request for a picture however many views wait
/// for it, a few requests at once, and none for a picture that no view waits for anymore. Pictures
/// stay decoded in memory a while for all chats, since a picture's name never names another one.
@MainActor
final class ChatPictureLoads {
    struct Key: Hashable {
        let name: String
        let small: Bool
    }

    private final class Load {
        let fetch: @MainActor () async -> CGImage?
        var waiters: [Int: CheckedContinuation<CGImage?, Never>] = [:]
        var task: Task<Void, Never>?

        init(fetch: @escaping @MainActor () async -> CGImage?) {
            self.fetch = fetch
        }
    }

    /// The longer side of a small copy, which the runtime makes no larger, and of a whole picture as
    /// this device shows it.
    static let smallSide = 640
    static let wholeSide = 4096
    /// So that pictures never crowd out the other requests of the app to the runtime.
    private static let mostAtOnce = 4
    private static let smallMemory = memory(megabytes: 48)
    private static let wholeMemory = memory(megabytes: 128, count: 3)

    private var loads: [Key: Load] = [:]
    private var queue: [Key] = []
    private var running = 0
    private var lastWaiter = 0

    /// The picture when this device has it decoded already.
    static func kept(_ key: Key) -> CGImage? {
        (key.small ? smallMemory : wholeMemory).object(forKey: key.name as NSString)
    }

    /// The picture, which `fetch` gets unless another view already waits for it. `nil` when it does
    /// not come, or once the caller stops waiting.
    func image(_ key: Key, fetch: @escaping @MainActor () async -> CGImage?) async -> CGImage? {
        if let image = Self.kept(key) {
            return image
        }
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

    /// The picture in `file` upright, with at most `side` pixels on its longer side, decoded off the
    /// main thread so that it draws at once.
    @concurrent
    nonisolated static func decode(_ file: URL, side: Int) async -> CGImage? {
        guard let source = CGImageSourceCreateWithURL(file as CFURL, [kCGImageSourceShouldCache: false] as CFDictionary)
        else { return nil }
        return AgentPicture.upright(source, side: side)
    }

    private func wait(_ waiter: Int, for key: Key, _ continuation: CheckedContinuation<CGImage?, Never>,
                      fetch: @escaping @MainActor () async -> CGImage?)
    {
        guard !Task.isCancelled else {
            continuation.resume(returning: nil)
            return
        }
        let load = loads[key] ?? queued(key, fetch: fetch)
        load.waiters[waiter] = continuation
        start()
    }

    private func queued(_ key: Key, fetch: @escaping @MainActor () async -> CGImage?) -> Load {
        let load = Load(fetch: fetch)
        loads[key] = load
        queue.append(key)
        return load
    }

    private func leave(_ waiter: Int, from key: Key) {
        guard let load = loads[key], let continuation = load.waiters.removeValue(forKey: waiter) else { return }
        continuation.resume(returning: nil)
        guard load.waiters.isEmpty else { return }
        loads[key] = nil
        queue.removeAll { $0 == key }
        load.task?.cancel()
    }

    private func start() {
        while running < Self.mostAtOnce, !queue.isEmpty {
            let key = queue.removeFirst()
            guard let load = loads[key], load.task == nil else { continue }
            if let image = Self.kept(key) {
                finish(load, of: key, with: image)
                continue
            }
            running += 1
            load.task = Task {
                let image = await load.fetch()
                running -= 1
                if let image {
                    Self.keep(image, as: key)
                }
                finish(load, of: key, with: image)
                start()
            }
        }
    }

    private func finish(_ load: Load, of key: Key, with image: CGImage?) {
        guard loads[key] === load else { return }
        loads[key] = nil
        let waiters = load.waiters.values
        load.waiters = [:]
        for continuation in waiters {
            continuation.resume(returning: image)
        }
    }

    private static func keep(_ image: CGImage, as key: Key) {
        (key.small ? smallMemory : wholeMemory).setObject(image, forKey: key.name as NSString, cost: image.bytesPerRow * image.height)
    }

    private static func memory(megabytes: Int, count: Int = 0) -> NSCache<NSString, CGImage> {
        let memory = NSCache<NSString, CGImage>()
        memory.totalCostLimit = megabytes << 20
        memory.countLimit = count
        return memory
    }
}
