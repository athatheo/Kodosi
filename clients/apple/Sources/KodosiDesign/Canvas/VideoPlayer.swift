import CoreMedia
import CoreVideo
import KodosiBridge
import Metal
import QuartzCore
import Synchronization
import VideoToolbox

final class VideoPlayer: VideoDisplay, @unchecked Sendable {
    let layer: CAMetalLayer
    private let decoder = Mutex(VideoDecoder())
    private let pictures = Mutex(Pictures())
    private let drawing = DispatchQueue(label: "com.kodosi.video", qos: .userInteractive)

    init(layer: CAMetalLayer) {
        self.layer = layer
        layer.device = VideoGPU.device
        layer.pixelFormat = .bgra8Unorm
        layer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
        layer.framebufferOnly = true
        layer.isOpaque = false
        #if os(macOS)
            layer.displaySyncEnabled = false
        #endif
    }

    func enqueue(_ sample: VideoSample) -> Bool {
        let buffer = SampleBuffer(buffer: sample.buffer)
        guard let decoded = decoder.withLock({ $0.decode(buffer.buffer) }) else { return false }
        pictures.withLock { $0.newest = Picture(buffer: decoded.buffer, region: sample.region) }
        redraw()
        return true
    }

    func stop() {
        decoder.withLock { $0.stop() }
        pictures.withLock { $0.newest = nil }
        VideoGPU.shared?.flush()
    }

    func seed(_ still: VideoStill?) {
        guard let still else { return }
        let seeded = pictures.withLock { pictures in
            guard pictures.newest == nil, pictures.shown == nil else { return false }
            pictures.shown = Picture(buffer: still.picture, region: still.region)
            return true
        }
        if seeded {
            redraw()
        }
    }

    func still() -> VideoStill? {
        guard let picture = pictures.withLock({ $0.newest ?? $0.shown }), let copy = Self.copy(picture.buffer) else { return nil }
        return VideoStill(picture: copy, region: picture.region)
    }

    func rest(_ resting: Bool) {
        let changed = pictures.withLock { pictures in
            defer { pictures.resting = resting }
            return pictures.resting != resting
        }
        if changed {
            redraw()
        }
    }

    func place(_ placement: VideoPlacement?) {
        let moved = pictures.withLock { pictures in
            defer { pictures.placement = placement }
            return pictures.placement != placement
        }
        if moved {
            redraw()
        }
    }

    func resize(to size: CGSize, scale: CGFloat) {
        let pixels = CGSize(width: (size.width * scale).rounded(), height: (size.height * scale).rounded())
        guard pixels.width > 0, pixels.height > 0, pixels != layer.drawableSize else { return }
        layer.contentsScale = scale
        layer.drawableSize = pixels
        redraw()
    }

    private func redraw() {
        let waiting = pictures.withLock { pictures in
            defer { pictures.drawing = true }
            return pictures.drawing
        }
        guard !waiting else { return }
        drawing.async { [self] in
            let (picture, placement, resting) = pictures.withLock { ($0.take(), $0.placement, $0.resting) }
            guard let picture, let gpu = VideoGPU.shared else { return }
            gpu.draw(picture, placement, resting: resting, on: layer)
        }
    }

    private static func copy(_ picture: CVPixelBuffer) -> CVPixelBuffer? {
        let attributes: [CFString: Any] = [
            kCVPixelBufferMetalCompatibilityKey: true,
            kCVPixelBufferIOSurfacePropertiesKey: [CFString: Any](),
        ]
        var created: CVPixelBuffer?
        guard CVPixelBufferCreate(nil, CVPixelBufferGetWidth(picture), CVPixelBufferGetHeight(picture),
                                  CVPixelBufferGetPixelFormatType(picture), attributes as CFDictionary, &created) == kCVReturnSuccess,
            let copy = created
        else { return nil }
        CVPixelBufferLockBaseAddress(picture, .readOnly)
        CVPixelBufferLockBaseAddress(copy, [])
        defer {
            CVPixelBufferUnlockBaseAddress(copy, [])
            CVPixelBufferUnlockBaseAddress(picture, .readOnly)
        }
        for plane in 0 ..< CVPixelBufferGetPlaneCount(picture) {
            guard let from = CVPixelBufferGetBaseAddressOfPlane(picture, plane), let to = CVPixelBufferGetBaseAddressOfPlane(copy, plane)
            else { return nil }
            let fromRow = CVPixelBufferGetBytesPerRowOfPlane(picture, plane)
            let toRow = CVPixelBufferGetBytesPerRowOfPlane(copy, plane)
            for row in 0 ..< CVPixelBufferGetHeightOfPlane(picture, plane) {
                memcpy(to + row * toRow, from + row * fromRow, min(fromRow, toRow))
            }
        }
        return copy
    }
}

