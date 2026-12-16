package com.kodosi.mobile.canvas

import android.media.MediaCodec
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Handler
import android.os.HandlerThread
import android.os.PowerManager
import android.util.Log
import android.view.Surface
import androidx.compose.ui.unit.IntSize
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import java.nio.ByteBuffer
import java.util.TreeMap
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeMark
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

data class FrameRegion(val x: Float, val y: Float, val width: Float, val height: Float)

abstract class VideoFeed(
    private val pipes: VideoPipes,
    internal val session: String,
    internal val part: String,
    scope: CoroutineScope,
    private val decoders: List<JsonObject>,
    private val textureBacked: Boolean = false
) : AutoCloseable {
    val picture: StateFlow<Boolean>
        field = MutableStateFlow(false)

    val live: StateFlow<Boolean>
        field = MutableStateFlow(false)
    val pictureSize: StateFlow<IntSize?>
        field = MutableStateFlow<IntSize?>(null)

    val region: StateFlow<FrameRegion?>
        field = MutableStateFlow<FrameRegion?>(null)

    val failure: StateFlow<String?>
        field = MutableStateFlow<String?>(null)
    val undecodable: StateFlow<Boolean>
        field = MutableStateFlow(false)
    val touches: StateFlow<Long>
        field = MutableStateFlow(0L)

    val copies: SharedFlow<String>
        field = MutableSharedFlow<String>(extraBufferCapacity = 8)
    protected val work = CoroutineScope(scope.coroutineContext + pipes.dispatcher)
    private val link = pipes.link(this, part)
    private var joining: Job? = null
    private var active = false
    private var shared = true
    private var closed = false
    private val streaming get() = active && shared && !closed

    @Volatile
    private var openPipe: String? = null

    protected var watching = false
        private set

    @Volatile
    private var surface: Surface? = null

    @Volatile
    private var decoder: VideoDecoder? = null

    @Volatile
    internal var redrawDetail: (() -> Unit)? = null
    internal val detail get() = decoder?.detail

    private var pixels = IntSize.Zero
    private var density = 1f
    private var size: JsonObject? = null
    private var sent: JsonObject? = null
    private var settling: Job? = null
    private var holding = false
    private var staleAt = Long.MIN_VALUE

    @Volatile
    private var inputAt = 0L

    init {
        link.onNews = ::heard
        pipes.execute { pipes.follow(this) }
    }

    protected abstract fun take(message: JsonObject)

    protected open fun opened() = Unit

    protected fun execute(job: () -> Unit) = pipes.execute(job)

    fun surface(surface: Surface, width: Int, height: Int, density: Float) = pipes.execute {
        this.surface = surface
        picture.value = false
        undecodable.value = false
        resetDecoder()
        settle(width, height, density)
        restart()
    }

    // Drawing to a surface after its view releases it is an error, so this waits until the decoder stops using it.
    fun detach(leaving: Surface) {
        val detached = CountDownLatch(1)
        detachAsync(leaving, detached::countDown)
        detached.await(DETACH_MS, TimeUnit.MILLISECONDS)
    }

    fun detachAsync(leaving: Surface, onDetached: () -> Unit = {}) = pipes.execute {
        try {
            // A new view may already be using this feed.
            if (surface === leaving) {
                surface = null
                resetDecoder()
                picture.value = false
                undecodable.value = false
            }
        } finally {
            onDetached()
        }
    }

    private fun resetDecoder() {
        val previous = decoder
        decoder = null
        live.value = false
        previous?.close()
        val surface = surface
        if (openPipe != null && surface != null) {
            undecodable.value = false
            decoder = VideoDecoder(
                surface,
                sized = { shown -> pictureSize.value = shown },
                rendered = { shown ->
                    pipes.execute {
                        if (decoder === shown) {
                            picture.value = true
                            live.value = true
                        }
                    }
                },
                refused = { refused -> pipes.execute { if (decoder === refused) refuse() } },
                lost = { failed -> pipes.execute { if (decoder === failed) restart() } },
                detail = VideoDetail { redrawDetail?.invoke() },
                heat = { pipes.heat },
                pace = ::pace,
                textureBacked = textureBacked
            )
        }
        shows()
    }

    private fun pace(): Long = when {
        !pipes.paced -> 0L
        System.nanoTime() - inputAt < WORKING_NANOS -> WORKING_PACE_NANOS
        else -> WATCHING_PACE_NANOS
    }

    protected inner class RemotePointers<T>(initial: T) {
        val shown: StateFlow<T>
            field = MutableStateFlow(initial)

        @Volatile
        var latest = initial
            private set

        private var presented: TimeMark? = null
        private var pending: Job? = null

        fun move(value: T) {
            latest = value
            if (pipes.paced) {
                if (pending != null) return
                val wait = presented?.let { WORKING_PACE_NANOS.nanoseconds - it.elapsedNow() }
                if (wait != null && wait.isPositive()) {
                    pending = work.launch {
                        delay(wait)
                        pending = null
                        publish()
                    }
                    return
                }
            }
            publish()
        }

        fun replace(value: T) {
            pending?.cancel()
            pending = null
            presented = null
            latest = value
            shown.value = value
        }

        private fun publish() {
            if (pipes.paced) presented = pipes.time.markNow()
            shown.value = latest
        }
    }

    private fun refuse() {
        decoder?.close()
        decoder = null
        shows()
        live.value = false
        undecodable.value = true
    }

    protected fun stale(at: Long = System.nanoTime() / 1000) {
        staleAt = at
        live.value = false
    }

    protected fun presented(timestamp: Long) {
        val current = decoder ?: return
        current.presented(timestamp) { crop ->
            region.value = crop
            execute {
                if (decoder !== current) return@execute
                picture.value = true
                live.value = timestamp / 1000 > staleAt
            }
        }
    }

    internal fun shows(surface: Surface) = this.surface === surface && picture.value

    internal open fun freeStill() = Unit

    fun resize(width: Int, height: Int, density: Float) = pipes.execute { settle(width, height, density) }

    private fun settle(width: Int, height: Int, density: Float) {
        if (width <= 0 || height <= 0) return
        pixels = IntSize(width, height)
        this.density = density
        size = fields(
            "width" to (width / density).toInt().coerceAtLeast(1),
            "height" to (height / density).toInt().coerceAtLeast(1),
            "scale" to pipes.scale(density)
        )
        settling?.cancel()
        if (openPipe != null && !watching) {
            watch()
            return
        }
        settling = work.launch {
            delay(SETTLE_MS)
            sendSize()
            settled(width, height)
        }
    }

    protected open fun settled(width: Int, height: Int) = Unit

    internal fun rescale() = settle(pixels.width, pixels.height, density)

    fun show(on: Boolean) = pipes.execute {
        if (active == on) return@execute
        active = on
        stream()
    }

    fun share(on: Boolean) = pipes.execute {
        if (shared == on) return@execute
        shared = on
        stream()
    }

    private fun stream() {
        if (streaming) {
            join()
        } else {
            disconnect()
            joining?.cancel()
            link.detach()
        }
    }

    private fun disconnect() {
        openPipe = null
        watching = false
        holding = false
        settling?.cancel()
        disconnected()
        resetDecoder()
    }

    protected open fun disconnected() = Unit

    fun retry() = pipes.execute {
        failure.value = null
        disconnect()
        link.detach()
        join()
    }

    internal fun chosen() {
        if (watching) watch()
    }

    protected val liveOrUnstarted: Boolean get() = if (decoder != null) live.value else staleAt == Long.MIN_VALUE

    protected open val takesInput: Boolean get() = liveOrUnstarted

    protected open val writer: Long? get() = null

    fun input(value: JsonObject) {
        val generation = writer
        if (part == WINDOW_PIPE && generation == null) return
        pipes.execute { sendInput(value, generation) }
    }

    private fun sendInput(value: JsonObject, generation: Long?) {
        if (generation != writer) return
        val kind = value.string("kind")
        val action = value.string("action")
        val releasing =
            kind == "cancelInput" || (kind == "mouse" && action == "release") || (kind == "key" && action == "up")
        // The picture can stop in the middle of a drag. The button must still come up.
        if (!takesInput && !releasing) return
        inputAt = System.nanoTime()
        pipes.wake(this)
        post(
            if (generation == null) {
                fields("type" to "input", "input" to value)
            } else {
                fields("type" to "windowInput", "generation" to generation, "input" to value)
            },
            motion =
                kind == "mouse" && (action == "move" || action == "wheel")
        )
        if (kind == "cancelInput") holding = false
        if (kind == "mouse") {
            when (action) {
                "move" -> if (value.string("button") == "none") return
                "press" -> holding = true
                "release" -> holding = false
            }
        }
        touches.value++
        sendSize()
    }

    private fun sendSize() {
        val size = size ?: return
        if (holding || !watching || size == sent) return
        sent = size
        post(fields("type" to "size", "size" to size))
    }

    private fun join() {
        joining?.cancel()
        if (!streaming) return
        joining = work.launch {
            try {
                link.open()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                failure.value = error.message
            }
        }
    }

    private fun heard(news: DocumentLink.News) {
        if (!streaming) return
        when (news) {
            DocumentLink.News.Open -> {
                failure.value = null
                openPipe = link.pipe
                resetDecoder()
                opened()
                watch()
            }

            is DocumentLink.News.Lost -> {
                disconnect()
                failure.value = news.reason
            }

            DocumentLink.News.Closed -> disconnect()
        }
    }

    private fun watch() {
        val size = size ?: return
        sent = size
        watching = true
        val request = fields(
            "type" to "watch",
            "size" to size,
            "decoders" to decoders,
            "anchors" to true,
            "opened" to pipes.takeChoice(this)
        )
        post(watchRequest(request))
        watched()
    }

    protected open fun watchRequest(request: JsonObject): JsonObject = request

    protected open fun watched() = Unit

    internal fun detail(pipe: String, update: ByteArray) {
        val current = decoder ?: return
        if (openPipe == pipe) current.detail.receive(update)
    }

    internal fun frame(pipe: String, codec: VideoCodec, key: Boolean, shows: FrameRegion?, bytes: ByteBuffer): Boolean {
        val decoder = decoder ?: return true
        if (openPipe != pipe) return true
        val took = decoder.frame(bytes, key, codec, shows)
        execute {
            if (openPipe != pipe || this.decoder !== decoder) return@execute
            pipes.wake(this)
            if (took && (!textureBacked || !decoder.showed)) live.value = decoder.showed
        }
        return took
    }

    internal fun message(pipe: String, json: ByteArray) {
        val message = runCatching { RuntimeJson.parseToJsonElement(json.decodeToString()) as? JsonObject }.getOrNull()
            ?: return
        execute {
            if (openPipe != pipe) return@execute
            if (part != WINDOW_PIPE) message.string("copied")?.let(copies::tryEmit)
            take(message)
        }
    }

    internal fun stale(pipe: String, stale: Boolean) {
        val at = System.nanoTime() / 1000
        execute {
            if (openPipe != pipe) return@execute
            if (stale) {
                stale(at)
            } else {
                staleAt = Long.MIN_VALUE
                if (decoder?.showed == true && picture.value) live.value = true
                if (pipes.paced) decoder?.newest()
            }
        }
    }

    protected fun restart() {
        if (decoder != null) link.pipe?.let(pipes::restart)
    }

    protected fun post(value: JsonObject, motion: Boolean = false) {
        if (active) link.send(byteArrayOf(0) + value.toString().encodeToByteArray(), motion)
    }

    override fun close() = pipes.execute {
        closed = true
        active = false
        disconnect()
        pipes.unfollow(this)
        joining?.cancel()
        link.close()
        surface = null
    }

    private fun shows() = pipes.shows(this, active && decoder != null)

    private companion object {
        const val SETTLE_MS = 250L
        const val DETACH_MS = 1000L
        const val WORKING_NANOS = 2_000_000_000L
        const val WORKING_PACE_NANOS = 333_000_000L
        const val WATCHING_PACE_NANOS = 1_000_000_000L
    }
}

