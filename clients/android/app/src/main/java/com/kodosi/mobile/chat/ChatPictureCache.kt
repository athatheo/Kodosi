package com.kodosi.mobile.chat

import android.graphics.ImageDecoder
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.kodosi.mobile.scale
import java.io.File
import java.io.FileNotFoundException
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/**
 * The chat's picture [name], or its small copy, decoded at the size that a view shows it: to cover a box of [width]
 * by [height] pixels when it [fills] the box, and else to fit in it.
 */
internal data class PictureKey(
    val name: String,
    val small: Boolean,
    val width: Int,
    val height: Int,
    val fills: Boolean
)

/**
 * The chats' pictures that this device shows, decoded off the main thread, as many as fit in an eighth of the app's
 * memory. Names come from the pictures' content, so a decoded picture never goes stale. The views that want the same
 * picture at the same size at once share its decoding.
 */
internal class ChatPictureCache {
    private val images = LinkedHashMap<PictureKey, ImageBitmap>(16, 0.75f, true)
    private val decoding = HashMap<PictureKey, CompletableDeferred<ImageBitmap>>()
    private var bytes = 0L

    fun kept(key: PictureKey): ImageBitmap? = images[key]

    /** The picture of [key] from the file that [file] gives, which it asks for again once the runtime let it go. */
    suspend fun image(key: PictureKey, file: suspend () -> File): ImageBitmap = images[key] ?: decoding.shared(key) {
        val image = try {
            decode(file(), key)
        } catch (_: FileNotFoundException) {
            decode(file(), key)
        }
        keep(key, image)
        image
    }

    fun clear() {
        images.clear()
        bytes = 0
    }

    private fun keep(key: PictureKey, image: ImageBitmap) {
        images.put(key, image)?.let { bytes -= it.bytes }
        bytes += image.bytes
        val oldest = images.values.iterator()
        while (bytes > MOST_BYTES && images.size > 1) {
            bytes -= oldest.next().bytes
            oldest.remove()
        }
    }
}

private val MOST_BYTES = Runtime.getRuntime().maxMemory() / 8

/** The pixels of a whole picture that the viewer decodes at most, which keep it sharp when zoomed. */
private const val MOST_PIXELS = 6_000_000f

private val Decoding = Dispatchers.Default.limitedParallelism(2)

/** The picture in [file] upright, as [key] has it, never larger than it is. */
private suspend fun decode(file: File, key: PictureKey): ImageBitmap = withContext(Decoding) {
    ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
        val width = info.size.width.toFloat()
        val height = info.size.height.toFloat()
        val across = key.width / width
        val down = key.height / height
        val shown = if (key.fills) max(across, down) else min(across, down)
        decoder.scale(info.size, min(shown, sqrt(MOST_PIXELS / (width * height))))
    }.asImageBitmap()
}

private val ImageBitmap.bytes: Long get() = width.toLong() * height * 4

/**
 * The result of [work] for [key], which the callers that ask for the same key while it runs share. When the caller
 * that runs it leaves, one of those that still wait runs it again, and once all left, it stops.
 */
private suspend fun <K, T> MutableMap<K, CompletableDeferred<T>>.shared(key: K, work: suspend () -> T): T {
    while (true) {
        val running = get(key)
        if (running == null) {
            val mine = CompletableDeferred<T>()
            put(key, mine)
            // The waiting callers go on as soon as the work completes, so they must find it gone by then.
            val result = try {
                work()
            } catch (failure: Throwable) {
                remove(key)
                mine.completeExceptionally(failure)
                throw failure
            }
            remove(key)
            mine.complete(result)
            return result
        }
        try {
            return running.await()
        } catch (_: CancellationException) {
            currentCoroutineContext().ensureActive()
        }
    }
}