private struct Pictures {
    var newest: Picture?
    var shown: Picture?
    var placement: VideoPlacement?
    var resting = false
    var drawing = false

    mutating func take() -> Picture? {
        drawing = false
        if let newest {
            shown = newest
            self.newest = nil
        }
        return shown
    }
}

private struct Picture: @unchecked Sendable {
    let buffer: CVPixelBuffer
    let region: CGRect?
}

private struct SampleBuffer: @unchecked Sendable {
    let buffer: CMSampleBuffer
}

private struct VideoDecoder: ~Copyable {
    private var session: VTDecompressionSession?
    private var format: CMFormatDescription?
    private let decoded = Decoded()

    mutating func decode(_ sample: CMSampleBuffer) -> Picture? {
        guard let format = CMSampleBufferGetFormatDescription(sample) else { return nil }
        if !(self.format.map { CMFormatDescriptionEqual(format, otherFormatDescription: $0) } ?? false) {
            start(format)
        }
        guard let session else { return nil }
        // With both asynchronous decoding and temporal processing disabled,
        // VideoToolbox finishes the callback before returning. The runtime
        // needs the actual result to acknowledge or recover this frame.
        let status = VTDecompressionSessionDecodeFrame(
            session, sampleBuffer: sample, flags: [], infoFlagsOut: nil,
        ) { [decoded] status, _, image, _, _ in
            if status == noErr, let image {
                decoded.picture.withLock { $0 = Picture(buffer: image, region: nil) }
            }
        }
        guard status == noErr else {
            stop()
            return nil
        }
        let result = decoded.picture.withLock { picture in
            defer { picture = nil }
            return picture
        }
        if result == nil {
            stop()
        }
        return result
    }

    private mutating func start(_ format: CMFormatDescription) {
        stop()
        let pictures: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            kCVPixelBufferMetalCompatibilityKey: true,
            kCVPixelBufferIOSurfacePropertiesKey: [CFString: Any](),
        ]
        var created: VTDecompressionSession?
        VTDecompressionSessionCreate(
            allocator: nil, formatDescription: format, decoderSpecification: nil,
            imageBufferAttributes: pictures as CFDictionary, outputCallback: nil, decompressionSessionOut: &created,
        )
        guard let created else { return }
        VTSessionSetProperty(created, key: kVTDecompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        session = created
        self.format = format
    }

    mutating func stop() {
        if let session {
            VTDecompressionSessionInvalidate(session)
        }
        session = nil
        format = nil
    }

    deinit {
        if let session {
            VTDecompressionSessionInvalidate(session)
        }
    }
}

private final class Decoded: Sendable {
    let picture = Mutex<Picture?>(nil)
}

private final class VideoGPU: @unchecked Sendable {
    static let device = MTLCreateSystemDefaultDevice()
    static let shared = device.flatMap(VideoGPU.init)

    private static let shader = """
    #include <metal_stdlib>
    using namespace metal;

    struct Corner {
        float4 position [[position]];
        float2 at;
    };

    // `rect` is the picture's left, top, right and bottom in clip space, which may reach past the
    // drawable while a view is zoomed.
    vertex Corner place(uint corner [[vertex_id]], constant float4 &rect [[buffer(0)]]) {
        float2 at = float2(corner & 1, corner >> 1);
        return { float4(mix(rect.x, rect.z, at.x), mix(rect.y, rect.w, at.y), 0, 1), at };
    }

    // BT.709 limited range, as every Kodosi encoder writes it. `look` is the brightness and the
    // saturation, which dim a picture that rests.
    fragment float4 colour(Corner in [[stage_in]],
                           texture2d<float> luma [[texture(0)]],
                           texture2d<float> chroma [[texture(1)]],
                           constant float2 &look [[buffer(0)]]) {
        constexpr sampler smooth(filter::linear);
        float y = (luma.sample(smooth, in.at).r - 16.0 / 255.0) * (255.0 / 219.0);
        float2 c = (chroma.sample(smooth, in.at).rg - 128.0 / 255.0) * (255.0 / 224.0);
        float3 rgb = float3(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y, y + 1.8556 * c.x);
        float grey = dot(rgb, float3(0.2126, 0.7152, 0.0722));
        return float4(mix(float3(grey), rgb, look.y) * look.x, 1);
    }
    """

