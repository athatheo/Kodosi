import CoreGraphics
import Foundation
import ImageIO
import Metal

/// The runtime delivers a Selkies reset or clear immediately before its video
/// frame. Commit it only on a successful decode, even if drawing skips a frame.
struct VideoDetail {
    struct Batch {
        var reset = false
        var changes: [Change] = []
    }

    struct Change {
        let x: Int
        let y: Int
        let width: Int
        let height: Int
        let png: Data?
        var clips: [MTLRegion] = []
    }

    private var incoming: Data?
    private var current: Data?
    private var batch = Batch()
    private var waiting = 0

    mutating func receive(_ update: Data) -> Bool {
        guard update.count >= 10, update.first == 8 else { return false }
        if update[1] == 1 || update[1] == 2 {
            incoming = update
            return false
        }
        guard let current, current[6 ..< 10] == update[6 ..< 10],
              batch.changes.count < 256, waiting + update.count <= 4 * 1024 * 1024 else { return false }
        let start: Int
        switch update[1] {
        case 0:
            start = 18
        case 3:
            guard update.count > 20, Self.number(update, 18) > 0 else { return false }
            start = 20 + Self.number(update, 18) * 8
        default:
            return false
        }
        guard start < update.count,
              var tile = Self.rectangle(update, at: 10, png: update.subdata(in: start ..< update.count)),
              tile.width * tile.height <= 65536 else { return false }
        for offset in stride(from: 20, to: start, by: 8) {
            guard let part = Self.rectangle(update, at: offset, png: nil),
                  part.x + part.width <= tile.width, part.y + part.height <= tile.height else { return false }
            tile.clips.append(MTLRegionMake2D(part.x, part.y, part.width, part.height))
        }
        batch.changes.append(tile)
        waiting += update.count
        return true
    }

    mutating func decoded(width: Int, height: Int) {
        defer { incoming = nil }
        guard let packet = incoming, Self.number(packet, 6) == width, Self.number(packet, 8) == height,
              width > 0, height > 0, width * height <= 4096 * 2304
        else {
            stop()
            return
        }
        let resized = current?[6 ..< 10] != packet[6 ..< 10]
        current = packet
        guard !resized, packet[1] == 1, (packet.count - 10).isMultiple(of: 8) else {
            clear()
            return
        }
        var area = 0
        for offset in stride(from: 10, to: packet.count, by: 8) {
            guard batch.changes.count < 512, let rect = Self.rectangle(packet, at: offset, png: nil) else {
                clear()
                return
            }
            area += rect.width * rect.height
            if area >= width * height {
                clear()
                return
            }
            batch.changes.append(rect)
        }
    }

    mutating func take() -> Batch {
        defer {
            batch = Batch()
            waiting = 0
        }
        return batch
    }

    mutating func stop() {
        incoming = nil
        current = nil
        clear()
    }

    private mutating func clear() {
        batch = Batch(reset: true)
        waiting = 0
    }

    private static func number(_ data: Data, _ index: Int) -> Int {
        Int(data[index]) << 8 | Int(data[index + 1])
    }

    private static func rectangle(_ data: Data, at offset: Int, png: Data?) -> Change? {
        let x = number(data, offset)
        let y = number(data, offset + 2)
        let width = number(data, offset + 4)
        let height = number(data, offset + 6)
        guard width > 0, height > 0, x + width <= number(data, 6), y + height <= number(data, 8) else { return nil }
        return Change(x: x, y: y, width: width, height: height, png: png)
    }
}

/// Only the player's drawing queue owns this texture. The blits and the video
/// draw use the same command buffer, never a writable decoder reference frame.
final class VideoDetailTexture {
    typealias Texture = any MTLTexture
    private typealias Buffer = any MTLBuffer
    private var texture: Texture?
    private var transparent: Buffer?

    func stop() {
        texture = nil
        transparent = nil
    }

    func apply(_ batch: VideoDetail.Batch, size: CGSize, commands: any MTLCommandBuffer) -> Texture? {
        if batch.reset || texture?.width != Int(size.width) || texture?.height != Int(size.height) {
            texture = nil
        }
        guard !batch.changes.isEmpty else { return texture }
        if texture == nil {
            guard batch.changes.contains(where: { $0.png != nil }) else { return nil }
            let description = MTLTextureDescriptor.texture2DDescriptor(
                pixelFormat: .bgra8Unorm, width: Int(size.width), height: Int(size.height), mipmapped: false,
            )
            description.storageMode = .private
            description.usage = [.renderTarget, .shaderRead]
            guard let fresh = commands.device.makeTexture(descriptor: description) else { return nil }
            let pass = MTLRenderPassDescriptor()
            pass.colorAttachments[0].texture = fresh
            pass.colorAttachments[0].loadAction = .clear
            pass.colorAttachments[0].storeAction = .store
            pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
            guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return nil }
            encoder.endEncoding()
            texture = fresh
        }
        guard let texture, let blit = commands.makeBlitCommandEncoder() else {
            texture = nil
            return nil
        }
        defer { blit.endEncoding() }
        for change in batch.changes {
            guard write(change, to: texture, with: blit) else {
                self.texture = nil
                return nil
            }
        }
        return texture
    }

    private func write(_ change: VideoDetail.Change, to texture: Texture, with blit: any MTLBlitCommandEncoder) -> Bool {
        let device = texture.device
        let stride = (change.width * 4 + 255) & ~255
        let buffer: Buffer
        if let png = change.png {
            guard let source = CGImageSourceCreateWithData(png as CFData, nil),
                  let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
                  image.width == change.width, image.height == change.height,
                  let staging = device.makeBuffer(length: stride * change.height, options: .storageModeShared),
                  let space = CGColorSpace(name: CGColorSpace.sRGB),
                  let context = CGContext(
                      data: staging.contents(), width: change.width, height: change.height, bitsPerComponent: 8,
                      bytesPerRow: stride, space: space,
                      bitmapInfo: CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue,
                  ) else { return false }
            context.draw(image, in: CGRect(x: 0, y: 0, width: change.width, height: change.height))
            buffer = staging
        } else {
            if transparent == nil {
                let empty = device.makeBuffer(length: 256 * 1024, options: .storageModeShared)
                if let empty { memset(empty.contents(), 0, empty.length) }
                transparent = empty
            }
            guard let transparent else { return false }
            buffer = transparent
        }
        if !change.clips.isEmpty {
            for part in change.clips {
                blit.copy(
                    from: buffer, sourceOffset: part.origin.y * stride + part.origin.x * 4, sourceBytesPerRow: stride,
                    sourceBytesPerImage: 0, sourceSize: part.size, to: texture, destinationSlice: 0, destinationLevel: 0,
                    destinationOrigin: MTLOrigin(x: change.x + part.origin.x, y: change.y + part.origin.y, z: 0),
                )
            }
            return true
        }
        var row = 0
        while row < change.height {
            let rows = min(buffer.length / stride, change.height - row)
            blit.copy(
                from: buffer, sourceOffset: 0, sourceBytesPerRow: stride, sourceBytesPerImage: stride * rows,
                sourceSize: MTLSize(width: change.width, height: rows, depth: 1),
                to: texture, destinationSlice: 0, destinationLevel: 0,
                destinationOrigin: MTLOrigin(x: change.x, y: change.y + row, z: 0),
            )
            row += rows
        }
        return true
    }
}
