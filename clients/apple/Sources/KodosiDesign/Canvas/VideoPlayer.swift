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
    private let pictures = Mutex(VideoPictures())
    private let drawing = DispatchQueue(label: "com.kodosi.video", qos: .userInteractive, autoreleaseFrequency: .workItem)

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
        // Build the shared pipeline while the first frame arrives and decodes.
        // On this queue the first draw then picks up the most recent picture.
        drawing.async { _ = VideoGPU.shared }
    }

    func enqueue(_ sample: VideoSample) -> Bool {
        let buffer = SampleBuffer(buffer: sample.buffer)
        guard let decoded = decoder.withLock({ $0.decode(buffer.buffer) }) else { return false }
        pictures.withLock { $0.newest = VideoStill(buffer: decoded, region: sample.region) }
        redraw()
        return true
    }

    func stop() {
        decoder.withLock { $0.stop() }
        pictures.withLock { $0.stop() }
    }

    func seed(_ still: VideoStill?) {
        guard let still else { return }
        let seeded = pictures.withLock { pictures in
            guard pictures.newest == nil, pictures.shown == nil else { return false }
            pictures.shown = still
            return true
        }
        if seeded {
            redraw()
        }
    }

    func still() -> VideoStill? {
        // Keep one read-only frame across a switch. The canvas releases it
        // on the next live frame or under memory pressure.
        pictures.withLock { $0.newest ?? $0.shown }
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
        guard pixels.width > 0, pixels.height > 0 else { return }
        if scale != layer.contentsScale { layer.contentsScale = scale }
        if pixels != layer.drawableSize { layer.drawableSize = pixels }
        let accepted = layer.drawableSize
        let changed = pictures.withLock { pictures in
            defer { pictures.size = accepted }
            return pictures.size != accepted
        }
        guard changed else { return }
        redraw()
    }

    private func redraw() {
        guard pictures.withLock({ $0.request() }) else { return }
        drawing.async { [self] in draw() }
    }

    private func draw() {
        // Loading the pipeline or waiting for a drawable can take a frame.
        // Keep accepting newer pictures and placement changes in the meantime.
        var resized = false
        if let gpu = VideoGPU.shared, let drawable = layer.nextDrawable() {
            let target = CGSize(width: drawable.texture.width, height: drawable.texture.height)
            let (picture, placement, resting) = pictures.withLock {
                resized = $0.size != target
                return ($0.take(for: target), $0.placement, $0.resting)
            }
            if let picture {
                gpu.draw(picture, placement, resting: resting, on: drawable)
                return
            }
        }
        if let attempt = pictures.withLock({ $0.missed() }) {
            drawing.asyncAfter(deadline: .now() + .milliseconds(resized ? 0 : 16)) { [weak self] in
                guard let self, pictures.withLock({ $0.retry(attempt) }) else { return }
                draw()
            }
        }
    }
}

struct VideoPictures {
    private enum Draw: Equatable { case idle, requested, waiting(UInt64), retrying }

    var newest: VideoStill?
    var shown: VideoStill?
    var size: CGSize?
    var placement: VideoPlacement?
    var resting = false
    private var draw = Draw.idle

    private var attempt: UInt64 = 0

    mutating func stop() {
        newest = nil
        draw = .idle
    }

    mutating func request() -> Bool {
        guard size != nil, newest != nil || shown != nil else { return false }
        defer { draw = .requested }
        return draw != .requested && draw != .retrying
    }

    /// Only a static page has to wait for a missing drawable. New content
    /// or a resize can start immediately and invalidate the delayed attempt.
    mutating func missed() -> UInt64? {
        guard draw == .requested else {
            draw = .idle
            return nil
        }
        attempt &+= 1
        draw = .waiting(attempt)
        return attempt
    }

    mutating func retry(_ attempt: UInt64) -> Bool {
        guard draw == .waiting(attempt) else { return false }
        draw = .retrying
        return true
    }

    mutating func take(for target: CGSize) -> VideoStill? {
        // A resize during nextDrawable can leave us with the previous size.
        guard draw != .idle, size == target, let picture = newest ?? shown else { return nil }
        draw = .idle
        newest = nil
        shown = picture
        return picture
    }
}

private struct SampleBuffer: @unchecked Sendable {
    let buffer: CMSampleBuffer
}

private struct VideoDecoder: ~Copyable {
    private var session: VTDecompressionSession?
    private var format: CMFormatDescription?
    private let decoded = Decoded()