    private let queue: any MTLCommandQueue
    private let pipeline: any MTLRenderPipelineState
    private let textures: Mutex<TextureCache>

    private init?(device: any MTLDevice) {
        guard let queue = device.makeCommandQueue(), let library = try? device.makeLibrary(source: Self.shader, options: nil)
        else { return nil }
        let description = MTLRenderPipelineDescriptor()
        description.vertexFunction = library.makeFunction(name: "place")
        description.fragmentFunction = library.makeFunction(name: "colour")
        description.colorAttachments[0].pixelFormat = .bgra8Unorm
        var textures: CVMetalTextureCache?
        CVMetalTextureCacheCreate(nil, nil, device, nil, &textures)
        guard let pipeline = try? device.makeRenderPipelineState(descriptor: description), let textures else {
            return nil
        }
        self.queue = queue
        self.pipeline = pipeline
        self.textures = Mutex(TextureCache(cache: textures))
    }

    private static let resting = SIMD2<Float>(0.5, 0.55)

    func draw(_ picture: Picture, _ placement: VideoPlacement?, resting: Bool, on layer: CAMetalLayer) {
        let planes: (PlaneTexture, PlaneTexture)? = textures.withLock { cache in
            guard let luma = Self.texture(picture.buffer, in: cache.cache, plane: 0, format: .r8Unorm),
                  let chroma = Self.texture(picture.buffer, in: cache.cache, plane: 1, format: .rg8Unorm)
            else { return nil }
            return (luma, chroma)
        }
        guard let (luma, chroma) = planes,
              let drawable = layer.nextDrawable(), let commands = queue.makeCommandBuffer()
        else { return }
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = drawable.texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        pass.colorAttachments[0].storeAction = .store
        guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return }
        let target = CGSize(width: drawable.texture.width, height: drawable.texture.height)
        let rect = Self.rect(of: picture, placement, in: target)
        var corners = SIMD4<Float>(Float(rect.minX / target.width * 2 - 1), Float(1 - rect.minY / target.height * 2),
                                   Float(rect.maxX / target.width * 2 - 1), Float(1 - rect.maxY / target.height * 2))
        encoder.setVertexBytes(&corners, length: MemoryLayout<SIMD4<Float>>.stride, index: 0)
        encoder.setRenderPipelineState(pipeline)
        encoder.setFragmentTexture(CVMetalTextureGetTexture(luma.texture), index: 0)
        encoder.setFragmentTexture(CVMetalTextureGetTexture(chroma.texture), index: 1)
        var look = resting ? Self.resting : SIMD2<Float>(1, 1)
        encoder.setFragmentBytes(&look, length: MemoryLayout<SIMD2<Float>>.stride, index: 0)
        encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        encoder.endEncoding()
        commands.present(drawable)
        // The GPU reads `luma` and `chroma` until the command buffer completes.
        commands.addCompletedHandler { _ in withExtendedLifetime((luma, chroma)) {} }
        commands.commit()
        flush()
    }

    func flush() {
        textures.withLock { CVMetalTextureCacheFlush($0.cache, 0) }
    }

    private static func rect(of picture: Picture, _ placement: VideoPlacement?, in target: CGSize) -> CGRect {
        if let placement {
            return placement.viewRect(picture.region ?? CGRect(origin: .zero, size: placement.source), in: target)
        }
        let size = CGSize(width: CVPixelBufferGetWidth(picture.buffer), height: CVPixelBufferGetHeight(picture.buffer))
        let fit = min(target.width / size.width, target.height / size.height)
        return CGRect(x: (target.width - size.width * fit) / 2, y: (target.height - size.height * fit) / 2,
                      width: size.width * fit, height: size.height * fit)
    }

    private static func texture(_ picture: CVPixelBuffer, in cache: CVMetalTextureCache, plane: Int, format: MTLPixelFormat) -> PlaneTexture? {
        var texture: CVMetalTexture?
        CVMetalTextureCacheCreateTextureFromImage(
            nil, cache, picture, nil, format,
            CVPixelBufferGetWidthOfPlane(picture, plane), CVPixelBufferGetHeightOfPlane(picture, plane), plane, &texture,
        )
        return texture.map(PlaneTexture.init)
    }
}

private struct TextureCache: ~Copyable {
    let cache: CVMetalTextureCache
}

private struct PlaneTexture: @unchecked Sendable {
    let texture: CVMetalTexture
}