internal fun deviceDecoders(codec: VideoCodec, size: IntSize): List<String> {
    val type = codec.mime
    val format = MediaFormat.createVideoFormat(type, size.width, size.height)
    return MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
        .filter { !it.isEncoder && !it.isAlias && type in it.supportedTypes }
        .sortedWith(compareBy({ !it.getCapabilitiesForType(type).isFormatSupported(format) }, { it.isSoftwareOnly }))
        .map { it.name }
}

// A slow display needs only the newest decoded picture. Its deadline is relative to
// the last presentation, so replacing it cannot postpone a refresh indefinitely.
internal class VideoPacer {
    private var pending: Int? = null
    private var shownAt = Long.MIN_VALUE

    fun take(): Int? = pending.also { pending = null }

    inline fun offer(index: Int, now: Long, gap: Long, discard: (Int) -> Unit): Long {
        take()?.let(discard)
        if (shownAt == Long.MIN_VALUE || gap == 0L) return 0
        val remaining = gap - (now - shownAt)
        if (remaining <= 0L) return 0
        pending = index
        return (remaining + 999_999) / 1_000_000
    }

    fun shown(now: Long) {
        shownAt = now
    }

    fun reset() {
        pending = null
        shownAt = Long.MIN_VALUE
    }
}

internal class VideoDecoder(
    private val surface: Surface,
    private val sized: (IntSize) -> Unit,
    private val rendered: (VideoDecoder) -> Unit,
    private val refused: (VideoDecoder) -> Unit,
    private val lost: (VideoDecoder) -> Unit,
    val detail: VideoDetail = VideoDetail {},
    private val heat: () -> Int = { PowerManager.THERMAL_STATUS_NONE },
    private val pace: () -> Long = { 0L },
    private val textureBacked: Boolean = false,
    private val decoders: (VideoCodec, IntSize) -> List<String> = ::deviceDecoders,
    private val fullSpeed: (String) -> Map<String, Int> = { fullSpeedRequest(it) }
) : AutoCloseable {
    private val thread = HandlerThread("Kodosi video decoder").apply { start() }
    private val handler = Handler(thread.looper)
    private val lock = ReentrantLock()

    private val changed = lock.newCondition()
    private var codec: MediaCodec? = null
    private var name: String? = null
    private var configured: Stream? = null
    private var closed = false
    private var waiting = true

    @Volatile
    var showed = false
        private set

    private var askedFullSpeed = false

    private var calling = false

    private var start: Keyframe? = null

    private var again: Keyframe? = null
    private val failures = mutableMapOf<String, Int>()
    private val buffers = ArrayDeque<Int>()
    private val crops = TreeMap<Long, FrameRegion?>()
    private var lastStamp = Long.MIN_VALUE

    private val pacer = VideoPacer()
    private var outputTime = 0L
    private val showHeld = Runnable { lock.withLock { if (!closed) showHeld() } }

    fun frame(bytes: ByteBuffer, key: Boolean, type: VideoCodec, crop: FrameRegion? = null): Boolean = lock.withLock {
        val damage = detail.takeDamage()
        if (closed) return true
        if (bytes.remaining() > MAX_FRAME) return false
        calling = true
        try {
            if (key) {
                again = null
                val size = type.pictureSize(bytes) ?: return false
                val stream = Stream(type, size)
                if (stream != configured) {
                    reset()
                    start = Keyframe(bytes.copied(), stream, crop, damage)
                    create(stream)
                }
            } else if (waiting || configured?.codec != type) {
                return false
            }
            val current = checkNotNull(codec)
            waiting = false
            var left = WAIT.inWholeNanoseconds
            while (buffers.isEmpty()) {
                if (left <= 0) {
                    // A failed Qualcomm decoder reports no error and keeps the frames queued to it.
                    if (!showed) fail()
                    return false
                }
                left = changed.awaitNanos(left)
                if (closed) return true
                if (codec !== current) return false
            }
            queue(current, bytes, crop, damage)
            true
        } catch (_: NoDecoder) {
            refused(this)
            true
        } catch (_: Exception) {
            fail()
            false
        } finally {
            calling = false
        }
    }

    private fun create(stream: Stream) {
        val (type, size) = stream
        val chosen = decoders(type, size).firstOrNull { failures.getOrDefault(it, 0) < TRIES } ?: throw NoDecoder()
        val request = if (chosen in refusingFullSpeed || heat() >= PowerManager.THERMAL_STATUS_MODERATE) {
            emptyMap()
        } else {
            fullSpeed(chosen)
        }
        name = chosen
        configured = stream
        val next = MediaCodec.createByCodecName(chosen)
        codec = next
        next.setCallback(
            object : MediaCodec.Callback() {
                override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {
                    lock.withLock {
                        if (closed || this@VideoDecoder.codec !== codec) return
                        buffers.addLast(index)
                        val keyframe = again
                        if (keyframe != null) {
                            again = null
                            try {
                                queue(codec, ByteBuffer.wrap(keyframe.bytes), keyframe.crop, keyframe.damage)
                                waiting = false
                            } catch (_: Exception) {
                                failed()
                                return
                            }
                        }
                        changed.signalAll()
                    }
                }

                override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
                    lock.withLock {
                        if (closed || this@VideoDecoder.codec !== codec) return
                        if (info.size <= 0) {
                            discard(codec, index)
                            return
                        }
                        val delay = pacer.offer(index, System.nanoTime(), pace()) {
                            handler.removeCallbacks(showHeld)
                            if (!discard(codec, it)) return
                        }
                        outputTime = info.presentationTimeUs
                        if (delay > 0) handler.postDelayed(showHeld, delay) else show(codec, index)
                    }
                }

                override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
                    lock.withLock {
                        if (closed || this@VideoDecoder.codec !== codec) return
                        format.shownSize()?.let(sized)
                    }
                }

                override fun onError(codec: MediaCodec, error: MediaCodec.CodecException) {
                    lock.withLock {
                        if (closed || this@VideoDecoder.codec !== codec) return
                        failed()
                    }
                }
            },
            handler
        )
        val video = requireNotNull(next.codecInfo.getCapabilitiesForType(type.mime).videoCapabilities)
        val width = (size.width + video.widthAlignment - 1) / video.widthAlignment * video.widthAlignment
        val height = (size.height + video.heightAlignment - 1) / video.heightAlignment * video.heightAlignment
        askedFullSpeed = request.isNotEmpty()
        next.configure(
            MediaFormat.createVideoFormat(type.mime, width, height).apply {
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, MAX_FRAME)
                setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                // Qualcomm's driver rejects a large stream that requests both realtime priority and full speed.
                if (request.isEmpty()) setInteger(MediaFormat.KEY_PRIORITY, REALTIME)
                request.forEach { (key, value) -> setInteger(key, value) }
                val supported = next.supportedVendorParameters.toSet()
                VENDOR_LOW_LATENCY.filterKeys { it in supported }.forEach { (key, value) -> setInteger(key, value) }
            },
            surface,
            null,
            0
        )
        next.start()
    }

    private fun discard(codec: MediaCodec, index: Int): Boolean = try {
        codec.releaseOutputBuffer(index, false)
        true
    } catch (_: IllegalStateException) {
        failed()
        false
    }

    private fun show(codec: MediaCodec, index: Int) {
        try {
            // The boolean overload carries the input presentation time through to SurfaceTexture.
            if (textureBacked) {
                codec.releaseOutputBuffer(index, true)
            } else {
                codec.releaseOutputBuffer(index, System.nanoTime())
                detail.presented(outputTime)
            }
        } catch (_: IllegalStateException) {
            failed()
            return
        }
        pacer.shown(System.nanoTime())
        if (!showed) {
            showed = true
            start = null
            name?.let(failures::remove)
            if (!textureBacked) rendered(this)
        }
    }

    fun presented(timestamp: Long, publish: (FrameRegion?) -> Unit) {
        val crop = synchronized(crops) {
            if (!crops.containsKey(timestamp)) return
            crops[timestamp].also { crops.headMap(timestamp, true).clear() }
        }
        detail.presented(timestamp / 1000)
        publish(crop)
    }

    private fun showHeld() {
        handler.removeCallbacks(showHeld)
        val index = pacer.take() ?: return
        codec?.let { show(it, index) }
    }

    fun newest() {
        handler.post(showHeld)
    }

    private fun queue(codec: MediaCodec, bytes: ByteBuffer, crop: FrameRegion?, damage: ByteArray?) {
        val index = buffers.removeFirst()
        val input = codec.getInputBuffer(index) ?: throw IllegalStateException()
        val size = bytes.remaining()
        if (size > input.capacity()) throw IllegalStateException()
        input.clear()
        input.put(bytes.duplicate())
        val stamp = maxOf(System.nanoTime() / 1000, lastStamp + 1)
        lastStamp = stamp
        if (textureBacked) {
            synchronized(crops) {
                if (crops.size >= MAX_CROPS) crops.pollFirstEntry()
                crops[stamp * 1000] = crop
            }
        }
        codec.queueInputBuffer(index, 0, size, stamp, 0)
        detail.submitted(stamp, checkNotNull(configured).size, damage, crop)
    }

    private fun failed() {
        val heard = calling
        fail()
        if (!heard) lost(this)
    }

    private fun fail() {
        val failed = name.takeUnless { showed }
        val withRequest = askedFullSpeed
        reset()
        if (failed == null) return
        if (withRequest) {
            refusingFullSpeed += failed
        } else {
            failures[failed] = failures.getOrDefault(failed, 0) + 1
        }
        val keyframe = start ?: return
        try {
            create(keyframe.stream)
            again = keyframe
        } catch (_: NoDecoder) {
            refused(this)
        } catch (_: Exception) {
            fail()
        }
    }

    private fun reset() {
        val current = codec
        codec = null
        name = null
        askedFullSpeed = false
        configured = null
        showed = false
        again = null
        pacer.reset()
        detail.reset()
        handler.removeCallbacks(showHeld)
        try {
            current?.release()
        } catch (error: IllegalStateException) {
            Log.w("Kodosi", "Could not release the video decoder.", error)
        }
        buffers.clear()
        synchronized(crops) { crops.clear() }
        waiting = true
        changed.signalAll()
    }

    override fun close() {
        val released = CountDownLatch(1)
        val posted = handler.post {
            try {
                lock.withLock {
                    closed = true
                    reset()
                }
            } finally {
                thread.quitSafely()
                released.countDown()
            }
        }
        if (posted) released.await(CLOSE_MS, TimeUnit.MILLISECONDS)
    }

    // MediaFormat crop bounds are inclusive.
    private fun MediaFormat.shownSize(): IntSize? {
        fun side(whole: String, start: String, end: String) = if (containsKey(start) && containsKey(end)) {
            getInteger(end) - getInteger(start) + 1
        } else {
            getInteger(whole, 0)
        }
        val width = side(MediaFormat.KEY_WIDTH, MediaFormat.KEY_CROP_LEFT, MediaFormat.KEY_CROP_RIGHT)
        val height = side(MediaFormat.KEY_HEIGHT, MediaFormat.KEY_CROP_TOP, MediaFormat.KEY_CROP_BOTTOM)
        return IntSize(width, height).takeIf { width > 0 && height > 0 }
    }

    private fun ByteBuffer.copied() = ByteArray(remaining()).also { duplicate().get(it) }

    private class NoDecoder : Exception()

    private data class Stream(val codec: VideoCodec, val size: IntSize)

    private class Keyframe(val bytes: ByteArray, val stream: Stream, val crop: FrameRegion?, val damage: ByteArray?)

    private companion object {
        const val TRIES = 3
        const val MAX_FRAME = 16 * 1024 * 1024
        const val MAX_CROPS = 128
        const val REALTIME = 0
        val QUALCOMM = listOf("c2.qti.", "OMX.qcom.")
        const val CLOSE_MS = 500L

        val refusingFullSpeed: MutableSet<String> = ConcurrentHashMap.newKeySet()

        fun fullSpeedRequest(decoder: String): Map<String, Int> = if (QUALCOMM.any(decoder::startsWith)) {
            mapOf(MediaFormat.KEY_OPERATING_RATE to Short.MAX_VALUE.toInt())
        } else {
            emptyMap()
        }

        val WAIT = 1.seconds

        val VENDOR_LOW_LATENCY = mapOf(
            "vendor.qti-ext-dec-picture-order.enable" to 1,
            "vendor.qti-ext-dec-low-latency.enable" to 1,
            "vendor.rtc-ext-dec-low-latency.enable" to 1,
            "vendor.low-latency.enable" to 1,
            "vendor.hisi-ext-low-latency-video-dec.video-scene-for-low-latency-req" to 1,
            "vendor.hisi-ext-low-latency-video-dec.video-scene-for-low-latency-rdy" to -1
        )
    }
}
