package com.kodosi.mobile.canvas

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import androidx.compose.ui.unit.IntSize
import androidx.core.graphics.createBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asExecutor

// MediaCodec can hold the last few pictures indefinitely on a static page.
// Once it shows the right geometry, apply source updates in stream order
// without waiting for every refinement of the same picture to come out.
internal class VideoDetail(private val redraw: () -> Unit) {
    private var damage: ByteArray? = null
    private var size = IntSize.Zero
    private var crop: FrameRegion? = null
    private var first = Long.MAX_VALUE
    private var shown = Long.MIN_VALUE
    private var marked = false
    private val pending = ArrayDeque<ByteArray>()
    private var waiting = 0
    private var drawing = false
    private var pixels: Bitmap? = null
    private val clear = Paint().apply { blendMode = BlendMode.CLEAR }

    @Synchronized
    fun receive(update: ByteArray) {
        if (update.size < HEADER || update[0] != MESSAGE) return
        when (update[1]) {
            CLEAR, RESET -> damage = update

            TILE, CLIPPED -> {
                if (!marked || update.size <= 18 || update.sizeOfFrame() != size) return
                if (pending.size >= MAX_TILES || waiting + update.size > MAX_BYTES) return
                pending.addLast(update)
                waiting += update.size
                schedule()
            }
        }
    }

    @Synchronized
    fun takeDamage() = damage.also { damage = null }

    @Synchronized
    fun submitted(time: Long, frame: IntSize, update: ByteArray?, region: FrameRegion? = null) {
        if (size != frame || crop != region) {
            clearLayer()
            size = frame
            crop = region
            first = time
        }
        marked = update != null && update.sizeOfFrame() == frame && frame.width.toLong() * frame.height <= MAX_PIXELS
        if (!marked || update == null || update[1] == RESET || (update.size - HEADER) % 8 != 0) {
            clearLayer()
        } else if (update.size > HEADER && (pending.isNotEmpty() || pixels != null)) {
            if (pending.size >= MAX_PENDING) {
                clearLayer()
            } else {
                pending.addLast(update)
                schedule()
            }
        }
    }

    @Synchronized
    fun presented(time: Long) {
        shown = maxOf(shown, time)
        schedule()
    }

    @Synchronized
    fun reset() {
        damage = null
        size = IntSize.Zero
        crop = null
        first = Long.MAX_VALUE
        shown = Long.MIN_VALUE
        marked = false
        clearLayer()
    }

    private fun clearLayer() {
        pending.clear()
        waiting = 0
        if (pixels != null) {
            pixels = null
            redraw()
        }
    }

    @Synchronized
    fun draw(canvas: Canvas, area: RectF, paint: Paint) {
        pixels?.let { canvas.drawBitmap(it, null, area, paint) }
    }

    private fun next() = if (shown >= first) pending.firstOrNull() else null

    private fun schedule() {
        if (drawing || next() == null) return
        drawing = true
        worker.execute(::render)
    }

    private fun render() {
        while (true) {
            val data = synchronized(this) {
                next() ?: run {
                    drawing = false
                    return
                }
            }
            // Do not hold up MediaCodec or the UI while inflating a PNG.
            val tile = data.takeIf { it[1] != CLEAR }?.decode()
            synchronized(this) {
                if (next() === data) {
                    pending.removeFirst()
                    if (data[1] == CLEAR) {
                        pixels?.let { bitmap ->
                            val canvas = Canvas(bitmap)
                            for (at in HEADER until data.size step 8) canvas.drawRect(data.rect(at), clear)
                        }
                    } else {
                        waiting -= data.size
                        if (tile != null) apply(data, tile)
                    }
                    redraw()
                }
            }
        }
    }

    private fun ByteArray.decode(): Bitmap? {
        val from = when (this[1]) {
            TILE -> 18
            CLIPPED -> if (size > 20 && number(18) > 0) 20 + 8 * number(18) else return null
            else -> return null
        }
        val area = rect(HEADER)
        if (from >= size || area.width().toLong() * area.height() > 65536) return null
        return BitmapFactory.decodeByteArray(this, from, size - from)?.takeIf {
            it.width == area.width() && it.height == area.height()
        }
    }

    private fun apply(data: ByteArray, tile: Bitmap) {
        val area = data.rect(HEADER)
        val bitmap = pixels ?: createBitmap(size.width, size.height).also { pixels = it }
        val canvas = Canvas(bitmap)
        if (data[1] == TILE) {
            canvas.drawBitmap(tile, null, area, null)
        } else {
            repeat(data.number(18)) { index ->
                val from = data.rect(20 + 8 * index)
                val to = Rect(from).apply { offset(area.left, area.top) }
                if (area.contains(to)) canvas.drawBitmap(tile, from, to, null)
            }
        }
    }

    private fun ByteArray.number(at: Int) = ((this[at].toInt() and 255) shl 8) or (this[at + 1].toInt() and 255)

    private fun ByteArray.sizeOfFrame() = IntSize(number(6), number(8))

    private fun ByteArray.rect(at: Int): Rect {
        val x = number(at)
        val y = number(at + 2)
        return Rect(x, y, x + number(at + 4), y + number(at + 6))
    }

    private companion object {
        const val MESSAGE: Byte = 8
        const val TILE: Byte = 0
        const val CLEAR: Byte = 1
        const val RESET: Byte = 2
        const val CLIPPED: Byte = 3
        const val HEADER = 10
        const val MAX_PIXELS = 4096 * 2304
        const val MAX_TILES = 256
        const val MAX_PENDING = 512
        const val MAX_BYTES = 4 * 1024 * 1024
        val worker = Dispatchers.Default.asExecutor()
    }
}