    mutating func decode(_ sample: CMSampleBuffer) -> CVReadOnlyPixelBuffer? {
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
                // VideoToolbox can still read this output as a reference frame.
                // We only take a read-only reference, never write to it.
                nonisolated(unsafe) let output = image
                let frame = CVReadOnlyPixelBuffer(unsafeBuffer: output)
                decoded.picture.withLock { $0 = frame }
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
    let picture = Mutex<CVReadOnlyPixelBuffer?>(nil)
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

    // Video stores one color sample per four luma samples. On fine strokes,
    // estimate how color follows brightness in this neighborhood. Fall back
    // to the interpolated color where luma is flat or the picture is small.
    float2 colorAt(texture2d<float> luma, texture2d<float> chroma, float2 at, float light, float strength) {
        constexpr sampler smooth(filter::linear);
        float2 size = float2(chroma.get_width(), chroma.get_height());
        if (strength == 0.0) return chroma.sample(smooth, at).rg;

        // Gather in Metal order from lower left around to upper left.
        float2 grid = at * size - 0.5;
        float2 center = (floor(grid) + 1.0) / size;
        float4 u = chroma.gather(smooth, center);
        float4 v = chroma.gather(smooth, center, int2(0), component::y);
        if (all(u == u.x) && all(v == v.x)) return float2(u.x, v.x);

        // Sampling luma at each chroma center averages its 2 by 2 block.
        float2 halfStep = 0.5 / size;
        float4 y = float4(luma.sample(smooth, center + float2(-halfStep.x, halfStep.y)).r,
                          luma.sample(smooth, center + halfStep).r,
                          luma.sample(smooth, center + float2(halfStep.x, -halfStep.y)).r,
                          luma.sample(smooth, center - halfStep).r);
        float2 f = fract(grid);
        float4 weights = float4(1.0 - f.x, f.x, f.x, 1.0 - f.x)
                       * float4(f.y, f.y, 1.0 - f.y, 1.0 - f.y);
        float mean = dot(y, weights);
        float4 delta = y - mean;
        float4 weighted = delta * weights;
        float2 color = float2(dot(u, weights), dot(v, weights));
        float2 covariance = float2(dot(u, weighted), dot(v, weighted));
        float variance = dot(delta, weighted);
        // Suppress noise in flat areas and limit tint at unrelated edges.
        float gain = (light - mean) / (variance + (16.0 * 16.0) / (255.0 * 255.0));
        return color + strength * clamp(covariance * gain, -8.0 / 255.0, 8.0 / 255.0);
    }

    // BT.709 limited range. The first two components of `look` dim and desaturate
    // a resting picture. The last controls color reconstruction at the display scale.
    fragment float4 colour(Corner in [[stage_in]],
                           texture2d<float> luma [[texture(0)]],
                           texture2d<float> chroma [[texture(1)]],
                           constant float3 &look [[buffer(0)]]) {
        constexpr sampler smooth(filter::linear);
        float light = luma.sample(smooth, in.at).r;
        float y = (light - 16.0 / 255.0) * (255.0 / 219.0);
        float2 c = (colorAt(luma, chroma, in.at, light, look.z) - 128.0 / 255.0) * (255.0 / 224.0);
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

    func draw(_ picture: VideoStill, _ placement: VideoPlacement?, resting: Bool, on drawable: any CAMetalDrawable) {
        let planes: (PlaneTexture, PlaneTexture)? = textures.withLock { cache in
            picture.buffer.withUnsafeBuffer { buffer in
                guard let luma = Self.texture(buffer, in: cache.cache, plane: 0, format: .r8Unorm),
                      let chroma = Self.texture(buffer, in: cache.cache, plane: 1, format: .rg8Unorm)
                else { return nil }
                return (luma, chroma)
            }
        }
        defer { textures.withLock { CVMetalTextureCacheFlush($0.cache, 0) } }
        guard let (luma, chroma) = planes,
              let commands = queue.makeCommandBuffer()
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
        // Fade in the extra detail from three-quarter scale to native size.
        let pixels = CGSize(picture.buffer.size)
        let scale = min(rect.width / pixels.width, rect.height / pixels.height)
        let strength = Float(min(1, max(0, 4 * scale - 3)))
        var look = SIMD3(resting ? Self.resting : SIMD2<Float>(1, 1), strength)
        encoder.setFragmentBytes(&look, length: MemoryLayout<SIMD3<Float>>.stride, index: 0)
        encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        encoder.endEncoding()
        commands.present(drawable)
        // The GPU reads `luma` and `chroma` until the command buffer completes.
        commands.addCompletedHandler { _ in withExtendedLifetime((luma, chroma)) {} }
        commands.commit()
    }

    private static func rect(of picture: VideoStill, _ placement: VideoPlacement?, in target: CGSize) -> CGRect {
        if let placement {
            return placement.viewRect(picture.region ?? CGRect(origin: .zero, size: placement.source), in: target)
        }
        let size = CGSize(picture.buffer.size)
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
